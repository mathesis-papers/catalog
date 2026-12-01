use super::*;
use mathesis_catalog_control::paper_harness;

struct NewRepository {
    inner: HistoryGit,
    paper: String,
    created: bool,
    fail_mapping_once: bool,
}
impl Api for NewRepository {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        absent: bool,
    ) -> Result<Option<Value>> {
        if method == "POST" && path == "/repos/mathesis-papers/paper-template/generate" {
            assert!(!self.created);
            assert_eq!(body.unwrap()["name"], self.paper);
            self.created = true;
            self.inner
                .git
                .calls
                .push((method.into(), path.into(), body.cloned()));
            return self.repo(&self.paper.clone(), false);
        }
        self.inner.call(method, path, body, absent)
    }
    fn repo(&mut self, name: &str, absent: bool) -> Result<Option<Value>> {
        if name == self.paper && !self.created {
            return Ok(None);
        }
        let mut info = self.inner.repo(name, absent)?.unwrap();
        if name == self.paper {
            info["template_repository"] = json!({"full_name":"mathesis-papers/paper-template"});
        }
        Ok(Some(info))
    }
    fn state(&mut self, name: &str) -> Result<State> {
        self.inner.state(name)
    }
    fn blob(&mut self, name: &str, entry: &Value) -> Result<Vec<u8>> {
        self.inner.blob(name, entry)
    }
    fn sync(
        &mut self,
        name: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        message: &str,
        state: Option<State>,
        modes: &BTreeMap<String, String>,
    ) -> Result<Value> {
        if name == "catalog" && self.fail_mapping_once {
            self.fail_mapping_once = false;
            return Err(Error::Uncertain(
                "captured final mapping checkpoint failure after paper ref publication".into(),
            ));
        }
        self.inner.sync(name, files, managed, message, state, modes)
    }
}

#[test]
fn actual_collection_manuscript_gets_native_harness_and_recovers_a_lost_final_mapping_checkpoint() {
    let mut replay = Replay::new(&capture()["mccormack"]);
    let projection = replay.projection();
    let paper = read(&projection.join("paper.json")).unwrap();
    let work = s(&paper["work"]["work"]).to_owned();
    let version = paper["work"]["current_version"].clone();
    let source_bytes = std::fs::read(projection.join("source.archive")).unwrap();
    let pdf_bytes = std::fs::read(projection.join("paper.pdf")).unwrap();
    let root = replay.stage.join("papers").join(&replay.repo);
    std::fs::remove_dir_all(&root).unwrap();
    collection::prepare_new(
        &projection,
        &json!({"id":work,"revision":version}),
        &root,
        mathesis_catalog_control::github::APP,
    )
    .unwrap();
    let mut plan = read(&replay.stage.join("plan.json")).unwrap();
    plan["original_mapping"] = json!({});
    plan["new_works"] = json!([work]);
    plan["config"]["mathesis_commit"] = json!("681b062bdb46f03dd3a5452142589cfd9464b2db");
    write(&replay.stage.join("plan.json"), &plan).unwrap();
    for (path, value) in [
        ("repositories.json", json!({})),
        ("publisher.json", plan["config"].clone()),
    ] {
        write(&replay.source.join(path), &value).unwrap();
        replay
            .api
            .git
            .files
            .insert(format!("catalog/{path}"), packed(&value));
    }
    paper_harness::stage_new(&replay.stage, &plan).unwrap();
    write(
        &replay.stage.join("seal.json"),
        &publisher::seal_files(&replay.stage).unwrap(),
    )
    .unwrap();
    let prefix = format!("{}/", replay.repo);
    replay
        .api
        .git
        .files
        .retain(|path, _| !path.starts_with(&prefix));
    replay
        .api
        .git
        .modes
        .retain(|path, _| !path.starts_with(&prefix));
    let mut api = NewRepository {
        inner: replay.api,
        paper: replay.repo.clone(),
        created: false,
        fail_mapping_once: true,
    };
    let mut receipts = json!({});
    assert!(matches!(
        publisher::apply(&mut api, &replay.source, &replay.stage, &mut receipts),
        Err(Error::Uncertain(_))
    ));
    assert!(api.created);
    assert!(
        receipts[&replay.repo].is_object(),
        "paper publication preceded final catalog checkpoint"
    );
    assert_eq!(
        api.inner.git.files[&format!("{prefix}source.archive")],
        source_bytes
    );
    assert_eq!(
        api.inner.git.files[&format!("{prefix}paper.pdf")],
        pdf_bytes
    );
    let registry_path = format!("{prefix}lean/targets.json");
    let registry: Value = serde_json::from_slice(&api.inner.git.files[&registry_path]).unwrap();
    assert_eq!(registry["targets"], json!({}));
    assert_eq!(registry["auto_merge"], false);
    assert!(api
        .inner
        .git
        .files
        .contains_key(&format!("{prefix}.github/workflows/paper-proof.yml")));
    assert!(api
        .inner
        .git
        .files
        .contains_key(&format!("{prefix}lean/environment/lake-manifest.json")));
    assert_eq!(
        serde_json::from_slice::<Value>(&api.inner.git.files["catalog/repositories.json"]).unwrap(),
        json!({})
    );
    let version_prefix = format!("{prefix}versions/v{version}/");
    let frozen_edition: BTreeMap<_, _> = api
        .inner
        .git
        .files
        .iter()
        .filter(|(path, _)| path.starts_with(&version_prefix))
        .map(|(path, bytes)| (path.clone(), bytes.clone()))
        .collect();
    // The complete readable manuscript and its one versioned extraction
    // receipt remain immutable after ownership passes to the paper repository.
    let source_report = format!("{version_prefix}.mathesis/manuscript-members.json");
    assert!(frozen_edition.contains_key(&source_report));
    let report: Value = serde_json::from_slice(&frozen_edition[&source_report]).unwrap();
    assert_eq!(report["state"], "available");
    assert!(report["members"].as_object().is_some_and(|m| !m.is_empty()));

    let owner_paths = BTreeMap::from([
        (
            format!("{prefix}lean/proofs/owner-attempt/Solution.lean"),
            b"owner proof attempt bytes preserved without a verification claim".to_vec(),
        ),
        (
            format!("{prefix}lean/targets/owner-preparation/Target.lean"),
            b"owner target preparation bytes preserved without admission".to_vec(),
        ),
        (
            format!("{prefix}lean/README.md"),
            b"Owner's notes for future contributors".to_vec(),
        ),
    ]);
    for (path, bytes) in &owner_paths {
        api.inner.git.files.insert(path.clone(), bytes.clone());
    }
    publisher::apply(&mut api, &replay.source, &replay.stage, &mut json!({})).unwrap();
    for (path, bytes) in &owner_paths {
        assert_eq!(&api.inner.git.files[path], bytes, "{path}");
    }
    assert_eq!(
        serde_json::from_slice::<Value>(&api.inner.git.files["catalog/repositories.json"]).unwrap(),
        plan["mapping"]
    );
    assert_eq!(
        api.inner
            .git
            .calls
            .iter()
            .filter(
                |(method, path, _)| method == "POST" && path.ends_with("/paper-template/generate")
            )
            .count(),
        1,
        "original repository creation is recovered instead of repeated"
    );

    // Once the mapping is committed, ordinary collection staging contains no
    // bootstrap overlay and must preserve the independently maintained Lean tree.
    let mut current = plan.clone();
    current["new_works"] = json!([]);
    current["original_mapping"] = current["mapping"].clone();
    write(
        &replay.source.join("repositories.json"),
        &current["mapping"],
    )
    .unwrap();
    write(&replay.stage.join("plan.json"), &current).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    collection::prepare(
        &projection,
        &json!({"id":work,"revision":version}),
        &root,
        mathesis_catalog_control::github::APP,
    )
    .unwrap();
    paper_harness::stage_new(&replay.stage, &current).unwrap();
    assert!(!root.join("lean/targets.json").exists());
    write(
        &replay.stage.join("seal.json"),
        &publisher::seal_files(&replay.stage).unwrap(),
    )
    .unwrap();
    let before = api.inner.git.files.clone();
    publisher::apply(&mut api, &replay.source, &replay.stage, &mut json!({})).unwrap();
    for (path, bytes) in before.iter().filter(|(path, _)| {
        path.starts_with(&format!("{prefix}lean/"))
            || path.ends_with("paper-proof.yml")
            || path.ends_with("paper-publish.yml")
            || path.ends_with(paper_harness::MARKER)
    }) {
        assert_eq!(
            &api.inner.git.files[path], bytes,
            "periodic refresh preserves {path}"
        );
    }
    for (path, bytes) in frozen_edition {
        assert_eq!(
            api.inner.git.files[&path], bytes,
            "versioned source/receipt survives periodic refresh: {path}"
        );
    }
}
