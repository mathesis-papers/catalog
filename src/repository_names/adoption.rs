//! Explicitly admit an engineering-only descendant of a frozen name plan.
use super::*;

// The four owner upgrades subsequently installed this same published file
// from paper-template PR 27 (af45e0d2def7fccb7f1cf90d59f5bd0564cb09c1).
fn published_file_check(path: &str, before: Option<&Value>, after: Option<&Value>) -> bool {
    path == ".github/workflows/file-checks.yml"
        && before.is_none()
        && after
            == Some(
                &json!({"mode":"100644","type":"blob","sha":"4dae32113ea5cff3305da8e2b8c6ebf3250ab20b"}),
            )
}

fn protected(path: &str) -> bool {
    matches!(
        path,
        "paper.json" | "paper.pdf" | "source.archive" | "manuscript" | "versions" | "lean"
    ) || ["manuscript/", "versions/", "lean/"]
        .iter()
        .any(|prefix| path.starts_with(prefix))
}

fn pinned_tree(
    api: &mut dyn Api,
    name: &str,
    revision: &str,
    tree: &str,
) -> Result<BTreeMap<String, Value>> {
    full_sha(revision)?;
    full_sha(tree)?;
    let prefix = format!("/repos/{ORG}/{name}/git");
    let commit = api
        .call("GET", &format!("{prefix}/commits/{revision}"), None, false)?
        .unwrap();
    ensure(
        commit["sha"] == revision && commit["tree"]["sha"] == tree,
        "pinned migration commit/tree differs",
    )?;
    let response = api
        .call(
            "GET",
            &format!("{prefix}/trees/{tree}?recursive=1"),
            None,
            false,
        )?
        .unwrap();
    ensure(
        response["truncated"] == false && response["sha"] == tree && response["tree"].is_array(),
        "migration requires a complete pinned Git tree",
    )?;
    let mut seen = std::collections::BTreeSet::new();
    let mut entries = BTreeMap::new();
    for entry in arr(&response["tree"]) {
        let path = s(&entry["path"]);
        safe_path(path)?;
        ensure(seen.insert(path), "duplicate Git tree path")?;
        full_sha(s(&entry["sha"]))?;
        // Compare every leaf, including alternate source paths and book data.
        // Directory IDs change with descendants and are also retained for the
        // explicitly protected scientific directories.
        if entry["type"] != "tree" || protected(path) {
            entries.insert(
                path.to_owned(),
                json!({"mode":entry["mode"],"type":entry["type"],"sha":entry["sha"]}),
            );
        }
    }
    ensure(
        entries.contains_key("paper.json") && entries.contains_key("paper.pdf"),
        "migration protected tree lacks original publication",
    )?;
    Ok(entries)
}

pub(super) fn compare(
    api: &mut dyn Api,
    name: &str,
    old_revision: &str,
    old_tree: &str,
    new_revision: &str,
    new_tree: &str,
) -> Result<Value> {
    full_sha(old_revision)?;
    full_sha(new_revision)?;
    ensure(
        old_revision != new_revision,
        "source adoption requires an advanced revision",
    )?;
    let comparison = api
        .call(
            "GET",
            &format!("/repos/{ORG}/{name}/compare/{old_revision}...{new_revision}"),
            None,
            false,
        )?
        .unwrap();
    ensure(
        comparison["status"] == "ahead"
            && comparison["merge_base_commit"]["sha"] == old_revision
            && comparison["base_commit"]["sha"] == old_revision
            && comparison["behind_by"] == 0
            && comparison["ahead_by"].as_u64().is_some_and(|n| n > 0),
        "migration source does not descend from the original commit",
    )?;
    let original = pinned_tree(api, name, old_revision, old_tree)?;
    let current = pinned_tree(api, name, new_revision, new_tree)?;
    // This exact list was derived from the four independently observed owner
    // template upgrades during the migration. No new path or unclassified
    // author file is eligible merely because it lies outside a source folder.
    let allowed: std::collections::BTreeSet<_> =
        include_str!("engineering_paths.txt").lines().collect();
    let mut delta = BTreeMap::new();
    for path in original
        .keys()
        .chain(current.keys())
        .collect::<std::collections::BTreeSet<_>>()
    {
        let before = original.get(path);
        let after = current.get(path);
        if before != after {
            ensure(
                !protected(path)
                    && (allowed.contains(path.as_str())
                        || published_file_check(path, before, after)),
                format!("migration source or unclassified path changed: {path}"),
            )?;
            ensure(
                before.into_iter().chain(after).all(|entry| {
                    entry["type"] == "blob" && matches!(s(&entry["mode"]), "100644" | "100755")
                }),
                "engineering update is not an ordinary Git file",
            )?;
            delta.insert(path, json!({"before":before,"after":after}));
        }
    }
    let protected_entries: BTreeMap<_, _> = original
        .iter()
        .filter(|(path, _)| protected(path))
        .collect();
    Ok(json!({"protected_entries":protected_entries,"engineering_changes":delta}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newly_published_file_check_requires_exact_original_blob_and_mode() {
        let path = ".github/workflows/file-checks.yml";
        let published =
            json!({"mode":"100644","type":"blob","sha":"4dae32113ea5cff3305da8e2b8c6ebf3250ab20b"});
        assert!(published_file_check(path, None, Some(&published)));
        let altered = json!({"mode":"100644","type":"blob","sha":"a".repeat(40)});
        assert!(!published_file_check(path, None, Some(&altered)));
        assert!(!published_file_check(
            path,
            Some(&altered),
            Some(&published)
        ));
        assert!(!published_file_check(path, Some(&published), None));
        assert!(!published_file_check(
            ".github/workflows/other.yml",
            None,
            Some(&published)
        ));
        let mut executable = published.clone();
        executable["mode"] = json!("100755");
        assert!(!published_file_check(path, None, Some(&executable)));
    }
}

pub(super) fn journal(plan: &Value, receipts: &Path) -> Result<Value> {
    let value = if receipts.is_file() {
        read(receipts)?
    } else {
        json!({"schema":"mathesis.repository-name-receipts.v1","plan_digest":digest(plan),"rows":{}})
    };
    ensure(
        value["schema"] == "mathesis.repository-name-receipts.v1"
            && value["plan_digest"] == digest(plan)
            && value["rows"].is_object(),
        "receipt journal belongs to a different frozen migration",
    )?;
    ensure(
        value["source_adoptions"].is_null() || value["source_adoptions"].is_object(),
        "invalid source adoption journal",
    )?;
    Ok(value)
}

pub(super) fn pin<'a>(row: &'a Value, adoption: &'a Value) -> Result<(&'a str, &'a str)> {
    if adoption.is_null() {
        return Ok((s(&row["revision"]), s(&row["tree"])));
    }
    ensure(
        adoption["schema"] == "mathesis.repository-name-source-adoption.v1"
            && adoption["repository_id"] == row["repository_id"]
            && adoption["old"] == row["old"]
            && adoption["new"] == row["new"]
            && adoption["original_revision"] == row["revision"]
            && adoption["original_tree"] == row["tree"]
            && adoption["protected_entries"].is_object()
            && adoption["engineering_changes"].is_object(),
        "admitted source pin differs from frozen plan",
    )?;
    full_sha(s(&adoption["revision"]))?;
    full_sha(s(&adoption["tree"]))?;
    Ok((s(&adoption["revision"]), s(&adoption["tree"])))
}

pub(super) fn recheck(api: &mut dyn Api, name: &str, row: &Value, adoption: &Value) -> Result<()> {
    if !adoption.is_null() {
        let (revision, tree) = pin(row, adoption)?;
        let entries = compare(
            api,
            name,
            s(&row["revision"]),
            s(&row["tree"]),
            revision,
            tree,
        )?;
        ensure(
            entries["protected_entries"] == adoption["protected_entries"]
                && entries["engineering_changes"] == adoption["engineering_changes"],
            "source adoption Git evidence differs",
        )?;
    }
    Ok(())
}

pub fn adopt_source(path: &Path, receipts: &Path, work: &str, api: &mut dyn Api) -> Result<Value> {
    let plan = plan(path)?;
    no_live_publisher(api)?;
    let row = &plan["rows"][work];
    ensure(
        row["status"] == "ready",
        "paper is not admitted for migration",
    )?;
    let mut journal = journal(&plan, receipts)?;
    let prior = &journal["rows"][work];
    ensure(
        prior.is_null() || prior["state"] == "intent",
        "migration observation already exists; preserve its original receipt",
    )?;
    let old = s(&row["old"]);
    let new = s(&row["new"]);
    let name = if prior.is_null() { old } else { new };
    let info = metadata(api, name)?;
    ensure(
        info["id"] == row["repository_id"],
        "migration source identity differs",
    )?;
    if prior.is_null() {
        ensure(api.repo(new, true)?.is_none(), "rename destination exists")?;
    } else {
        // A lost observation can be repaired only after the original intent
        // demonstrably reached the intended destination. Keep its exact row.
        ensure(
            prior["repository_id"] == row["repository_id"]
                && prior["old"] == row["old"]
                && prior["new"] == row["new"]
                && prior["revision"] == row["revision"],
            "existing rename intent differs from frozen migration",
        )?;
    }
    let state = api.state(name)?;
    let evidence = compare(
        api,
        name,
        s(&row["revision"]),
        s(&row["tree"]),
        &state.parent,
        &state.tree,
    )?;
    let record = json!({"schema":"mathesis.repository-name-source-adoption.v1","repository_id":row["repository_id"],"old":old,"new":new,"original_revision":row["revision"],"original_tree":row["tree"],"revision":state.parent,"tree":state.tree,"protected_entries":evidence["protected_entries"],"engineering_changes":evidence["engineering_changes"],"prior_intent":prior});
    if !journal["source_adoptions"][work].is_null() {
        ensure(
            journal["source_adoptions"][work] == record,
            "source adoption already exists; preserve its original evidence",
        )?;
        return Ok(record);
    }
    journal["source_adoptions"][work] = record.clone();
    write(receipts, &journal)?;
    Ok(record)
}
