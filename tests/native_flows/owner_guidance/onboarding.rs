use super::*;
use mathesis_catalog_control::paper_harness;

struct NewRepository {
    inner: HistoryGit,
    paper: String,
    created: bool,
    fail_mapping_once: bool,
    rules: Option<Value>,
    actions_policy: Option<Value>,
    actor_reads: usize,
    settings_posts: usize,
    intent_writes: usize,
    intent_head: Option<String>,
    actions_posts: usize,
}
impl Api for NewRepository {
    fn publisher_app_actor(&mut self) -> Result<u64> {
        self.actor_reads += 1;
        Ok(123)
    }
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
        if let Some(suffix) = path.strip_prefix(&format!("/repos/mathesis-papers/{}", self.paper)) {
            let response = match (method, suffix) {
                ("GET", "/actions/policies?has_parents=true&per_page=100&page=1") => Some(Some(
                    json!({"total_count":usize::from(self.actions_policy.is_some()),
                        "policies":self.actions_policy.iter().collect::<Vec<_>>()}),
                )),
                ("GET", "/actions/policies/11") => Some(self.actions_policy.clone()),
                ("POST", "/actions/policies") => {
                    assert!(
                        self.inner.git.files.contains_key(&format!(
                            "{}/.mathesis/paper-harness-actions-policy.json",
                            self.paper
                        )),
                        "event settings follow the durable paper-owned intent"
                    );
                    self.actions_posts += 1;
                    let mut policy = body.unwrap().clone();
                    assert_eq!(
                        policy["conditions"]["workflow_path"]["include"],
                        json!([
                            ".github/workflows/paper-proof.yml",
                            ".github/workflows/paper-publish.yml"
                        ])
                    );
                    assert_eq!(
                        policy["rules"][0]["parameters"]["allowed_events"],
                        json!([
                            "pull_request_target",
                            "push",
                            "workflow_dispatch",
                            "workflow_run"
                        ])
                    );
                    policy["id"] = json!(11);
                    policy["target"] = json!("actions");
                    policy["source_type"] = json!("Repository");
                    policy["source"] = json!(format!("mathesis-papers/{}", self.paper));
                    self.actions_policy = Some(policy.clone());
                    Some(Some(policy))
                }
                ("GET", "/branches/main/protection") => Some(None),
                ("GET", "/rulesets?includes_parents=true&per_page=100") => Some(Some(
                    self.rules
                        .clone()
                        .map(|rule| json!([rule]))
                        .unwrap_or(json!([])),
                )),
                ("GET", "/rulesets/7") => Some(self.rules.clone()),
                ("GET", "/branches/main") => Some(Some(json!({"protected":self.rules.is_some(),
                    "commit":{"sha":self.inner.git.head(&self.paper)}}))),
                ("GET", "/rules/branches/main") => Some(Some(
                    self.rules
                        .as_ref()
                        .map(|rule| rule["rules"].clone())
                        .unwrap_or(json!([])),
                )),
                ("POST", "/rulesets") => {
                    self.settings_posts += 1;
                    assert!(
                        self.intent_head.is_some(),
                        "settings follow the durable Git intent"
                    );
                    let mut rule = body.unwrap().clone();
                    rule["id"] = json!(7);
                    rule["source_type"] = json!("Repository");
                    self.rules = Some(rule.clone());
                    Some(Some(rule))
                }
                _ => None,
            };
            if let Some(response) = response {
                return Ok(response);
            }
        }
        self.inner.call(method, path, body, absent)
    }
    fn repo(&mut self, name: &str, absent: bool) -> Result<Option<Value>> {
        if name == self.paper && !self.created {
            return Ok(None);
        }
        let mut info = self.inner.repo(name, absent)?.unwrap();
        if name == self.paper {
            info["id"] = json!(4242);
            info["full_name"] = json!(format!("mathesis-papers/{}", self.paper));
            info["private"] = json!(false);
            info["archived"] = json!(false);
            info["template_repository"] =
                json!({"full_name":"the-omega-institute/mathesis-paper-template"});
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
        if name == self.paper && message.starts_with("Publish Mathesis paper") {
            assert!(
                self.rules.is_some(),
                "no manuscript publication before verified settings"
            );
            if let Some(head) = &self.intent_head {
                assert_eq!(
                    state.as_ref().unwrap().parent,
                    *head,
                    "publication uses the post-intent parent"
                );
            }
        }
        let receipt = self
            .inner
            .sync(name, files, managed, message, state, modes)?;
        if name == self.paper && message.starts_with("Record initial paper protection intent") {
            self.intent_writes += 1;
            self.intent_head = Some(s(&receipt["after"]).into());
        } else if name == self.paper {
            self.intent_head = Some(s(&receipt["after"]).into());
        }
        Ok(receipt)
    }
}

#[test]
fn actual_collection_manuscript_gets_native_harness_and_recovers_a_lost_final_mapping_checkpoint() {
    recover_lost_mapping(false);
}

#[test]
fn new_book_keeps_completed_protection_and_recovers_mapping_without_collection_ownership() {
    recover_lost_mapping(true);
}

fn recover_lost_mapping(book: bool) {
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
    if book {
        plan["collection_works"] = json!([]);
        plan["config"]["book_works"] = json!([work]);
        // A new-book skeleton has its own identity; the snapshot publisher
        // supplies its immutable editions without a periodic collection owner.
        std::fs::remove_file(root.join(collection::MARKER)).unwrap();
        std::fs::remove_dir_all(root.join("versions")).unwrap();
        write(
            &root.join(".mathesis/book.json"),
            &json!({"schema":"mathesis.book.v1","work":work,"version":version}),
        )
        .unwrap();
        let mut hashes = json!({});
        for name in ["README.md", "CONTRIBUTING.md", "paper.json"] {
            if name != "paper.json" {
                atomic(
                    &root.join(name),
                    &std::fs::read(projection.join(name)).unwrap(),
                )
                .unwrap();
            }
            hashes[name] = json!(sha(&std::fs::read(root.join(name)).unwrap()));
        }
        write(
            &root.join(".mathesis/generated.json"),
            &json!({
            "generated_paths":["README.md","CONTRIBUTING.md","paper.json"],"sha256":hashes}),
        )
        .unwrap();
    }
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
        rules: None,
        actions_policy: None,
        actor_reads: 0,
        settings_posts: 0,
        intent_writes: 0,
        intent_head: None,
        actions_posts: 0,
    };
    struct NoPublisherApp;
    impl Api for NoPublisherApp {
        fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
            panic!("App authentication must precede every remote repository operation");
        }
    }
    assert!(publisher::apply(
        &mut NoPublisherApp,
        &replay.source,
        &replay.stage,
        &mut json!({})
    )
    .is_err());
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
    assert_eq!(api.settings_posts, 1);
    assert_eq!(api.intent_writes, 1);
    assert_eq!(api.actions_posts, 1);
    assert_eq!(
        receipts["paper_actions_policies"][&replay.repo]["state"],
        "verified"
    );
    let protection_path = format!("{prefix}{}", paper_harness::PROTECTION_MARKER);
    let protection_intent = api.inner.git.files[&protection_path].clone();
    if !book {
        let collection_marker: Value = serde_json::from_slice(
            &api.inner.git.files[&format!("{prefix}{}", collection::MARKER)],
        )
        .unwrap();
        assert!(
            collection_marker["sha256"]
                .get(paper_harness::PROTECTION_MARKER)
                .is_none(),
            "single-use settings intent is paper-owned, never a recurring collection output"
        );
    } else {
        assert!(!api
            .inner
            .git
            .files
            .contains_key(&format!("{prefix}{}", collection::MARKER)));
    }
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
    if !book {
        let source_report = format!("{version_prefix}.mathesis/manuscript-members.json");
        assert!(frozen_edition.contains_key(&source_report));
        let report: Value = serde_json::from_slice(&frozen_edition[&source_report]).unwrap();
        assert_eq!(report["state"], "available");
        assert!(report["members"].as_object().is_some_and(|m| !m.is_empty()));
    }

    // Old installer output without a settings marker must still pass the
    // complete source/frozen-edition guard before any new intent/settings write.
    let original_files = api.inner.git.files.clone();
    for changed in [
        "paper.pdf",
        "source.archive",
        "paper.json",
        "versions/v2/paper.pdf",
    ] {
        api.inner.git.files = original_files.clone();
        api.inner.git.files.remove(&protection_path);
        api.rules = None;
        let changed_path = if changed == "versions/v2/paper.pdf" {
            format!(
                "{version_prefix}{}paper.pdf",
                if book { "publication/" } else { "" }
            )
        } else {
            format!("{prefix}{changed}")
        };
        let bytes = api.inner.git.files.get_mut(&changed_path).unwrap();
        if changed == "paper.json" {
            let mut metadata: Value = serde_json::from_slice(bytes).unwrap();
            metadata["work"]["title"] =
                json!("Changed owner title with unchanged source descriptors");
            metadata["work"]["authors"] = json!([{"name":"Changed author"}]);
            *bytes = packed(&metadata);
        } else {
            bytes.push(b' ');
        }
        let held = api.inner.git.files.clone();
        assert!(
            publisher::apply(&mut api, &replay.source, &replay.stage, &mut json!({})).is_err(),
            "{changed}"
        );
        assert_eq!(
            api.inner.git.files, held,
            "source rejection precedes Git mutation: {changed}"
        );
        assert_eq!(api.settings_posts, 1);
        assert_eq!(api.intent_writes, 1);
    }
    api.inner.git.files = original_files;
    let intent: Value = serde_json::from_slice(&protection_intent).unwrap();
    let mut rule = intent["ruleset"].clone();
    rule["id"] = json!(7);
    rule["source_type"] = json!("Repository");
    api.rules = Some(rule);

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
    let mut owner_registry: Value =
        serde_json::from_slice(&api.inner.git.files[&registry_path]).unwrap();
    owner_registry["targets"]["owner-preparation"] = json!({"kind":"written-result","state":"preparing",
        "source":{"revision":"a".repeat(40),"path":"source.txt","sha256":"b".repeat(64),"locator":"Owner's candidate", "authors":["Original author"],"prior_credit":"Original contribution; no credit is claimed by this preservation fixture."},
        "target_digest":"c".repeat(64),"reading":{"en":{"title":"Owner's candidate","statement":"A complete source-bound candidate is being prepared.","value":"Preserve preparation without admission."},"zh":{"title":"作者正在准备的命题","statement":"这是等待来源审查的候选命题。","value":"保留准备记录，不授予贡献。"}}});
    api.inner
        .git
        .files
        .insert(registry_path.clone(), packed(&owner_registry));
    publisher::apply(&mut api, &replay.source, &replay.stage, &mut json!({})).unwrap();
    for (path, bytes) in &owner_paths {
        assert_eq!(&api.inner.git.files[path], bytes, "{path}");
    }
    assert_eq!(api.inner.git.files[&registry_path], packed(&owner_registry));
    assert_eq!(api.inner.git.files[&protection_path], protection_intent);
    assert_eq!(
        api.actions_posts, 1,
        "event-policy creation is not replayed after a lost mapping checkpoint"
    );
    assert_eq!(
        api.settings_posts, 1,
        "completed settings remain read-only during mapping recovery"
    );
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
    let actor_reads = api.actor_reads;
    publisher::apply(&mut api, &replay.source, &replay.stage, &mut json!({})).unwrap();
    assert_eq!(
        api.actor_reads,
        actor_reads + 1,
        "mapped native repositories authenticate the App for a read-only event-policy observation"
    );
    assert_eq!(api.settings_posts, 1);
    assert_eq!(api.intent_writes, 1);
    assert_eq!(api.actions_posts, 1);
    assert_eq!(api.inner.git.files[&protection_path], protection_intent);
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

    // An intentional owner event restriction does not stop ordinary paper,
    // organization-site or catalog publication, and grants no readiness/credit.
    let original_policy = api.actions_policy.clone();
    api.actions_policy.as_mut().unwrap()["rules"][0]["parameters"]["allowed_events"] =
        json!(["push"]);
    let held_files = api.inner.git.files.clone();
    let mut receipts = json!({});
    publisher::apply(&mut api, &replay.source, &replay.stage, &mut receipts).unwrap();
    assert_eq!(
        receipts["paper_actions_policies"][&replay.repo]["state"],
        "owner_hold"
    );
    assert_eq!(
        receipts["paper_actions_policies"][&replay.repo]["proof_credit"],
        false
    );
    assert!(
        receipts["catalog"].is_object(),
        "cutover hold did not abort the remaining catalog publication"
    );
    assert_eq!(api.actions_posts, 1);
    assert_eq!(api.inner.git.files, held_files);
    api.actions_policy = original_policy;
}
