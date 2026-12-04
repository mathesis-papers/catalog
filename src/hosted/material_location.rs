//! Read same-provider navigation only from reviewed Catalog migration controls.
use super::*;
use crate::github::{Api, State};

pub(super) fn repository(state: &Value) -> &str {
    state["material_repository_location"]["current_repository"]
        .as_str()
        .unwrap_or_else(|| s(&state["identity"]["paper"]["repository"]))
}
pub(super) fn slug(state: &Value) -> Result<&str> {
    repository(state)
        .strip_prefix(&format!("{ORG}/"))
        .filter(|name| matches(r"^[A-Za-z0-9_.-]+$", name))
        .ok_or_else(|| Error::Invalid("invalid material repository".into()))
}

fn commit(api: &mut dyn Api, repo: &str, revision: &str) -> Result<Value> {
    full_sha(revision)?;
    let value = api
        .call(
            "GET",
            &format!("/repos/{repo}/git/commits/{revision}"),
            None,
            false,
        )?
        .ok_or_else(|| Error::Retryable("material source commit unavailable".into()))?;
    ensure(value["sha"] == revision, "material source commit differs")?;
    full_sha(s(&value["tree"]["sha"]))?;
    Ok(value)
}
pub(super) fn ancestor(api: &mut dyn Api, repo: &str, base: &str, head: &str) -> Result<()> {
    full_sha(base)?;
    full_sha(head)?;
    if base == head {
        return Ok(());
    }
    let compare = api
        .call(
            "GET",
            &format!("/repos/{repo}/compare/{base}...{head}"),
            None,
            false,
        )?
        .ok_or_else(|| Error::Retryable("material source ancestry unavailable".into()))?;
    ensure(
        compare["merge_base_commit"]["sha"] == base && compare["status"] == "ahead",
        "material source ancestry differs",
    )
}
fn tree(api: &mut dyn Api, repo: &str, revision: &str) -> Result<Value> {
    let commit = commit(api, repo, revision)?;
    let pin = s(&commit["tree"]["sha"]);
    let result = api
        .call(
            "GET",
            &format!("/repos/{repo}/git/trees/{pin}?recursive=1"),
            None,
            false,
        )?
        .ok_or_else(|| Error::Retryable("material source tree unavailable".into()))?;
    ensure(
        result["sha"] == pin && result["truncated"] == false && result["tree"].is_array(),
        "material source tree differs",
    )?;
    Ok(result)
}
fn blob(api: &mut dyn Api, repo: &str, tree: &Value, path: &str) -> Result<Vec<u8>> {
    safe_path(path)?;
    let entries: Vec<_> = arr(&tree["tree"])
        .iter()
        .filter(|entry| {
            entry["path"] == path && entry["type"] == "blob" && entry["mode"] == "100644"
        })
        .collect();
    ensure(
        entries.len() == 1,
        "material source blob absent or duplicated",
    )?;
    api.blob(
        repo.strip_prefix(&format!("{ORG}/"))
            .ok_or_else(|| Error::Invalid("invalid material repository".into()))?,
        entries[0],
    )
}

/// Fetch the reviewed rename anchor for the first authored collection archive.
/// The original source revision and this anchor are deliberately independent.
pub(super) fn collection_anchor(
    state: &Value,
    remote: &State,
    api: &mut dyn Api,
) -> Result<(String, content::Tree)> {
    let location = &state["material_repository_location"];
    let name = slug(state)?;
    let repository = repository(state);
    let original = s(&location["original_repository"]);
    let revision = s(&location["original_revision"]);
    let saved = state["publication_base"]
        .as_str()
        .unwrap_or_else(|| s(&state["paper_commit"]));
    let info = api
        .repo(name, false)?
        .ok_or_else(|| Error::Retryable("collection destination unavailable".into()))?;
    ensure(
        location["schema"] == "mathesis.material-repository-location.v1"
            && location["current_repository"] == repository
            && location["original_repository"] == state["identity"]["paper"]["repository"]
            && location["provider_repository_id"]
                .as_u64()
                .is_some_and(|id| id > 0 && info["id"] == id)
            && info["full_name"] == repository
            && info["private"] == false
            && info["archived"] == false,
        "collection anchor provider identity differs",
    )?;
    ancestor(api, repository, saved, revision)?;
    ancestor(api, repository, revision, &remote.parent)?;
    let tree = tree(api, repository, revision)?;
    ensure(
        tree["sha"] == location["original_tree"],
        "collection anchor tree differs",
    )?;
    let mut out = content::Tree::new();
    for path in ["paper.json", "paper.pdf", "source.archive"] {
        let bytes = blob(api, repository, &tree, path)?;
        if path == "paper.json" {
            let metadata: Value = serde_json::from_slice(&bytes)?;
            ensure(
                sha(&bytes) == location["original_paper_sha256"]
                    && metadata["work"]["work"] == state["identity"]["paper"]["id"]
                    && metadata["work"]["current_version"] == state["identity"]["paper"]["version"]
                    && original == format!("{ORG}/{}", s(&metadata["work"]["repository_name"])),
                "collection anchor work/version/routing differs",
            )?;
        }
        out.insert(path.into(), (bytes, "100644".into()));
    }
    Ok((revision.into(), out))
}

pub(super) fn authenticate(root: &Path, state: &Value, api: &mut dyn Api) -> Result<Option<Value>> {
    let paper = &state["identity"]["paper"];
    let work = s(&paper["id"]);
    let old = s(&paper["repository"]);
    let mapping_path = root.join("repositories.json");
    if !mapping_path.exists() {
        // Saved-only reconciliation has always worked without fresh-admission
        // inventory. A migrated location still needs its reviewed controls.
        let configured = if root.join("publisher.json").is_file() {
            !read(&root.join("publisher.json"))?["repository_material_locations"][work].is_null()
        } else {
            false
        };
        ensure(
            !configured && state["material_repository_location"].is_null(),
            "reviewed material location requires current mapping",
        )?;
        return Ok(None);
    }
    let mapping = read(&mapping_path)?;
    let Some(current) = mapping[work].as_str() else {
        return Ok(None);
    };
    let current = format!("{ORG}/{current}");
    if current == old {
        return Ok(None);
    }
    let config = read(&root.join("publisher.json"))?;
    let location = &config["repository_material_locations"][work];
    let observation = &location["observation"];
    let revision = s(&location["original_revision"]);
    let original_tree = s(&location["original_tree"]);
    let id = location["provider_repository_id"]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or_else(|| {
            Error::Invalid("missing reviewed material repository migration evidence".into())
        })?;
    ensure(
        location["schema"] == "mathesis.material-repository-location.v1"
            && location["work"] == work
            && location["version"] == paper["version"]
            && location["original_repository"] == old
            && location["current_repository"] == current
            && observation["state"] == "renamed"
            && observation["repository_id"] == id
            && observation["revision"] == revision
            && observation["tree"] == original_tree
            && old == format!("{ORG}/{}", s(&observation["old"]))
            && current == format!("{ORG}/{}", s(&observation["new"])),
        "reviewed material location differs",
    )?;
    for hash in [
        &location["original_paper_sha256"],
        &location["migration_plan_sha256"],
        &location["pdf"]["sha256"],
        &location["source"]["sha256"],
    ] {
        ensure(
            matches(r"^[a-f0-9]{64}$", s(hash)),
            "invalid material migration digest",
        )?;
    }
    full_sha(s(&observation["compatibility_revision"]))?;
    full_sha(original_tree)?;
    let name = current.strip_prefix(&format!("{ORG}/")).unwrap();
    let info = api
        .repo(name, false)?
        .ok_or_else(|| Error::Retryable("material destination unavailable".into()))?;
    ensure(
        info["id"] == id
            && info["full_name"] == current
            && info["private"] == false
            && info["archived"] == false,
        "material destination identity differs",
    )?;
    let head = api.state(name)?;
    let origin = commit(api, &current, revision)?;
    ensure(
        origin["tree"]["sha"] == original_tree,
        "material migration original tree differs",
    )?;
    ancestor(api, &current, revision, &head.parent)?;
    let original = tree(api, &current, revision)?;
    let original_paper = blob(api, &current, &original, "paper.json")?;
    ensure(
        sha(&original_paper) == location["original_paper_sha256"],
        "material migration original paper differs",
    )?;
    let original_paper: Value = serde_json::from_slice(&original_paper)?;
    ensure(
        original_paper["work"]["work"] == work
            && original_paper["work"]["current_version"] == paper["version"],
        "material migration original work/version differs",
    )?;
    let saved = s(&state["paper_commit"]);
    ancestor(api, &current, saved, revision)?;
    if let Some(base) = state["publication_base"].as_str() {
        ancestor(api, &current, base, &head.parent)?;
    }
    if let Some(published) = state["published_commit"].as_str() {
        ancestor(api, &current, published, &head.parent)?;
    }
    let saved_tree = tree(api, &current, saved)?;
    let saved_paper: Value =
        serde_json::from_slice(&blob(api, &current, &saved_tree, "paper.json")?)?;
    ensure(
        saved_paper["work"]["work"] == work
            && saved_paper["work"]["current_version"] == paper["version"],
        "saved material paper identity differs",
    )?;
    let current_tree = tree(api, &current, &head.parent)?;
    let current_paper: Value =
        serde_json::from_slice(&blob(api, &current, &current_tree, "paper.json")?)?;
    ensure(
        current_paper["work"]["work"] == work
            && current_paper["work"]["current_version"] == paper["version"],
        "current material paper identity differs",
    )?;
    for (kind, canonical) in [("pdf", "paper.pdf"), ("source", "source.archive")] {
        let expected = &location[kind];
        ensure(
            state["identity"]["source_hashes"][canonical] == expected["sha256"],
            "saved material input digest differs from migration",
        )?;
        for (tree, descriptor) in [
            (&saved_tree, &saved_paper),
            (&original, &original_paper),
            (&current_tree, &current_paper),
        ] {
            let path = descriptor["files"][kind]["original_path"]
                .as_str()
                .or_else(|| descriptor["files"][kind]["path"].as_str())
                .unwrap_or(canonical);
            let data = blob(api, &current, tree, path)?;
            ensure(
                sha(&data) == expected["sha256"]
                    && data.len() == expected["bytes"]
                    && descriptor["work"][kind]["sha256"] == expected["sha256"],
                "material frozen source bytes differ from reviewed migration",
            )?;
        }
    }
    let works = read(&root.join("works.json"))?;
    let work_row = arr(&works["works"])
        .iter()
        .find(|row| row["work"] == work)
        .ok_or_else(|| Error::Invalid("current material work missing".into()))?;
    ensure(
        work_row["current_version"] == paper["version"]
            && ["pdf", "source"].into_iter().all(|kind| {
                work_row[kind]["sha256"] == location[kind]["sha256"]
                    && work_row[kind]["bytes"] == location[kind]["bytes"]
            }),
        "current material source edition differs",
    )?;
    if head.entries.contains_key(crate::paper_targets::REGISTRY) {
        let registry_bytes = api.blob(name, &head.entries[crate::paper_targets::REGISTRY])?;
        let registry: Value = serde_json::from_slice(&registry_bytes)?;
        let continuity = head
            .entries
            .get(crate::paper_targets::CONTINUITY_PATH)
            .ok_or_else(|| {
                Error::Invalid(
                    "enrolled material source requires native location continuity".into(),
                )
            })?;
        let bytes = api.blob(name, continuity)?;
        crate::paper_targets::location::authenticate_repository_origin(
            old,
            &registry,
            &info,
            &head.parent,
            Some(&bytes),
        )?;
    }
    Ok(Some(location.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    struct Remote {
        id: u64,
        head: String,
        saved: String,
        origin: String,
        tree: String,
        entries: BTreeMap<String, Value>,
        blobs: BTreeMap<String, Vec<u8>>,
        ancestry: bool,
    }
    impl Api for Remote {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            _: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            assert_eq!(method, "GET");
            if path.contains("/compare/") {
                let base = path
                    .split("/compare/")
                    .nth(1)
                    .unwrap()
                    .split("...")
                    .next()
                    .unwrap();
                return Ok(Some(
                    json!({"merge_base_commit":{"sha":base},"status":if self.ancestry{"ahead"}else{"diverged"}}),
                ));
            }
            if path.contains("/git/commits/") {
                let sha = path.rsplit('/').next().unwrap();
                assert!([&self.saved, &self.origin, &self.head]
                    .iter()
                    .any(|item| *item == sha));
                return Ok(Some(json!({"sha":sha,"tree":{"sha":self.tree}})));
            }
            if path.contains("/git/trees/") {
                return Ok(Some(
                    json!({"sha":self.tree,"truncated":false,"tree":self.entries.values().collect::<Vec<_>>()}),
                ));
            }
            Err(Error::Invalid("unexpected provider path".into()))
        }
        fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
            assert_eq!(name, "new");
            Ok(Some(
                json!({"id":self.id,"full_name":"mathesis-papers/new","private":false,"archived":false}),
            ))
        }
        fn state(&mut self, name: &str) -> Result<State> {
            assert_eq!(name, "new");
            Ok(State {
                branch: "main".into(),
                parent: self.head.clone(),
                tree: self.tree.clone(),
                entries: self.entries.clone(),
            })
        }
        fn blob(&mut self, name: &str, entry: &Value) -> Result<Vec<u8>> {
            assert_eq!(name, "new");
            Ok(self.blobs[s(&entry["path"])].clone())
        }
    }
    #[test]
    fn verifies_reviewed_provider_identity_and_preserves_original_saved_source() {
        let root = tempfile::tempdir().unwrap();
        let pdf = b"exact pdf".to_vec();
        let source = b"exact source".to_vec();
        let pdf_desc = json!({"sha256":sha(&pdf),"bytes":pdf.len()});
        let source_desc = json!({"sha256":sha(&source),"bytes":source.len()});
        let work = json!({"work":"work","current_version":1,"pdf":pdf_desc,"source":source_desc});
        let paper = packed(
            &json!({"work":work,"files":{"pdf":{"path":"paper.pdf"},"source":{"path":"source.archive"}}}),
        );
        let saved = "a".repeat(40);
        let pre = "b".repeat(40);
        let head = "c".repeat(40);
        let tree = "d".repeat(40);
        let row = json!({"schema":"mathesis.material-repository-location.v1","work":"work","version":1,"original_repository":"mathesis-papers/old","current_repository":"mathesis-papers/new","provider_repository_id":123,"original_revision":pre,"original_tree":tree,"original_paper_sha256":sha(&paper),"pdf":pdf_desc,"source":source_desc,"migration_plan_sha256":"e".repeat(64),"observation":{"state":"renamed","repository_id":123,"old":"old","new":"new","revision":pre,"tree":tree,"compatibility_revision":"f".repeat(40)}});
        write(
            &root.path().join("repositories.json"),
            &json!({"work":"new"}),
        )
        .unwrap();
        write(&root.path().join("works.json"), &json!({"works":[work]})).unwrap();
        write(
            &root.path().join("publisher.json"),
            &json!({"repository_material_locations":{"work":row}}),
        )
        .unwrap();
        let blobs: BTreeMap<String, Vec<u8>> = BTreeMap::from([
            ("paper.json".into(), paper),
            ("paper.pdf".into(), pdf),
            ("source.archive".into(), source),
        ]);
        let entries = blobs
            .iter()
            .map(|(path, bytes)| {
                (
                    path.clone(),
                    json!({"path":path,"type":"blob","mode":"100644","sha":blob_sha(bytes)}),
                )
            })
            .collect();
        let mut remote = Remote {
            id: 123,
            head,
            saved: saved.clone(),
            origin: pre,
            tree,
            entries,
            blobs,
            ancestry: true,
        };
        let mut state = json!({"identity":{"paper":{"id":"work","version":1,"repository":"mathesis-papers/old","title":"Old title"},"source_hashes":{"paper.pdf":pdf_desc["sha256"],"source.archive":source_desc["sha256"]}},"paper_commit":saved,"key":"original-key","request":{"same":"original"}});
        let original = state.clone();
        assert_eq!(
            authenticate(root.path(), &state, &mut remote).unwrap(),
            Some(row.clone())
        );
        state["material_repository_location"] = row;
        assert_eq!(repository(&state), "mathesis-papers/new");
        assert_eq!(state["identity"], original["identity"]);
        assert_eq!(state["request"], original["request"]);
        remote.id = 999;
        assert!(authenticate(root.path(), &state, &mut remote).is_err());
        remote.id = 123;
        remote.ancestry = false;
        assert!(authenticate(root.path(), &state, &mut remote).is_err());
        remote.ancestry = true;
        remote.blobs.insert("paper.pdf".into(), b"changed".to_vec());
        assert!(authenticate(root.path(), &state, &mut remote).is_err());
        write(&root.path().join("publisher.json"), &json!({})).unwrap();
        assert!(authenticate(root.path(), &state, &mut remote).is_err());
    }
}
