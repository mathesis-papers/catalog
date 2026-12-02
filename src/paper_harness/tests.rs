use super::*;

pub(super) const WORK: &str = "new-paper";
pub(super) const REPO: &str = "10.5281-zenodo.123456-new-readable-paper";
pub(super) const REVISION: &str = "681b062bdb46f03dd3a5452142589cfd9464b2db";

pub(super) struct Fixture {
    _temp: tempfile::TempDir,
    stage: std::path::PathBuf,
    pub(super) root: std::path::PathBuf,
    plan: Value,
    original: BTreeMap<String, Vec<u8>>,
}
impl Fixture {
    pub(super) fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let stage = temp.path().join("stage");
        let root = stage.join("papers").join(REPO);
        let pdf = b"bounded synthetic PDF input; not a proof";
        let source = b"unmodified original manuscript source package";
        atomic(&root.join("paper.pdf"), pdf).unwrap();
        atomic(&root.join("source.archive"), source).unwrap();
        write(&root.join("paper.json"), &json!({"work":{"work":WORK,"repository_name":REPO,"current_version":1,"publication":"public","license":"CC-BY-4.0"},
            "files":{"pdf":{"path":"paper.pdf","sha256":sha(pdf)},"source":{"path":"source.archive","sha256":sha(source)}}})).unwrap();
        atomic(&root.join("README.md"), b"Original paper guide\n").unwrap();
        let original = files(&root, &[]).unwrap();
        atomic(
            &root.join(crate::collection::MARKER),
            &crate::collection::ownership(&original, WORK, &json!(1)),
        )
        .unwrap();
        let original = files(&root, &[]).unwrap();
        let plan = json!({"new_works":[WORK],"original_mapping":{},"mapping":{WORK:REPO},"config":{"mathesis_commit":REVISION}});
        Self {
            _temp: temp,
            stage,
            root,
            plan,
            original,
        }
    }
    pub(super) fn install(&self) -> Bootstrap {
        stage_new(&self.stage, &self.plan).unwrap();
        checked_new(&self.stage, &self.plan)
            .unwrap()
            .remove(WORK)
            .unwrap()
    }
}

struct ReadOnly {
    files: BTreeMap<String, Vec<u8>>,
    modes: BTreeMap<String, String>,
}
impl ReadOnly {
    fn state(&self) -> State {
        State {branch:"main".into(),parent:"a".repeat(40),tree:"b".repeat(40),entries:self.files.iter().map(|(path,bytes)|(path.clone(),json!({"path":path,"sha":blob_sha(bytes),"type":"blob","mode":self.modes.get(path).map(String::as_str).unwrap_or("100644")}))).collect()}
    }
}
impl Api for ReadOnly {
    fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
        panic!("bootstrap inspection cannot mutate a repository or invoke a provider")
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        let bytes = self.files.get(s(&entry["path"])).unwrap();
        assert_eq!(entry["sha"], blob_sha(bytes));
        Ok(bytes.clone())
    }
}

#[test]
fn original_and_transferred_template_names_share_only_the_existing_bootstrap_provenance() {
    let f = Fixture::new();
    let bootstrap = f.install();
    for (template, accepted) in [
        ("mathesis-papers/paper-template", true),
        ("the-omega-institute/mathesis-paper-template", true),
        ("the-omega-institute/mathesis-catalog", false),
        ("foreign/mathesis-paper-template", false),
    ] {
        let mut api = ReadOnly {
            files: BTreeMap::new(),
            modes: BTreeMap::new(),
        };
        let remote = api.state();
        let result = bootstrap.preserve_remote(
            &mut api,
            REPO,
            &remote,
            &json!({"template_repository":{"full_name":template}}),
            false,
        );
        if accepted {
            assert!(!result.unwrap(), "{template}");
        } else {
            assert!(result.is_err(), "{template}");
        }
        assert!(api.files.is_empty());
    }
}

#[test]
fn native_bootstrap_is_empty_pinned_and_preserves_every_original_paper_byte() {
    let f = Fixture::new();
    let bootstrap = f.install();
    for (path, bytes) in &f.original {
        assert_eq!(&fs::read(f.root.join(path)).unwrap(), bytes, "{path}");
    }
    let registry = read(&f.root.join("lean/targets.json")).unwrap();
    assert_eq!(registry["targets"], json!({}));
    assert_eq!(registry["primary"], Value::Null);
    assert_eq!(registry["auto_merge"], false);
    assert_eq!(registry["harness_revision"], REVISION);
    assert_eq!(registry["repository"], format!("{ORG}/{REPO}"));
    assert!(!f.root.join("lean/targets").exists());
    assert!(!f.root.join("lean/proofs").exists());
    let owned = read(&f.root.join(crate::collection::MARKER)).unwrap();
    for path in PATHS.into_iter().chain([MARKER]) {
        assert!(
            owned["sha256"].get(path).is_none(),
            "paper namespace is not a periodic collection output"
        );
    }
    let before = files(&f.root, &[]).unwrap();
    let seal = crate::publisher::seal_files(&f.stage).unwrap();
    for path in bootstrap.bundle.keys().map(String::as_str).chain([MARKER]) {
        assert!(seal.get(format!("papers/{REPO}/{path}")).is_some());
    }
    f.install();
    assert_eq!(
        files(&f.root, &[]).unwrap(),
        before,
        "same initial installation is idempotent"
    );
}

#[test]
fn collisions_scope_source_drift_and_rehashed_policy_tampering_fail_closed() {
    for case in [
        "new-scope",
        "source",
        "registry",
        "workflow",
        "environment",
        "symlink",
    ] {
        let mut f = Fixture::new();
        match case {
            "new-scope" => f.plan["original_mapping"][WORK] = json!(REPO),
            "source" => atomic(&f.root.join("source.archive"), b"other source").unwrap(),
            "registry" => write(
                &f.root.join("lean/targets.json"),
                &json!({"owner":"original"}),
            )
            .unwrap(),
            "workflow" => atomic(
                &f.root.join(".github/workflows/paper-proof.yml"),
                b"owned CI\n",
            )
            .unwrap(),
            "environment" => atomic(
                &f.root.join("lean/environment/lean-toolchain"),
                b"owned toolchain\n",
            )
            .unwrap(),
            "symlink" => {
                fs::create_dir_all(f.root.join("lean")).unwrap();
                std::os::unix::fs::symlink(f._temp.path(), f.root.join("lean/environment"))
                    .unwrap();
            }
            _ => unreachable!(),
        }
        let before = files(&f.root, &[]).ok();
        assert!(stage_new(&f.stage, &f.plan).is_err(), "{case}");
        assert_eq!(
            files(&f.root, &[]).ok(),
            before,
            "{case} is rejected before partial installation"
        );
    }
    let f = Fixture::new();
    f.install();
    let path = ".github/workflows/paper-proof.yml";
    atomic(&f.root.join(path), b"untrusted replacement policy\n").unwrap();
    let mut marker = read(&f.root.join(MARKER)).unwrap();
    marker["initial_files"][path]["sha256"] = json!(sha(b"untrusted replacement policy\n"));
    write(&f.root.join(MARKER), &marker).unwrap();
    assert!(
        checked_new(&f.stage, &f.plan).is_err(),
        "self-rehash cannot change the installed native template"
    );
}

#[test]
fn no_new_mapping_preserves_existing_target_and_proof_namespaces() {
    let mut f = Fixture::new();
    atomic(
        &f.root.join("lean/targets.json"),
        b"original owner registry",
    )
    .unwrap();
    atomic(
        &f.root.join("lean/proofs/existing/Solution.lean"),
        b"original author proof",
    )
    .unwrap();
    f.plan["new_works"] = json!([]);
    let before = files(&f.root, &[]).unwrap();
    stage_new(&f.stage, &f.plan).unwrap();
    assert!(checked_new(&f.stage, &f.plan).unwrap().is_empty());
    assert_eq!(files(&f.root, &[]).unwrap(), before);
}

#[test]
fn a_new_mapping_cannot_overwrite_an_existing_paper_or_unowned_harness() {
    let f = Fixture::new();
    let bootstrap = f.install();
    for case in ["paper", "book", "registry", "workflow", "orphan-proof"] {
        let files = match case {
            "paper" => BTreeMap::from([("paper.json".into(), b"existing paper".to_vec())]),
            "book" => BTreeMap::from([(".mathesis/book.json".into(), b"existing book".to_vec())]),
            "registry" => BTreeMap::from([(
                "lean/targets.json".into(),
                bootstrap.bundle["lean/targets.json"].clone(),
            )]),
            "workflow" => BTreeMap::from([(
                ".github/workflows/paper-proof.yml".into(),
                b"owner CI".to_vec(),
            )]),
            "orphan-proof" => BTreeMap::from([(
                "lean/proofs/owner/Solution.lean".into(),
                b"independent owner proof".to_vec(),
            )]),
            _ => unreachable!(),
        };
        let mut api = ReadOnly {
            files: files.clone(),
            modes: BTreeMap::new(),
        };
        let remote = api.state();
        assert!(
            bootstrap
                .preserve_remote(
                    &mut api,
                    REPO,
                    &remote,
                    &json!({"template_repository":{"full_name":format!("{ORG}/paper-template")}}),
                    false
                )
                .is_err(),
            "{case}"
        );
        assert_eq!(api.files, files);
    }
}

#[test]
fn lost_mapping_checkpoint_keeps_owner_targets_proofs_and_notes() {
    let f = Fixture::new();
    let bootstrap = f.install();
    let mut api = ReadOnly {
        files: files(&f.root, &[]).unwrap(),
        modes: BTreeMap::new(),
    };
    let mut registry: Value = serde_json::from_slice(&api.files["lean/targets.json"]).unwrap();
    registry["targets"]["owner-preparation"] = json!({"kind":"written-result","state":"preparing","source":{"revision":"a".repeat(40),"path":"source.txt","sha256":"b".repeat(64),"locator":"Owner's next source-bound preparation","authors":["Original author"],"prior_credit":"Original work retained by its author; this synthetic protocol case grants no credit."},"target_digest":"c".repeat(64),"reading":{"en":{"title":"Owner's candidate","statement":"A full source-bound candidate is being prepared.","value":"This is a preparation fixture without a ready contribution."},"zh":{"title":"作者正在准备的命题","statement":"这是等待来源审查的候选命题。","value":"测试保留原始准备记录，不授予贡献。"}}});
    api.files
        .insert("lean/targets.json".into(), packed(&registry));
    api.files.insert(
        "lean/proofs/existing/Solution.lean".into(),
        b"Original contribution source; not compiled in this fixture".to_vec(),
    );
    api.files
        .insert("lean/README.md".into(), b"Owner's useful notes".to_vec());
    let before = api.files.clone();
    let remote = api.state();
    assert!(bootstrap
        .preserve_remote(&mut api, REPO, &remote, &json!({}), false)
        .unwrap());
    let mut staged = files(&f.root, &[]).unwrap();
    bootstrap.omit_owned(&mut staged);
    for path in PATHS.into_iter().chain([MARKER]) {
        assert!(!staged.contains_key(path));
    }
    assert_eq!(
        api.files, before,
        "read-only retry preserves source, target, proof and owner notes"
    );
    api.files.insert(
        "lean/environment/lean-toolchain".into(),
        b"different profile".to_vec(),
    );
    let changed = api.state();
    assert!(bootstrap
        .preserve_remote(&mut api, REPO, &changed, &json!({}), false)
        .is_err());
}

#[test]
fn advanced_manuscript_or_sdk_pin_holds_the_original_initial_receipt() {
    let original = Fixture::new();
    original.install();
    let original_files = files(&original.root, &[]).unwrap();
    for case in ["version", "checker"] {
        let mut later = Fixture::new();
        if case == "version" {
            let path = later.root.join("paper.json");
            let mut paper = read(&path).unwrap();
            paper["work"]["current_version"] = json!(2);
            write(&path, &paper).unwrap();
        } else {
            later.plan["config"]["mathesis_commit"] =
                json!("d3492278e7e9d5aaf7df49c0dd8953dc833aae5e");
        }
        let bootstrap = later.install();
        let mut api = ReadOnly {
            files: original_files.clone(),
            modes: BTreeMap::new(),
        };
        let remote = api.state();
        assert!(
            bootstrap
                .preserve_remote(&mut api, REPO, &remote, &json!({}), false)
                .is_err(),
            "{case}"
        );
        assert_eq!(
            api.files, original_files,
            "{case} does not relabel or replace the first receipt"
        );
    }
}
