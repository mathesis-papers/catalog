use mathesis_catalog_control::{
    common::*,
    github::{Api, State},
    guidance,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, io::Read, path::Path};

struct Owned(BTreeMap<String, Vec<u8>>);
impl Api for Owned {
    fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
        panic!("no remote writes")
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        Ok(self.0[s(&entry["path"])].clone())
    }
}
fn fixture() -> Value {
    let mut bytes = vec![];
    flate2::read::GzDecoder::new(include_bytes!("fixtures/owned-guidance.json.gz").as_slice())
        .read_to_end(&mut bytes)
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
fn state(api: &Owned) -> State {
    State {
        branch: "main".into(),
        parent: "a".repeat(40),
        tree: String::new(),
        entries: api
            .0
            .iter()
            .map(|(n, b)| {
                (
                    n.clone(),
                    json!({"path":n,"sha":blob_sha(b),"type":"blob","mode":"100644"}),
                )
            })
            .collect(),
    }
}
fn projection(root: &Path, paper: &Value) {
    // These are exact reviewed producer bytes; scientific metadata is
    // intentionally newer/different to detect accidental root replacement.
    atomic(
        &root.join("README.md"),
        format!("# NEW SCIENTIFIC TITLE\n{}", guidance::SECTION).as_bytes(),
    )
    .unwrap();
    atomic(&root.join("CONTRIBUTING.md"), guidance::CONTRIBUTING).unwrap();
    write(&root.join("paper.json"), paper).unwrap();
    let hashes: Value = ["README.md", "CONTRIBUTING.md", "paper.json"]
        .iter()
        .map(|n| {
            (
                n.to_string(),
                json!(sha(&std::fs::read(root.join(n)).unwrap())),
            )
        })
        .collect();
    write(
        &root.join(".mathesis/generated.json"),
        &json!({"generated_paths":["README.md","CONTRIBUTING.md","paper.json"],"sha256":hashes}),
    )
    .unwrap();
}
#[test]
fn actual_owned_pilots_refresh_only_operational_guides_and_retry_without_adoption() {
    let f = fixture();
    for (_, row) in object(&f).unwrap() {
        let mut api = Owned(
            object(&row["files"])
                .unwrap()
                .iter()
                .map(|(n, b)| (n.clone(), unb64(s(b)).unwrap()))
                .collect(),
        );
        let original = api.0.clone();
        let mut paper: Value = serde_json::from_slice(&api.0["paper.json"]).unwrap();
        let repo = s(&paper["work"]["repository_name"]).to_owned();
        paper["work"]["current_version"] = json!(99);
        paper["work"]["title"] = json!("Do not copy newer metadata");
        let tmp = tempfile::tempdir().unwrap();
        projection(tmp.path(), &paper);
        let remote = state(&api);
        let updates = guidance::plan(&mut api, &repo, &remote, tmp.path()).unwrap();
        assert_eq!(
            updates.keys().map(String::as_str).collect::<Vec<_>>(),
            vec![".mathesis/generated.json", "CONTRIBUTING.md", "README.md"]
        );
        api.0.extend(updates);
        for (name, bytes) in &original {
            if !["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"]
                .contains(&name.as_str())
            {
                assert_eq!(&api.0[name], bytes, "{name}");
            }
        }
        let old = String::from_utf8(original["README.md"].clone()).unwrap();
        let next = String::from_utf8(api.0["README.md"].clone()).unwrap();
        assert_eq!(
            old.split("\n## Contributions\n").next().unwrap(),
            next.split("\n## Prove a result from this paper\n")
                .next()
                .unwrap()
        );
        if let Some((_, suffix)) = old.split_once(mathesis_catalog_control::collection::FRONT) {
            assert!(next.ends_with(suffix));
        }
        let next_state = state(&api);
        assert!(guidance::plan(&mut api, &repo, &next_state, tmp.path())
            .unwrap()
            .is_empty());
        for path in [
            "README.md",
            "CONTRIBUTING.md",
            "paper.json",
            "formalization/nodes.json",
        ] {
            let mut edited = Owned(original.clone());
            edited.0.get_mut(path).unwrap().insert(0, b'!');
            let remote = state(&edited);
            assert!(
                guidance::plan(&mut edited, &repo, &remote, tmp.path()).is_err(),
                "{path}"
            );
        }
        let mut unknown = Owned(original.clone());
        let mut marker: Value =
            serde_json::from_slice(&unknown.0[".mathesis/generated.json"]).unwrap();
        unknown
            .0
            .insert("CONTRIBUTING.md".into(), b"unknown owner policy".to_vec());
        marker["sha256"]["CONTRIBUTING.md"] = json!(sha(b"unknown owner policy"));
        unknown
            .0
            .insert(".mathesis/generated.json".into(), packed(&marker));
        let remote = state(&unknown);
        assert!(guidance::plan(&mut unknown, &repo, &remote, tmp.path()).is_err());
        atomic(&tmp.path().join("CONTRIBUTING.md"), b"different producer").unwrap();
        assert!(guidance::checked_projection(tmp.path()).is_err());
    }
}

#[test]
#[ignore = "requires clean owner checkouts named by MATHESIS_GUIDANCE_OWNERS"]
fn native_owner_entrypoint_plans_current_pilots_without_mutating_sources() {
    for root in std::env::var("MATHESIS_GUIDANCE_OWNERS")
        .unwrap()
        .split(':')
    {
        let tmp = tempfile::tempdir().unwrap();
        let output = tmp.path().join("patch");
        let status = cmd(
            &["git", "status", "--porcelain", "--untracked-files=all"],
            Some(Path::new(root)),
        )
        .unwrap();
        let run = std::process::Command::new(env!("CARGO_BIN_EXE_mathesis-catalog-control"))
            .args(["guidance", "plan", "--root", root, "--output"])
            .arg(&output)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        let report: Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(object(&report["changes"]).unwrap().len(), 3);
        assert_eq!(
            std::fs::read(output.join("files/CONTRIBUTING.md")).unwrap(),
            guidance::CONTRIBUTING
        );
        assert_eq!(
            cmd(
                &["git", "status", "--porcelain", "--untracked-files=all"],
                Some(Path::new(root))
            )
            .unwrap(),
            status
        );
    }
}
