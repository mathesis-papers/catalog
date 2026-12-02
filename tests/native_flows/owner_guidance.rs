use super::*;
use mathesis_catalog_control::guidance;
use std::io::Read;

#[path = "owner_guidance/onboarding.rs"]
mod onboarding;

fn capture() -> Value {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(include_bytes!("../fixtures/owned-guidance.json.gz").as_slice())
        .read_to_end(&mut bytes)
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// Git's old blobs remain addressable after the owner commits a new guide.
/// Keep this property in the fake instead of returning current bytes by path.
struct HistoryGit {
    git: Git,
    originals: BTreeMap<String, Vec<u8>>,
}
impl Api for HistoryGit {
    fn call(&mut self, m: &str, p: &str, b: Option<&Value>, absent: bool) -> Result<Option<Value>> {
        self.git.call(m, p, b, absent)
    }
    fn repo(&mut self, n: &str, absent: bool) -> Result<Option<Value>> {
        self.git.repo(n, absent)
    }
    fn state(&mut self, n: &str) -> Result<State> {
        self.git.state(n)
    }
    fn blob(&mut self, repo: &str, entry: &Value) -> Result<Vec<u8>> {
        if let Some(data) = self.originals.get(s(&entry["sha"])) {
            return Ok(data.clone());
        }
        let data = self.git.blob(repo, entry)?;
        ensure(entry["sha"] == blob_sha(&data), "uncaptured Git blob")?;
        Ok(data)
    }
    fn sync(
        &mut self,
        n: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        msg: &str,
        state: Option<State>,
        modes: &BTreeMap<String, String>,
    ) -> Result<Value> {
        let remote = state.clone().unwrap_or(self.git.state(n)?);
        if files.iter().all(|(path, data)| {
            remote.entries.get(path).is_some_and(|e| {
                e["sha"] == blob_sha(data)
                    && e["mode"] == modes.get(path).map(String::as_str).unwrap_or("100644")
            })
        }) && remote
            .entries
            .keys()
            .all(|p| !managed(p) || files.contains_key(p))
        {
            struct NoWrites;
            impl Api for NoWrites {
                fn call(
                    &mut self,
                    _: &str,
                    _: &str,
                    _: Option<&Value>,
                    _: bool,
                ) -> Result<Option<Value>> {
                    panic!("repeat must not create Git objects or update refs")
                }
            }
            return NoWrites.sync(n, files, managed, msg, Some(remote), modes);
        }
        self.git.sync(n, files, managed, msg, state, modes)
    }
}

struct Replay {
    _temp: tempfile::TempDir,
    source: std::path::PathBuf,
    stage: std::path::PathBuf,
    repo: String,
    api: HistoryGit,
}

#[test]
fn pages_client_evidence_failure_precedes_paper_metadata_pages_and_ref_mutations() {
    struct UnavailableCatalog {
        inner: HistoryGit,
        attempted: bool,
        writes: usize,
    }
    impl Api for UnavailableCatalog {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            absent: bool,
        ) -> Result<Option<Value>> {
            if method != "GET" {
                self.writes += 1;
            }
            if path.starts_with("/repos/mathesis-papers/catalog/git/commits/") {
                self.attempted = true;
                return Err(Error::Retryable(
                    "captured immutable catalog read outage".into(),
                ));
            }
            self.inner.call(method, path, body, absent)
        }
        fn repo(&mut self, name: &str, absent: bool) -> Result<Option<Value>> {
            self.inner.repo(name, absent)
        }
        fn state(&mut self, name: &str) -> Result<State> {
            self.inner.state(name)
        }
        fn blob(&mut self, name: &str, entry: &Value) -> Result<Vec<u8>> {
            self.inner.blob(name, entry)
        }
    }
    let replay = Replay::new(&capture()["mccormack"]);
    let root = replay.stage.join("papers").join(&replay.repo);
    let lock = mathesis_catalog_control::control_pin::LOCK;
    atomic(&root.join(lock), &collection::deployment_files()[lock]).unwrap();
    write(
        &replay.stage.join("seal.json"),
        &publisher::seal_files(&replay.stage).unwrap(),
    )
    .unwrap();
    let before = replay.api.git.files.clone();
    let mut api = UnavailableCatalog {
        inner: replay.api,
        attempted: false,
        writes: 0,
    };
    let result = publisher::apply(&mut api, &replay.source, &replay.stage, &mut json!({}));
    assert!(
        matches!(result,Err(Error::Retryable(ref reason)) if reason=="captured immutable catalog read outage")
    );
    assert!(api.attempted);
    assert_eq!(
        api.writes, 0,
        "no repository metadata, Pages or Git mutation is attempted"
    );
    assert_eq!(api.inner.git.files, before);
}

impl Replay {
    fn new(row: &Value) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let stage = temp.path().join("stage");
        let output = stage.join("output");
        let files: BTreeMap<String, Vec<u8>> = object(&row["files"])
            .unwrap()
            .iter()
            .map(|(n, b)| (n.clone(), unb64(s(b)).unwrap()))
            .collect();
        let paper: Value = serde_json::from_slice(&files["paper.json"]).unwrap();
        let repo = s(&paper["work"]["repository_name"]).to_owned();
        let work = s(&paper["work"]["work"]);
        let projection = output.join("papers").join(&repo);
        let mut api = HistoryGit {
            git: Git::default(),
            originals: files.values().map(|b| (blob_sha(b), b.clone())).collect(),
        };
        for (n, b) in &files {
            // The existing real-updater suite covers layer migration. Retain
            // every other source/proof/environment/workflow byte in this replay.
            if !n.starts_with(".github/workflows/layer-mathesis-") {
                api.git.files.insert(format!("{repo}/{n}"), b.clone());
            }
        }
        for name in ["paper.json", "paper.pdf", "source.archive"] {
            let data = files
                .get(&format!("versions/v2/publication/{name}"))
                .or_else(|| files.get(name))
                .or_else(|| files.get(&format!("versions/v2/{name}")))
                .unwrap();
            atomic(&projection.join(name), data).unwrap();
        }
        assert_eq!(row["publisher"]["run_id"], 46575716586u64);
        assert_eq!(
            row["publisher"]["sealed_projection"]["paper.json"]["sha256"],
            sha(&std::fs::read(projection.join("paper.json")).unwrap()),
            "replay must use the incident's exact sealed manuscript metadata"
        );
        // The real admitted producer's operational bytes, with a deliberately
        // different title to prove maintenance does not replace source fronts.
        let readme = format!("# Current SDK projection\n{}", guidance::SECTION);
        atomic(&projection.join("README.md"), readme.as_bytes()).unwrap();
        atomic(&projection.join("CONTRIBUTING.md"), guidance::CONTRIBUTING).unwrap();
        write(&projection.join(".mathesis/generated.json"), &json!({"generated_paths":["README.md","CONTRIBUTING.md"],"sha256":{"README.md":sha(readme.as_bytes()),"CONTRIBUTING.md":sha(guidance::CONTRIBUTING)}})).unwrap();
        let base = api.state(&repo).unwrap();
        let updates = guidance::plan(&mut api, &repo, &base, &projection).unwrap();
        assert_eq!(updates.len(), 3);
        for (n, b) in &updates {
            assert_eq!(
                *b,
                unb64(s(&row["guidance_files"][n])).unwrap(),
                "native plan differs from actual merged owner update: {repo}/{n}"
            );
        }
        for (n, b) in updates {
            api.git.files.insert(format!("{repo}/{n}"), b);
        }
        api.git
            .heads
            .insert(repo.clone(), s(&row["guidance_commit"]).into());
        let collected = files.contains_key(collection::MARKER);
        if collected {
            let root = stage.join("papers").join(&repo);
            // Real collection staging starts with the immutable SDK manuscript
            // and includes its own version copies. The current guides are the
            // exact native projection for this original scientific front.
            let marker: Value = serde_json::from_slice(&files[collection::MARKER]).unwrap();
            for (name, bytes) in object(&row["guidance_files"]).unwrap() {
                let bytes = unb64(s(bytes)).unwrap();
                assert_ne!(
                    marker["git_blobs"][name],
                    blob_sha(&bytes),
                    "the original strict guard must reproduce the incident"
                );
                assert_eq!(
                    row["publisher"]["sealed_projection"][name]["sha256"],
                    sha(&bytes)
                );
            }
            for (n, b) in &files {
                if !marker["sha256"][n].is_null() {
                    atomic(&root.join(n), b).unwrap();
                }
            }
            for (n, b) in object(&row["guidance_files"]).unwrap() {
                atomic(&root.join(n), &unb64(s(b)).unwrap()).unwrap();
            }
        }
        let mapping = json!({work:repo});
        let config = json!({"book_works":if collected {json!([])} else {json!([work])},"repository_aliases":{}});
        for (n, value) in [
            ("publisher.json", config.clone()),
            ("repositories.json", mapping.clone()),
            ("publish.json", json!([])),
        ] {
            write(&source.join(n), &value).unwrap();
            api.git.files.insert(format!("catalog/{n}"), packed(&value));
        }
        write(&stage.join("plan.json"), &json!({"original_mapping":mapping,"mapping":mapping,"allow_list":[],"config":config,"new_works":[],"collection_works":if collected {json!([work])} else {json!([])}})).unwrap();
        write(&output.join("catalog/repositories.json"), &mapping).unwrap();
        atomic(&output.join("site/CNAME"), b"papers.trureturing.org\n").unwrap();
        atomic(&output.join("profile/README.md"), b"profile").unwrap();
        atomic(&stage.join("checklist.md"), b"checklist").unwrap();
        write(
            &output.join("formalization/snapshot.json"),
            &json!({"schema":"mathesis.formalization-repository.v1"}),
        )
        .unwrap();
        write(
            &output.join("formalization/.mathesis/generated.json"),
            &json!({}),
        )
        .unwrap();
        write(
            &stage.join("seal.json"),
            &publisher::seal_files(&stage).unwrap(),
        )
        .unwrap();
        Self {
            _temp: temp,
            source,
            stage,
            repo,
            api,
        }
    }
    fn apply(&mut self) -> Result<Value> {
        let mut receipts = json!({});
        publisher::apply(&mut self.api, &self.source, &self.stage, &mut receipts)?;
        Ok(receipts)
    }
    fn projection(&self) -> std::path::PathBuf {
        self.stage.join("output/papers").join(&self.repo)
    }
}

#[test]
fn merged_native_owner_guides_survive_ordinary_hanna_and_mccormack_publication() {
    for row in object(&capture()).unwrap().values() {
        let mut replay = Replay::new(row);
        let before = replay.api.git.files.clone();
        replay.apply().unwrap();
        for (path, bytes) in &before {
            if let Some(name) = path.strip_prefix(&format!("{}/", replay.repo)) {
                if ![collection::MARKER, ".mathesis/collection-history.json"].contains(&name) {
                    assert_eq!(&replay.api.git.files[path], bytes, "{path}");
                }
            }
        }
        if let Some(b) = before.get(&format!("{}/{}", replay.repo, collection::MARKER)) {
            let old: Value = serde_json::from_slice(b).unwrap();
            let new: Value = serde_json::from_slice(
                &replay.api.git.files[&format!("{}/{}", replay.repo, collection::MARKER)],
            )
            .unwrap();
            for key in ["schema", "work", "version"] {
                assert_eq!(new[key], old[key], "original collection association {key}");
            }
            for (name, hash) in object(&old["sha256"]).unwrap() {
                if !["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"]
                    .contains(&name.as_str())
                {
                    assert_eq!(new["sha256"][name], *hash, "{name}");
                    assert_eq!(new["git_blobs"][name], old["git_blobs"][name], "{name}");
                }
            }
        }
        let stable = replay.api.git.files.clone();
        let receipts = replay.apply().unwrap();
        assert_eq!(replay.api.git.files, stable, "repeat changed bytes");
        assert_eq!(receipts[&replay.repo]["changed_paths"], 0);
        assert_eq!(
            receipts[&replay.repo]["before"],
            receipts[&replay.repo]["after"]
        );
    }
}

#[test]
fn collection_reconciliation_rejects_unknown_partial_science_and_mode_changes_before_writes() {
    let fixture = capture();
    for path in [
        "README.md",
        "CONTRIBUTING.md",
        ".mathesis/generated.json",
        "paper.json",
        "manuscript/note.tex",
        "formalization/nodes.json",
        "versions/v2/README.md",
    ] {
        let mut replay = Replay::new(&fixture["mccormack"]);
        replay
            .api
            .git
            .files
            .get_mut(&format!("{}/{path}", replay.repo))
            .unwrap()
            .push(b' ');
        let before = replay.api.git.files.clone();
        assert!(replay.apply().is_err(), "{path}");
        assert_eq!(replay.api.git.files, before, "rejected input mutated files");
        assert!(replay.api.git.calls.iter().all(|(m, _, _)| m == "GET"));
    }
    for path in ["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"] {
        let mut replay = Replay::new(&fixture["mccormack"]);
        // A partial native plan, an executable guide, or a science edit with a
        // self-consistent rewritten generated manifest never grants admission.
        replay.api.git.files.insert(
            format!("{}/{path}", replay.repo),
            unb64(s(&fixture["mccormack"]["files"][path])).unwrap(),
        );
        assert!(replay.apply().is_err(), "partial {path}");
        let mut replay = Replay::new(&fixture["mccormack"]);
        replay
            .api
            .git
            .modes
            .insert(format!("{}/{path}", replay.repo), "100755".into());
        assert!(replay.apply().is_err(), "mode {path}");
    }
    let mut replay = Replay::new(&fixture["mccormack"]);
    let paper_path = format!("{}/paper.json", replay.repo);
    let mut paper: Value = serde_json::from_slice(&replay.api.git.files[&paper_path]).unwrap();
    paper["work"]["title"] = json!("stale or changed scientific source");
    let bytes = packed(&paper);
    replay.api.git.files.insert(paper_path, bytes.clone());
    let marker_path = format!("{}/.mathesis/generated.json", replay.repo);
    let mut marker: Value = serde_json::from_slice(&replay.api.git.files[&marker_path]).unwrap();
    marker["sha256"]["paper.json"] = json!(sha(&bytes));
    marker["snapshot_identity"] = json!(compact_digest(&marker["sha256"]));
    replay.api.git.files.insert(marker_path, packed(&marker));
    assert!(replay.apply().is_err());
    assert!(replay.api.git.calls.iter().all(|(m, _, _)| m == "GET"));

    let mut replay = Replay::new(&fixture["mccormack"]);
    let guide = b"Unknown owner policy with a self-consistent manifest\n";
    replay
        .api
        .git
        .files
        .insert(format!("{}/CONTRIBUTING.md", replay.repo), guide.to_vec());
    let marker_path = format!("{}/.mathesis/generated.json", replay.repo);
    let mut marker: Value = serde_json::from_slice(&replay.api.git.files[&marker_path]).unwrap();
    marker["sha256"]["CONTRIBUTING.md"] = json!(sha(guide));
    marker["snapshot_identity"] = json!(compact_digest(&marker["sha256"]));
    replay.api.git.files.insert(marker_path, packed(&marker));
    assert!(replay.apply().is_err(), "self-consistent unknown policy");
    assert!(replay.api.git.calls.iter().all(|(m, _, _)| m == "GET"));

    let mut replay = Replay::new(&fixture["mccormack"]);
    replay.apply().unwrap();
    replay
        .api
        .git
        .modes
        .insert(format!("{}/README.md", replay.repo), "120000".into());
    assert!(
        replay.apply().is_err(),
        "unchanged blob cannot authorize a symlink guide"
    );
}

#[test]
fn pending_collection_snapshot_records_reconciled_guidance_and_retains_original_history() {
    let mut replay = Replay::new(&capture()["mccormack"]);
    let before = replay.api.git.files.clone();
    let remote = replay.api.state(&replay.repo).unwrap();
    let projection = replay.projection();
    let updates =
        publisher::publication_snapshot(&mut replay.api, &replay.repo, &remote, &projection)
            .unwrap();
    let marker: Value = serde_json::from_slice(&updates[collection::MARKER]).unwrap();
    for name in ["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"] {
        let bytes = &before[&format!("{}/{name}", replay.repo)];
        assert_eq!(marker["sha256"][name], sha(bytes));
        assert_eq!(marker["git_blobs"][name], blob_sha(bytes));
    }
    replay
        .api
        .sync(
            &replay.repo,
            &updates,
            &|n| updates.contains_key(n),
            "replay",
            Some(remote),
            &BTreeMap::new(),
        )
        .unwrap();
    let remote = replay.api.state(&replay.repo).unwrap();
    assert_eq!(
        publisher::publication_snapshot(&mut replay.api, &replay.repo, &remote, &projection)
            .unwrap(),
        updates
    );
    for (name, bytes) in before {
        if name.starts_with(&format!("{}/versions/", replay.repo)) {
            assert_eq!(replay.api.git.files[&name], bytes);
        }
    }
}
