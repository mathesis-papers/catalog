use super::*;
use serde_json::json;

fn sources() -> BTreeMap<String, Vec<u8>> {
    [
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "src/lib.rs",
        "src/main.rs",
        "src/common.rs",
        "src/github.rs",
        "src/pages.rs",
        "controls/collection-pages.yml",
        "publisher.json",
        "contracts/input.json",
        "resources/policy.txt",
        "scripts/entry",
        "tests/check.rs",
    ]
    .into_iter()
    .map(|path| {
        (
            path.into(),
            format!("Pinned fixture source for {path}\n").into_bytes(),
        )
    })
    .collect()
}

// Git itself supplies independently constructed Merkle trees for these bounded
// transport fixtures. No executable source or provider authoring is run.
fn snapshot(files: &BTreeMap<String, Vec<u8>>) -> Value {
    snapshot_mode(files, false)
}

fn snapshot_mode(files: &BTreeMap<String, Vec<u8>>, executable: bool) -> Value {
    let temp = tempfile::tempdir().unwrap();
    for (path, bytes) in files {
        atomic(&temp.path().join(path), bytes).unwrap();
    }
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            temp.path().join("scripts/entry"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    #[cfg(not(unix))]
    assert!(!executable, "executable-mode fixture requires Unix");
    cmd(&["git", "init", "-q"], Some(temp.path())).unwrap();
    cmd(&["git", "add", "-f", "--", "."], Some(temp.path())).unwrap();
    let tree = cmd(&["git", "write-tree"], Some(temp.path())).unwrap();
    let tree = tree.trim();
    let list = cmd(
        &["git", "ls-tree", "-r", "-t", "-z", tree],
        Some(temp.path()),
    )
    .unwrap();
    let entries = list
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(|line| {
            let (meta, path) = line.split_once('\t').unwrap();
            let fields = meta.split(' ').collect::<Vec<_>>();
            json!({"path":path,"mode":fields[0],"type":fields[1],"sha":fields[2]})
        })
        .collect::<Vec<_>>();
    json!({"sha":tree,"truncated":false,"tree":entries})
}

#[derive(Default)]
struct Catalog {
    commits: BTreeMap<String, Value>,
    trees: BTreeMap<String, Value>,
    blobs: BTreeMap<String, Vec<u8>>,
    reads: Vec<String>,
}
impl Catalog {
    fn add(&mut self, revision: &str, files: &BTreeMap<String, Vec<u8>>) {
        let tree = snapshot(files);
        self.install(revision, tree);
    }
    fn install(&mut self, revision: &str, tree: Value) {
        self.commits.insert(
            revision.into(),
            json!({"sha":revision,"tree":{"sha":tree["sha"]}}),
        );
        self.trees.insert(s(&tree["sha"]).into(), tree);
    }
    fn remote(&mut self, bytes: Vec<u8>) -> State {
        let hash = blob_sha(&bytes);
        self.blobs.insert(hash.clone(), bytes);
        State {
            branch: "main".into(),
            parent: "d".repeat(40),
            tree: "e".repeat(40),
            entries: BTreeMap::from([(
                LOCK.into(),
                json!({"path":LOCK,"type":"blob","mode":"100644","sha":hash}),
            )]),
        }
    }
    fn tree_for(&mut self, revision: &str) -> &mut Value {
        let id = s(&self.commits[revision]["tree"]["sha"]).to_owned();
        self.trees.get_mut(&id).unwrap()
    }
}
impl Api for Catalog {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        _: bool,
    ) -> Result<Option<Value>> {
        assert_eq!(method, "GET", "retention must not mutate any repository");
        assert!(body.is_none());
        self.reads.push(path.into());
        if let Some(revision) = path.strip_prefix("/repos/mathesis-papers/catalog/git/commits/") {
            return Ok(self.commits.get(revision).cloned());
        }
        if let Some(tree) = path.strip_prefix("/repos/mathesis-papers/catalog/git/trees/") {
            return Ok(self
                .trees
                .get(tree.strip_suffix("?recursive=1").unwrap())
                .cloned());
        }
        if let Some(hash) = path.strip_prefix("/repos/mathesis-papers/paper/git/blobs/") {
            return Ok(self
                .blobs
                .get(hash)
                .map(|bytes| json!({"encoding":"base64","content":b64(bytes)})));
        }
        panic!("unexpected immutable read: {path}");
    }
}

fn lock(revision: &str) -> Vec<u8> {
    packed(
        &json!({"schema":"mathesis.catalog-control-pin.v1","repository":"mathesis-papers/catalog","revision":revision}),
    )
}
fn current(revision: &str) -> BTreeMap<String, Vec<u8>> {
    BTreeMap::from([(LOCK.into(), lock(revision))])
}

#[test]
fn two_data_only_catalog_cycles_preserve_original_paper_bytes_without_a_second_ref_or_pages_trigger(
) {
    let first = "a".repeat(40);
    let second = "b".repeat(40);
    let third = "c".repeat(40);
    let mut api = Catalog::default();
    for (revision, generation) in [(&first, 1), (&second, 2), (&third, 3)] {
        let mut source = sources();
        for path in [
            "README.md",
            "snapshot.json",
            "works.json",
            "repositories.json",
            "materials/work/materials.json",
        ] {
            source.insert(
                path.into(),
                format!("generated catalog cycle {generation}\n").into_bytes(),
            );
        }
        api.add(revision, &source);
    }
    let original = format!(" \n{}\n", String::from_utf8(lock(&first)).unwrap()).into_bytes();
    let mut remote = api.remote(original.clone());
    let mut published = current(&first);
    published.insert(LOCK.into(), original.clone());
    published.insert(
        "paper.pdf".into(),
        b"unchanged archived paper fixture".to_vec(),
    );
    let marker = crate::collection::ownership(&published, "paper", &json!(1));
    published.insert(crate::collection::MARKER.into(), marker.clone());
    for (path, bytes) in &published {
        remote.entries.insert(
            path.clone(),
            json!({"path":path,"sha":blob_sha(bytes),"type":"blob","mode":"100644"}),
        );
    }
    for revision in [&second, &third] {
        let mut staged = published.clone();
        staged.insert(LOCK.into(), lock(revision));
        assert!(Retention::default()
            .preserve_compiled(&mut api, "paper", &remote, &mut staged, revision)
            .unwrap());
        assert_eq!(staged, published, "no changed blob exists to publish");
        assert_eq!(
            crate::collection::ownership(&staged, "paper", &json!(1)),
            marker,
            "no changed ownership marker exists to trigger a ref update or Pages push"
        );
        let receipt = api
            .sync(
                "paper",
                &staged,
                &|_| true,
                "Publish exact paper",
                Some(remote.clone()),
                &BTreeMap::new(),
            )
            .unwrap();
        assert_eq!(receipt["changed_paths"], 0);
        assert_eq!(receipt["before"], receipt["after"]);
    }
    assert_eq!(
        published[LOCK], original,
        "original lock whitespace is retained too"
    );
}

#[test]
fn real_source_control_contract_and_mode_changes_cannot_retain_an_old_pin() {
    let old = "a".repeat(40);
    let compiled = env!("MATHESIS_CATALOG_CONTROL_REVISION");
    for path in [
        "src/pages.rs",
        "publisher.json",
        "contracts/input.json",
        "resources/policy.txt",
        "scripts/entry",
        "tests/check.rs",
        "executable-mode",
    ] {
        let mut api = Catalog::default();
        let source = sources();
        api.add(&old, &source);
        let mut changed = source;
        if path == "executable-mode" {
            api.install(compiled, snapshot_mode(&changed, true));
        } else {
            changed.insert(path.into(), b"new independently admitted source".to_vec());
            api.add(compiled, &changed);
        }
        let remote = api.remote(lock(&old));
        let mut files = current(compiled);
        let expected = files.clone();
        assert!(
            !Retention::default()
                .preserve(&mut api, "paper", &remote, &mut files)
                .unwrap(),
            "{path}"
        );
        assert_eq!(files, expected, "{path}");
    }
}

#[test]
fn complete_git_tree_identity_rejects_truncation_missing_entries_duplicates_and_bad_objects() {
    for bad in [
        "truncated",
        "missing-flag",
        "missing-source",
        "omitted-entry",
        "duplicate",
        "bad-mode",
        "bad-sha",
        "wrong-root",
        "wrong-commit",
        "missing-commit",
    ] {
        let old = "a".repeat(40);
        let compiled = env!("MATHESIS_CATALOG_CONTROL_REVISION");
        let mut api = Catalog::default();
        api.add(compiled, &sources());
        let mut old_source = sources();
        old_source.insert("works.json".into(), b"generated old snapshot".to_vec());
        if bad == "missing-source" {
            old_source.remove("src/pages.rs");
        }
        api.add(&old, &old_source);
        match bad {
            "truncated" => api.tree_for(&old)["truncated"] = json!(true),
            "missing-flag" => {
                api.tree_for(&old)
                    .as_object_mut()
                    .unwrap()
                    .remove("truncated");
            }
            "omitted-entry" => {
                api.tree_for(&old)["tree"].as_array_mut().unwrap().pop();
            }
            "duplicate" => {
                let tree = api.tree_for(&old);
                let first = tree["tree"][0].clone();
                tree["tree"].as_array_mut().unwrap().push(first);
            }
            "bad-mode" => api.tree_for(&old)["tree"][0]["mode"] = json!("100664"),
            "bad-sha" => api.tree_for(&old)["tree"][0]["sha"] = json!("wrong"),
            "wrong-root" => api.tree_for(&old)["sha"] = json!("f".repeat(40)),
            "wrong-commit" => api.commits.get_mut(&old).unwrap()["sha"] = json!(compiled),
            "missing-commit" => {
                api.commits.remove(&old);
            }
            _ => {}
        }
        let remote = api.remote(lock(&old));
        let mut files = current(compiled);
        let expected = files.clone();
        assert!(
            Retention::default()
                .preserve(&mut api, "paper", &remote, &mut files)
                .is_err(),
            "{bad}"
        );
        assert_eq!(files, expected, "{bad}");
    }
}

#[test]
fn malformed_old_lock_or_nonregular_mode_falls_back_and_bad_blob_fails_without_retaining() {
    let compiled = env!("MATHESIS_CATALOG_CONTROL_REVISION");
    for bad in [
        "json",
        "schema",
        "repository",
        "revision",
        "extra",
        "mode",
        "blob",
    ] {
        let mut api = Catalog::default();
        let mut bytes = lock(compiled);
        match bad {
            "json" => bytes = b"not json".to_vec(),
            "schema" | "repository" | "revision" | "extra" => {
                let mut value: Value = serde_json::from_slice(&bytes).unwrap();
                value[bad] = json!("unsupported");
                bytes = packed(&value);
            }
            _ => {}
        }
        let mut remote = api.remote(bytes);
        if bad == "mode" {
            remote.entries.get_mut(LOCK).unwrap()["mode"] = json!("100755");
        }
        if bad == "blob" {
            let hash = s(&remote.entries[LOCK]["sha"]).to_owned();
            api.blobs.insert(hash, b"changed response bytes".to_vec());
        }
        let mut files = current(compiled);
        let result = Retention::default().preserve(&mut api, "paper", &remote, &mut files);
        assert!(
            if bad == "blob" {
                result.is_err()
            } else {
                matches!(result, Ok(false))
            },
            "{bad}"
        );
        assert_eq!(files, current(compiled));
        assert!(!api.reads.iter().any(|path| path.contains("/catalog/")));
    }
}

#[test]
fn current_pin_fast_path_and_saved_stage_keep_their_exact_bytes_without_catalog_reads() {
    let compiled = env!("MATHESIS_CATALOG_CONTROL_REVISION");
    let mut api = Catalog::default();
    let original = format!("\n{}", String::from_utf8(lock(compiled)).unwrap()).into_bytes();
    let remote = api.remote(original.clone());
    let mut files = current(compiled);
    assert!(Retention::default()
        .preserve(&mut api, "paper", &remote, &mut files)
        .unwrap());
    assert_eq!(files[LOCK], original);
    let saved = "a".repeat(40);
    let mut files = current(&saved);
    assert!(!Retention::default()
        .preserve(&mut api, "paper", &remote, &mut files)
        .unwrap());
    assert_eq!(files, current(&saved));
    assert!(!api.reads.iter().any(|path| path.contains("/catalog/")));
}

#[test]
fn one_apply_caches_actual_compiled_source_and_only_three_prior_revisions() {
    let compiled = env!("MATHESIS_CATALOG_CONTROL_REVISION");
    let mut api = Catalog::default();
    api.add(compiled, &sources());
    let mut retention = Retention::default();
    for value in ["a", "b", "c", "d", "d"] {
        let revision = value.repeat(40);
        if !api.commits.contains_key(&revision) {
            let mut source = sources();
            source.insert("snapshot.json".into(), value.as_bytes().to_vec());
            api.add(&revision, &source);
        }
        let remote = api.remote(lock(&revision));
        assert!(retention
            .preserve(&mut api, "paper", &remote, &mut current(compiled))
            .unwrap());
        assert!(retention.old.len() <= CACHE_OLD);
    }
    assert_eq!(
        api.reads
            .iter()
            .filter(|path| path.ends_with(&format!("/commits/{compiled}")))
            .count(),
        1
    );
    assert_eq!(
        api.reads
            .iter()
            .filter(|path| path.ends_with(&format!("/commits/{}", "d".repeat(40))))
            .count(),
        1
    );
}

#[test]
fn saved_collection_control_rebase_shares_retention_and_still_refuses_changed_science_or_code() {
    let compiled = env!("MATHESIS_CATALOG_CONTROL_REVISION");
    let first = "a".repeat(40);
    let second = "b".repeat(40);
    for bad in ["none", "science", "runtime"] {
        let mut api = Catalog::default();
        api.add(compiled, &sources());
        let mut previous_source = sources();
        previous_source.insert("works.json".into(), b"older generated catalog".to_vec());
        if bad == "runtime" {
            previous_source.insert("src/pages.rs".into(), b"another executable source".to_vec());
        }
        api.add(&second, &previous_source);
        let mut original = crate::collection::deployment_files();
        original.insert(LOCK.into(), lock(&first));
        original.insert(
            "manuscript/theorem.tex".into(),
            b"Immutable theorem and its proof.".to_vec(),
        );
        original.insert(
            crate::collection::MARKER.into(),
            crate::collection::ownership(&original, "paper", &json!(1)),
        );
        let original: crate::content::Tree = original
            .into_iter()
            .map(|(path, bytes)| (path, (bytes, "100644".into())))
            .collect();
        let mut published: BTreeMap<String, Vec<u8>> = original
            .iter()
            .map(|(path, (bytes, _))| (path.clone(), bytes.clone()))
            .collect();
        published.insert(LOCK.into(), lock(&second));
        if bad == "science" {
            published.insert(
                "manuscript/theorem.tex".into(),
                b"A changed mathematical assertion.".to_vec(),
            );
        }
        published.insert(
            crate::collection::MARKER.into(),
            crate::collection::ownership(&published, "paper", &json!(1)),
        );
        let mut remote = api.remote(published[LOCK].clone());
        for (path, bytes) in &published {
            let sha = blob_sha(bytes);
            api.blobs.insert(sha.clone(), bytes.clone());
            remote.entries.insert(
                path.clone(),
                json!({"path":path,"sha":sha,"type":"blob","mode":"100644"}),
            );
        }
        let result = crate::hosted::checked_control_rebase(
            &original,
            &remote,
            &json!({"repository":"mathesis-papers/paper","id":"paper","version":1}),
            &mut api,
            None,
        );
        assert_eq!(result.is_ok(), bad == "none", "{bad}: {result:?}");
        if bad == "none" {
            assert_eq!(
                result.unwrap(),
                [LOCK.into(), crate::collection::MARKER.into()]
                    .into_iter()
                    .collect()
            );
        }
    }
}

#[test]
#[ignore = "read-only live GitHub acceptance; requires the existing authenticated gh CLI"]
fn actual_historical_catalog_git_objects_retain_the_same_client_across_two_data_only_publications()
{
    struct ReadOnly {
        lock: Vec<u8>,
    }
    impl Api for ReadOnly {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            ensure(
                method == "GET" && body.is_none(),
                "historical acceptance is read-only",
            )?;
            ensure(
                path.starts_with("/repos/mathesis-papers/catalog/git/"),
                "historical acceptance reads catalog Git objects only",
            )?;
            Ok(Some(serde_json::from_str(&cmd(
                &["gh", "api", path],
                None,
            )?)?))
        }
        fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
            ensure(
                entry["sha"] == blob_sha(&self.lock),
                "historical paper lock differs",
            )?;
            Ok(self.lock.clone())
        }
    }
    let original = lock("61414ca5339ebed9203a6737ba6693d2e640368c");
    for compiled in [
        "b6a69eeee82b83e0703f1cbdc7ddc35c5cb1d097",
        "9c71eb8f78a92537ab1ac7f9a5cd6310fef2e65a",
    ] {
        let mut api = ReadOnly {
            lock: original.clone(),
        };
        let remote = State {
            branch: "main".into(),
            parent: "d".repeat(40),
            tree: "e".repeat(40),
            entries: BTreeMap::from([(
                LOCK.into(),
                json!({"type":"blob","mode":"100644","sha":blob_sha(&original)}),
            )]),
        };
        let mut files = current(compiled);
        assert!(Retention::default()
            .preserve_compiled(&mut api, "paper", &remote, &mut files, compiled)
            .unwrap());
        assert_eq!(files[LOCK], original);
    }
}
