//! Replay the ordinary collection publisher and adapt the independently
//! imported book to the checked current edition before any host rendering.
use super::*;

const GENERATED: &str = ".mathesis/generated.json";
const HISTORY: &str = ".mathesis/collection-history.json";

struct CollectionReplay {
    current: content::Tree,
    changed: BTreeSet<String>,
    anchor: content::Tree,
    anchor_revision: String,
}

/// Metadata returned by the publisher may complete these legacy schema fields.
/// Every existing value other than an admitted alias or verified absent DOI is
/// immutable, including all other nested source and proof descriptors.
fn checked_metadata(old: &Value, anchor: &Value, current: &Value) -> Result<bool> {
    let mut normalized = old.clone();
    let work = normalized["work"]
        .as_object_mut()
        .ok_or_else(|| Error::Invalid("saved paper metadata missing".into()))?;
    if !work.contains_key("kind") {
        let kind = &anchor["work"]["kind"];
        ensure(
            matches!(s(kind), "paper" | "note"),
            "unexpected current paper kind",
        )?;
        work.insert("kind".into(), kind.clone());
    }
    for row in work
        .get_mut("versions")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| Error::Invalid("saved version metadata missing".into()))?
    {
        let row = row
            .as_object_mut()
            .ok_or_else(|| Error::Invalid("saved version row invalid".into()))?;
        for field in ["version_label", "changelog"] {
            row.entry(field).or_insert(Value::Null);
        }
    }
    let mut enriched = false;
    for field in ["doi", "concept_doi"] {
        let next = &anchor["work"][field];
        if work.get(field) != Some(next) {
            ensure(
                work.get(field) == Some(&Value::Null) && next.is_string(),
                "existing DOI changed",
            )?;
            work.insert(field.into(), next.clone());
            enriched = true;
        }
    }
    ensure(
        normalized == *anchor,
        "collection changed saved scientific or attribution metadata",
    )?;
    let mut routed = anchor.clone();
    routed["work"]["repository_name"] = current["work"]["repository_name"].clone();
    ensure(
        routed == *current,
        "current collection metadata differs beyond reviewed anchor navigation",
    )?;
    Ok(enriched)
}

fn checked_frozen(original: &content::Tree, current: &content::Tree) -> Result<()> {
    let old: Value = serde_json::from_slice(&original[GENERATED].0)?;
    let new: Value = serde_json::from_slice(&current[GENERATED].0)?;
    let old_hashes = object(&old["sha256"])?;
    let new_hashes = object(&new["sha256"])?;
    ensure(
        old_hashes.keys().collect::<BTreeSet<_>>() == new_hashes.keys().collect(),
        "collection frozen file inventory changed",
    )?;
    for (name, hash) in old_hashes {
        let before = original
            .get(name)
            .ok_or_else(|| Error::Invalid(format!("saved frozen file missing: {name}")))?;
        let after = current
            .get(name)
            .ok_or_else(|| Error::Invalid(format!("current frozen file missing: {name}")))?;
        ensure(
            sha(&before.0) == *hash && sha(&after.0) == new_hashes[name] && before.1 == after.1,
            "collection frozen bytes/mode differ from ownership",
        )?;
        if !matches!(
            name.as_str(),
            "paper.json"
                | "README.md"
                | "CITATION.cff"
                | "CONTRIBUTING.md"
                | "formalization/nodes.json"
        ) {
            ensure(
                before == after,
                format!("collection changed frozen scientific file: {name}"),
            )?;
        }
    }
    let mut before: Value = serde_json::from_slice(&original["formalization/nodes.json"].0)?;
    let mut after: Value = serde_json::from_slice(&current["formalization/nodes.json"].0)?;
    for value in [&mut before, &mut after] {
        for node in value["nodes"]
            .as_array_mut()
            .ok_or_else(|| Error::Invalid("invalid nodes".into()))?
        {
            ensure(
                node["next_step"].is_string(),
                "unexpected node display copy",
            )?;
            node.as_object_mut().unwrap().remove("next_step");
        }
    }
    ensure(
        before == after,
        "formalization statements or verification changed",
    )?;
    let mut previous_marker = old;
    let mut next_marker = new;
    for marker in [&mut previous_marker, &mut next_marker] {
        let marker = marker
            .as_object_mut()
            .ok_or_else(|| Error::Invalid("invalid collection manifest".into()))?;
        marker.remove("sha256");
        marker.remove("snapshot_identity");
    }
    ensure(
        previous_marker == next_marker,
        "frozen manifest identity changed",
    )?;
    // A collection migration must keep the original edition inventory and
    // every mode exactly. New publication paths are added separately below.
    ensure(
        original
            .iter()
            .filter(|(name, _)| name.starts_with("versions/"))
            .eq(current
                .iter()
                .filter(|(name, _)| name.starts_with("versions/"))),
        "collection archive changed",
    )?;
    Ok(())
}

fn replay(
    state: &Value,
    original: &content::Tree,
    remote: &crate::github::State,
    stage: &Path,
    api: &mut dyn Api,
) -> Result<CollectionReplay> {
    let p = &state["identity"]["paper"];
    let work = s(&p["id"]);
    let repo = material_location::slug(state)?;
    let plan = read(&stage.join("plan.json"))?;
    ensure(
        plan["mapping"][work] == repo && arr(&plan["collection_works"]).contains(&json!(work)),
        "saved collection needs the exact checked collection projection",
    )?;
    ensure(
        !original.contains_key(".mathesis/book.json")
            && !remote.entries.contains_key(".mathesis/book.json"),
        "remote is no longer a collection",
    )?;
    let previous = content::owned_collection(original, work, &p["version"])?;
    let root = stage.join("papers").join(repo);
    let projection = stage.join("output/papers").join(repo);
    let mut local = files(&root, &[])?;
    let mut modes = BTreeMap::new();
    for path in local.keys() {
        modes.insert(path.clone(), mode(&root.join(path))?);
    }
    for (path, bytes) in crate::source_reading::publication(api, repo, remote, &projection)? {
        modes.insert(path.clone(), "100644".into());
        local.insert(path, bytes);
    }
    // The live publisher may retain its exact admitted deployment source pin;
    // use the same owner check and the same history-carrying inventory routine.
    let mut control = BTreeMap::from([(
        crate::control_pin::LOCK.to_owned(),
        local[crate::control_pin::LOCK].clone(),
    )]);
    crate::control_pin::Retention::default().preserve(api, repo, remote, &mut control)?;
    let entries = tree_entries(original);
    crate::publisher::refresh_collection_inventory(
        &mut SavedBook(original, None),
        repo,
        &entries,
        &previous,
        &mut local,
        &mut modes,
        control.remove(crate::control_pin::LOCK),
    )?;
    let mut current = original.clone();
    current.retain(|path, _| {
        local.contains_key(path)
            || previous["sha256"][path].is_null()
            || path.starts_with("versions/")
            || crate::source_reading::managed_path(path)
    });
    for (path, bytes) in local {
        let mode = modes.get(&path).cloned().unwrap_or_else(|| "100644".into());
        current.insert(path, (bytes, mode));
    }
    let changed = checked_book_rebase(original, &current, remote)?;
    ensure(
        original
            .iter()
            .all(|(path, (_, mode))| current.get(path).is_none_or(|(_, m)| m == mode)),
        "collection changed an existing Git mode",
    )?;
    content::owned_collection(&current, work, &p["version"])?;
    checked_frozen(original, &current)?;
    let (anchor_revision, anchor) = material_location::collection_anchor(state, remote, api)?;
    let old: Value = serde_json::from_slice(&original["paper.json"].0)?;
    let anchor_record: Value = serde_json::from_slice(&anchor["paper.json"].0)?;
    let record: Value = serde_json::from_slice(&current["paper.json"].0)?;
    ensure(
        fs::read(projection.join("paper.json"))? == current["paper.json"].0,
        "current root does not match the sealed SDK projection",
    )?;
    let enriched = checked_metadata(&old, &anchor_record, &record)?;
    for path in ["paper.pdf", "source.archive"] {
        ensure(
            original.get(path) == anchor.get(path)
                && anchor.get(path) == current.get(path)
                && current[path].0 == fs::read(projection.join(path))?,
            "original, anchor, current and SDK manuscript binaries differ",
        )?;
    }
    if enriched {
        crate::publisher::verify_collection_citation(&projection, &Http::new()?)?;
    }
    Ok(CollectionReplay {
        current,
        changed,
        anchor,
        anchor_revision,
    })
}

fn archive_path(version: &Value, name: &str) -> String {
    format!("versions/v{version}/publication/{name}")
}

fn provenance(replay: &CollectionReplay, version: &Value) -> Value {
    json!({"schema":"mathesis.collection-conversion-archive.v1",
        "anchor_revision":replay.anchor_revision,
        "newly_materialized":true,
        "files":replay.anchor.iter().map(|(name,(bytes,mode))|(archive_path(version,name),json!({"sha256":sha(bytes),"git_blob":blob_sha(bytes),"mode":mode}))).collect::<BTreeMap<_,_>>()})
}

/// Existing registration resolver uses admitted tbook parser and issue
/// marker/source pairs. Preserve old registration identity while selecting
/// current public routing. Material location was independently authenticated
/// before the ordinary collection replay.
fn relocated_site(
    state: &Value,
    authored: &content::Tree,
    stage: &Path,
    template: &Path,
    api: &mut dyn Api,
) -> Result<Vec<u8>> {
    let repo = material_location::slug(state)?;
    let work = s(&state["identity"]["paper"]["id"]);
    let location = &state["material_repository_location"];
    let plan = read(&stage.join("plan.json"))?;
    let aliases = arr(&plan["config"]["repository_aliases"][work]);
    let old = s(&location["original_repository"]);
    ensure(
        aliases
            .first()
            .is_some_and(|alias| old == format!("{ORG}/{}", s(alias))),
        "collection registration alias differs",
    )?;
    let info = api.repo(repo, false)?.ok_or_else(|| {
        Error::Retryable("collection registration destination unavailable".into())
    })?;
    let provider_id = location["provider_repository_id"].as_u64();
    ensure(
        provider_id.is_some_and(|id| id > 0 && info["id"] == id)
            && info["full_name"] == material_location::repository(state)
            && info["private"] == false
            && info["archived"] == false,
        "collection registration provider differs",
    )?;
    let remote = crate::github::State {
        branch: "main".into(),
        parent: s(&state["paper_commit"]).into(),
        tree: String::new(),
        entries: tree_entries(authored),
    };
    let mut saved = BTreeMap::new();
    for path in ["paper.json", GENERATED, "site.toml", "README.md"] {
        let (bytes, mode) = authored.get(path).ok_or_else(|| {
            Error::Invalid(format!("collection conversion input missing: {path}"))
        })?;
        ensure(
            mode == "100644",
            "collection conversion metadata mode differs",
        )?;
        saved.insert(path.into(), bytes.clone());
    }
    let output = crate::registration::relocate(
        &mut SavedBook(authored, Some(api)),
        repo,
        &remote,
        template,
        &saved,
        work,
        crate::registration::AliasNavigation {
            aliases,
            provider_id,
            lookup: &mut |requested| {
                ensure(requested == old, "unreviewed collection registration alias")?;
                Ok(info.clone())
            },
        },
    )?;
    Ok(output["site.toml"].clone())
}

fn install_tree(repo: &Path, expected: &content::Tree) -> Result<()> {
    let actual = content::working_tree(repo)?;
    let mut removed = Vec::new();
    for (name, current) in &actual {
        if !expected.contains_key(name) {
            let path = confined(repo, name)?;
            fs::remove_file(&path)?;
            removed.push(path);
        } else if expected[name] != *current {
            let (bytes, mode) = &expected[name];
            put_file(&confined(repo, name)?, bytes, mode)?;
        }
    }
    for (name, (bytes, mode)) in expected {
        if !actual.contains_key(name) {
            put_file(&confined(repo, name)?, bytes, mode)?;
        }
    }
    for path in removed {
        prune_removed_parents(repo, &path)?;
    }
    Ok(())
}

/// Compose the authored snapshot from the native legacy projection of current
/// publisher bytes and the already verified saved authoring. The new immutable
/// alias archive is produced by the ordinary publication snapshot owner, using
/// the exact earlier anchor projection. Its original history source remains R.
fn prepare(
    replay: &CollectionReplay,
    state: &Value,
    repo: &Path,
    stage: &Path,
    template: &Path,
    api: &mut dyn Api,
) -> Result<Value> {
    let paper = &state["identity"]["paper"];
    let work = s(&paper["id"]);
    let version = &paper["version"];
    let original_revision = s(&state["paper_commit"]);
    let authored = content::working_tree(repo)?;
    let old_history = authored
        .get(HISTORY)
        .ok_or_else(|| Error::Invalid("collection conversion lacks original history".into()))?;
    let old_history_value: Value = serde_json::from_slice(&old_history.0)?;
    ensure(
        old_history_value["source_commit"] == original_revision && old_history.1 == "100644",
        "collection conversion changed the original history source",
    )?;
    let site = relocated_site(state, &authored, stage, template, api)?;
    let scratch = tempfile::tempdir()?;
    let projection = stage
        .join("output/papers")
        .join(material_location::slug(state)?);
    let legacy = scratch.path().join("book-input");
    crate::collection::legacy_projection(&projection, &legacy)?;
    let current_frozen = content::frozen(&legacy)?;
    let mut candidate = authored.clone();
    for name in arr(&current_frozen["generated_paths"])
        .iter()
        .map(s)
        .chain(std::iter::once(GENERATED))
    {
        candidate.insert(
            name.into(),
            (
                fs::read(confined(&legacy, name)?)?,
                mode(&legacy.join(name))?,
            ),
        );
    }
    candidate.insert("site.toml".into(), (site, "100644".into()));
    // `migration_tree` validates the current collection's entire scientific
    // record. Native `front` deterministically appends the generated guide.
    // For this validation the source projection's README prefix is complete.
    install_tree(repo, &candidate)?;
    run(
        &content::paper_args_at(repo, &["front"], Some(template))?,
        Some(repo),
    )?;
    let candidate = content::working_tree(repo)?;
    let migrated = content::migration_tree(
        &replay.current,
        &candidate,
        work,
        version,
        original_revision,
    )?;
    ensure(
        migrated.get(HISTORY) == Some(old_history),
        "collection conversion changed prior history",
    )?;
    let anchor_input = scratch.path().join("anchor");
    for (name, (bytes, mode)) in &replay.anchor {
        put_file(&confined(&anchor_input, name)?, bytes, mode)?;
    }
    let anchor_record: Value = serde_json::from_slice(&replay.anchor["paper.json"].0)?;
    let anchor_slug = s(&anchor_record["work"]["repository_name"]);
    let migrated_state = crate::github::State {
        branch: "main".into(),
        parent: original_revision.into(),
        tree: String::new(),
        entries: tree_entries(&migrated),
    };
    let additions = crate::publisher::publication_snapshot(
        &mut SavedBook(&migrated, None),
        anchor_slug,
        &migrated_state,
        &anchor_input,
    )?;
    let mut expected = migrated;
    for (name, bytes) in additions {
        ensure(
            name == HISTORY
                || replay
                    .anchor
                    .keys()
                    .any(|path| archive_path(version, path) == name),
            "anchor snapshot introduced unrelated files",
        )?;
        expected.insert(name, (bytes, "100644".into()));
    }
    install_tree(repo, &expected)?;
    run(
        &content::paper_args_at(repo, &["check", "--layout-only"], Some(template))?,
        Some(repo),
    )?;
    Ok(provenance(replay, version))
}

pub(super) fn stage(
    state: &Value,
    original: &content::Tree,
    remote: &crate::github::State,
    repo: &Path,
    stage: &Path,
    template: &Path,
    api: &mut dyn Api,
) -> Result<Value> {
    let replay = replay(state, original, remote, stage, api)?;
    prepare(&replay, state, repo, stage, template, api)
}

/// The final checked source tree is validated against the same collection replay.
/// The stored QA inventory also binds all authoring, machinery and products.
pub(super) fn publication(
    state: &Value,
    original: &content::Tree,
    remote: &crate::github::State,
    repo: &Path,
    stage: &Path,
    template: &Path,
    adaptation: &Value,
    api: &mut dyn Api,
) -> Result<BTreeSet<String>> {
    let replay = replay(state, original, remote, stage, api)?;
    let paper = &state["identity"]["paper"];
    let work = s(&paper["id"]);
    let version = &paper["version"];
    ensure(
        adaptation["collection_conversion_archive"] == provenance(&replay, version)
            && adaptation["checked_remote_revision"] == remote.parent
            && adaptation["checked_remote_tree"] == remote.tree,
        "collection conversion publication remote/anchor differs from the checked QA source",
    )?;
    let actual = content::working_tree(repo)?;
    let mut history: Value = serde_json::from_slice(&actual[HISTORY].0)?;
    let mut authored = actual.clone();
    for (name, entry) in &replay.anchor {
        let path = archive_path(version, name);
        ensure(
            actual.get(&path) == Some(entry) && history["sha256"][&path] == sha(&entry.0),
            "checked anchor archive differs",
        )?;
        history["sha256"].as_object_mut().unwrap().remove(&path);
        authored.remove(&path);
    }
    authored.insert(HISTORY.into(), (packed(&history), "100644".into()));
    let migrated = content::migration_tree(
        &replay.current,
        &authored,
        work,
        version,
        s(&state["paper_commit"]),
    )?;
    ensure(
        migrated == authored,
        "checked current collection conversion lost original bytes",
    )?;
    let projection = stage
        .join("output/papers")
        .join(material_location::slug(state)?);
    let scratch = tempfile::tempdir()?;
    let legacy = scratch.path().join("current");
    crate::collection::legacy_projection(&projection, &legacy)?;
    ensure(
        fs::read(legacy.join(GENERATED))? == actual[GENERATED].0,
        "checked book generated inventory differs from the current publisher",
    )?;
    ensure(
        fs::read(legacy.join("paper.json"))? == actual["paper.json"].0,
        "checked book current metadata differs",
    )?;
    ensure(
        relocated_site(state, &actual, stage, template, api)? == actual["site.toml"].0,
        "checked book registration/navigation differs",
    )?;
    Ok(replay.changed)
}

#[cfg(test)]
pub(crate) fn test_actual(state: &Value, repo: &Path, template: &Path, workspace: &Path) {
    struct ReadOnly;
    impl Api for ReadOnly {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            missing: bool,
        ) -> Result<Option<Value>> {
            assert_eq!(method, "GET");
            assert!(body.is_none());
            let result = std::process::Command::new("gh")
                .args(["api", path])
                .output()?;
            if !result.status.success() {
                if missing && String::from_utf8_lossy(&result.stderr).contains("404") {
                    return Ok(None);
                }
                return Err(Error::Invalid(format!(
                    "fixture source read unavailable at {path}"
                )));
            }
            Ok(Some(serde_json::from_slice(&result.stdout)?))
        }
    }
    let mut api = ReadOnly;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = read(&root.join("publisher.json")).unwrap();
    let mut state = state.clone();
    let work = s(&state["identity"]["paper"]["id"]).to_owned();
    state["material_repository_location"] = config["repository_material_locations"][&work].clone();
    let repo_name = material_location::slug(&state).unwrap();
    let base = s(&state["paper_commit"]);
    let version = &state["identity"]["paper"]["version"];
    assert!(material_location::authenticate(root, &state, &mut api)
        .unwrap()
        .is_some());
    let remote = api.state(repo_name).unwrap();
    let source = workspace.join("original-collection");
    content::checkout(material_location::repository(&state), &source, Some(base)).unwrap();
    let original = content::tracked_tree(&source).unwrap();
    content::attach_history(&source, repo, &work, version, base).unwrap();
    let original_authored = content::working_tree(repo).unwrap();
    let current = workspace.join("current-collection");
    content::checkout(
        material_location::repository(&state),
        &current,
        Some(&remote.parent),
    )
    .unwrap();
    let h = content::tracked_tree(&current).unwrap();
    checked_book_rebase(&h, &h, &remote).unwrap();
    let stage = workspace.join("factory-stage");
    let projection = stage.join("output/papers").join(repo_name);
    let marker = content::frozen(&current).unwrap();
    for name in arr(&marker["generated_paths"])
        .iter()
        .map(s)
        .chain(std::iter::once(GENERATED))
    {
        put_file(&projection.join(name), &h[name].0, &h[name].1).unwrap();
    }
    let metadata: Value = serde_json::from_slice(&h["paper.json"].0).unwrap();
    let detail = Http::new()
        .unwrap()
        .json(
            &format!(
                "{}/api/v1/collected-papers/{}?version={}",
                s(&config["api_base"]),
                work,
                version
            ),
            8 * 1024 * 1024,
        )
        .unwrap();
    let collection = stage.join("papers").join(repo_name);
    // Replay the ordinary collection producer from actual published SDK bytes
    // and live public detail. The existing immutable historical versions are
    // then carried by the ordinary publisher, rather than by the test fixture.
    crate::collection::prepare(&projection, &detail, &collection, s(&config["api_base"])).unwrap();
    // This is an actual previously published stage reconstruction. Its
    // immutable deployment pin belongs to the observed public tree, independent
    // of the new control binary compiling this regression test.
    let lock = crate::control_pin::LOCK;
    put_file(&collection.join(lock), &h[lock].0, &h[lock].1).unwrap();
    let mapping = read(&root.join("repositories.json")).unwrap();
    write(
        &stage.join("plan.json"),
        &json!({"mapping":mapping,"original_mapping":mapping,"allow_list":read(&root.join("publish.json")).unwrap(),"config":config,"collection_works":[work]}),
    )
    .unwrap();
    for (name, target) in [
        ("archive-index.json", "output/catalog/archive-index.json"),
        ("factory.json", "factory/factory.json"),
    ] {
        atomic(&stage.join(target), &fs::read(root.join(name)).unwrap()).unwrap();
    }
    let producer = read(&root.join("production.json")).unwrap();
    let production_template = workspace.join("production-template");
    run(
        &[
            "git".into(),
            "clone".into(),
            "--shared".into(),
            "--no-checkout".into(),
            template.to_string_lossy().into_owned(),
            production_template.to_string_lossy().into_owned(),
        ],
        None,
    )
    .unwrap();
    run_git(
        &production_template,
        &["checkout", "--detach", s(&producer["template_commit"])],
    )
    .unwrap();
    std::os::unix::fs::symlink(template, stage.join("template")).unwrap();
    write(
        &stage.join("seal.json"),
        &crate::publisher::seal_files(&stage).unwrap(),
    )
    .unwrap();
    let selected =
        stage_adaptation::select(root, &stage, &state, &production_template, &producer).unwrap();
    let run = workspace.join("run");
    let env = json!({"publisher_stage":selected.binding,"template_path":selected.template});
    write(&run.join("envelope.json"), &env).unwrap();
    let replay = replay(&state, &original, &remote, &stage, &mut api).unwrap();
    assert_eq!(replay.current, h);
    // Reject unknown entries, altered manuscript bytes/modes and history
    // before admitting any conversion. Simulate provider tree mismatch only.
    for name in [
        "paper.pdf",
        "source.archive",
        "versions/v2/paper.json",
        "formalization/nodes.json",
    ] {
        let mut bad = remote.clone();
        bad.entries.get_mut(name).unwrap()["sha"] = json!("0".repeat(40));
        assert!(checked_book_rebase(&original, &replay.current, &bad).is_err());
        let mut bad = remote.clone();
        bad.entries.get_mut(name).unwrap()["mode"] = json!("100755");
        assert!(checked_book_rebase(&original, &replay.current, &bad).is_err());
    }
    let mut bad = remote.clone();
    bad.entries.insert(
        "unexpected.md".into(),
        json!({"type":"blob","mode":"100644","sha":"1".repeat(40)}),
    );
    assert!(checked_book_rebase(&original, &replay.current, &bad).is_err());
    let archive = prepare(&replay, &state, repo, &stage, template, &mut api).unwrap();
    // Full native QA needs the renderer's pinned Pandoc. The production
    // preflight runs before this image is available and checks layout there;
    // the existing host QA then checks the complete book.
    crate::common::run(
        &content::paper_args_at(repo, &["check", "--complete"], Some(template)).unwrap(),
        Some(repo),
    )
    .unwrap();
    let actual = content::working_tree(repo).unwrap();
    let actual_paper: Value = serde_json::from_slice(&actual["paper.json"].0).unwrap();
    assert_eq!(actual_paper["work"], metadata["work"]);
    assert_eq!(actual["CITATION.cff"], h["CITATION.cff"]);
    assert_eq!(actual["paper.pdf"], original["paper.pdf"]);
    assert_eq!(
        actual["manuscript/original-source.archive"],
        original["source.archive"]
    );
    for (name, value) in &original_authored {
        if name.starts_with("books/")
            || name.starts_with("versions/")
            || name == ".mathesis/book.json"
            || name == ".mathesis/REVIEW.md"
            || name == ".mathesis/review.json"
        {
            assert_eq!(
                actual.get(name),
                Some(value),
                "authored/history bytes {name}"
            );
        }
    }
    let adaptation = json!({"key":state["key"],"identity":state["identity"],"original_source_archive_sha256":state["source_archive_sha256"],"consumed_source_archive_sha256":state["source_archive_sha256"],"publisher_stage":env["publisher_stage"],"retained_originals":{},"collection_conversion_archive":archive});
    write(&run.join("source-template-adaptation.json"), &adaptation).unwrap();
    record_source_restore_tree(repo, &run, &env, &remote).unwrap();
    let admitted = stage_adaptation::admit_restore(&state, repo, &run).unwrap();
    let capability = &admitted["source_restore_recovery"];
    assert_eq!(capability["checked_remote_revision"], remote.parent);
    assert_eq!(capability["checked_remote_tree"], remote.tree);
    assert_eq!(
        capability["handoff_sha256"],
        sha(&fs::read(run.join("cma-handoff.json")).unwrap())
    );
    assert_eq!(capability["publisher_stage"]["source_revision"], base);
    assert_eq!(
        capability["restored_source_inventory_sha256"],
        digest(&content::source_inventory(repo).unwrap())
    );
    let adaptation = read(&run.join("source-template-adaptation.json")).unwrap();
    let changed = publication(
        &state,
        &original,
        &remote,
        repo,
        &stage,
        template,
        &adaptation,
        &mut api,
    )
    .unwrap();
    assert_eq!(changed, replay.changed);
    // Future ordinary book publication must retain the exact anchor snapshot.
    // The owner citation validator's known navigation contract is applicable
    // because the authentic anchor and current SDK differ only by repository.
    crate::publisher::test_collection_citation_alias(
        &projection,
        &replay.anchor["paper.json"].0,
        &actual[HISTORY].0,
    )
    .unwrap();
    let future_state = crate::github::State {
        branch: "main".into(),
        parent: remote.parent.clone(),
        tree: remote.tree.clone(),
        entries: tree_entries(&actual),
    };
    let future = crate::publisher::publication_snapshot(
        &mut SavedBook(&actual, None),
        repo_name,
        &future_state,
        &projection,
    )
    .unwrap();
    for (name, bytes) in future {
        assert_eq!(
            actual[&name].0, bytes,
            "future owner publication changed {name}"
        );
    }
    let history_output = workspace.join("history-output");
    fs::create_dir(&history_output).unwrap();
    crate::common::run(
        &content::paper_args_at(
            repo,
            &[
                "history",
                "--work",
                &work,
                "--out",
                &history_output.to_string_lossy(),
            ],
            Some(template),
        )
        .unwrap(),
        Some(repo),
    )
    .unwrap();
    for (name, (bytes, _)) in &actual {
        if name.starts_with("versions/") {
            assert_eq!(fs::read(history_output.join(name)).unwrap(), *bytes);
        }
    }
    println!("{work}: cumulative current metadata, {} changed paths, exact historical and authoring bytes, native complete check, final publication replay and future citation binding passed",changed.len());
}

#[test]
fn collection_metadata_only_admits_defaults_absent_doi_and_alias() {
    let old = json!({"work":{"work":"fixture","current_version":2,"repository_name":"old","doi":null,"concept_doi":null,"authors":[{"name":"Author"}],"versions":[{"revision":2}],"title":"Paper"},"files":{"source":{"sha256":"abc"}},"proof":{"checked":false}});
    let mut anchor = old.clone();
    anchor["work"]["kind"] = json!("note");
    anchor["work"]["versions"][0]["version_label"] = Value::Null;
    anchor["work"]["versions"][0]["changelog"] = Value::Null;
    anchor["work"]["doi"] = json!("10.5281/zenodo.100");
    anchor["work"]["concept_doi"] = json!("10.5281/zenodo.99");
    let mut current = anchor.clone();
    current["work"]["repository_name"] = json!("new");
    assert!(checked_metadata(&old, &anchor, &current).unwrap());
    for (path, replacement) in [
        ("/work/authors/0/name", json!("Different author")),
        ("/work/title", json!("Other title")),
        ("/work/versions/0/changelog", json!("New result")),
        ("/files/source/sha256", json!("def")),
        ("/proof/checked", json!(true)),
        ("/work/kind", json!("conjecture")),
    ] {
        let mut a = anchor.clone();
        let mut c = current.clone();
        *a.pointer_mut(path).unwrap() = replacement.clone();
        *c.pointer_mut(path).unwrap() = replacement;
        assert!(
            checked_metadata(&old, &a, &c).is_err(),
            "scientific change admitted: {path}"
        );
    }
    let mut legacy_with_doi = old.clone();
    legacy_with_doi["work"]["doi"] = json!("10.5281/zenodo.200");
    assert!(checked_metadata(&legacy_with_doi, &anchor, &current).is_err());
    let mut invalid_current = current.clone();
    invalid_current["work"]["kind"] = json!("paper");
    assert!(checked_metadata(&old, &anchor, &invalid_current).is_err());
}
