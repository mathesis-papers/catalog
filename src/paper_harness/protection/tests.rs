use super::*;
use crate::paper_harness::tests::{Fixture, REPO, REVISION};

#[derive(Default)]
struct Git {
    files: BTreeMap<String, Vec<u8>>,
    modes: BTreeMap<String, String>,
    sequence: u64,
    rules: Vec<Value>,
    classic: Option<Value>,
    effective: Option<Value>,
    branch: Option<Value>,
    intent_messages: Vec<String>,
    posts: usize,
    uncertain_intent: bool,
    uncertain_post: Option<bool>,
    advance_after_intent: bool,
    switch_after_intent: bool,
}
impl Git {
    fn head(&self) -> String {
        format!("{:040x}", self.sequence + 100)
    }
    fn current(&self) -> State {
        State {
            branch: if self.switch_after_intent && self.files.contains_key(MARKER) {
                "develop"
            } else {
                "main"
            }
            .into(),
            parent: self.head(),
            tree: "b".repeat(40),
            entries: self
                .files
                .iter()
                .map(|(path, bytes)| {
                    (
                        path.clone(),
                        json!({"path":path,"sha":blob_sha(bytes),"type":"blob",
                "mode":self.modes.get(path).map(String::as_str).unwrap_or("100644")}),
                    )
                })
                .collect(),
        }
    }
    fn protect(&mut self, bootstrap: &Bootstrap) -> Result<Protection> {
        let current = self.current();
        bootstrap.protect_remote(
            self,
            REPO,
            current,
            &json!({"default_branch":"main"}),
            123,
            true,
        )
    }
    fn install_rule(&mut self, payload: Value) {
        let mut rule = payload;
        rule["id"] = json!(7);
        rule["source_type"] = json!("Repository");
        self.rules.push(rule);
    }
}
impl Api for Git {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        _: bool,
    ) -> Result<Option<Value>> {
        let prefix = format!("/repos/{ORG}/{REPO}");
        match (method, path.strip_prefix(&prefix).unwrap()) {
            ("GET", "/branches/main/protection") => Ok(self.classic.clone()),
            ("GET", "/rulesets?includes_parents=true&per_page=100") => Ok(Some(json!(self.rules))),
            ("GET", "/rulesets/7") => Ok(self.rules.first().cloned()),
            ("GET", "/branches/main") => Ok(Some(self.branch.clone().unwrap_or_else(|| {
                json!({
                "protected":!self.rules.is_empty(),"commit":{"sha":self.head()}})
            }))),
            ("GET", "/rules/branches/main") => {
                Ok(Some(self.effective.clone().unwrap_or_else(|| {
                    self.rules
                        .first()
                        .map(|r| r["rules"].clone())
                        .unwrap_or(json!([]))
                })))
            }
            ("POST", "/rulesets") => {
                self.posts += 1;
                assert_eq!(body.unwrap(), &desired(123));
                let uncertain = self.uncertain_post.take();
                if uncertain != Some(false) {
                    self.install_rule(body.unwrap().clone());
                }
                if uncertain.is_some() {
                    return Err(Error::Uncertain("settings response lost".into()));
                }
                Ok(self.rules.first().cloned())
            }
            _ => panic!("unexpected protection operation: {method} {path}"),
        }
    }
    fn state(&mut self, _: &str) -> Result<State> {
        Ok(self.current())
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        let bytes = self.files.get(s(&entry["path"])).unwrap();
        ensure(entry["sha"] == blob_sha(bytes), "test blob fence")?;
        Ok(bytes.clone())
    }
    fn sync(
        &mut self,
        _: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        message: &str,
        state: Option<State>,
        modes: &BTreeMap<String, String>,
    ) -> Result<Value> {
        assert_eq!(state.unwrap().parent, self.head());
        assert_eq!(
            files.keys().map(String::as_str).collect::<Vec<_>>(),
            [MARKER]
        );
        assert!(managed(MARKER) && !managed("owner.txt") && modes.is_empty());
        self.intent_messages.push(message.into());
        let before = self.head();
        self.files.extend(files.clone());
        self.sequence += 1;
        let after = self.head();
        if self.advance_after_intent {
            self.files
                .insert("owner.txt".into(), b"Owner's intervening work".to_vec());
            self.sequence += 1;
        }
        if self.uncertain_intent {
            return Err(Error::Uncertain("intent response lost".into()));
        }
        Ok(json!({"before":before,"after":after,"changed_paths":1}))
    }
}

#[test]
fn interrupted_mapping_recovers_the_original_protection_across_a_harness_pin_change() {
    let fixture = Fixture::new();
    let original = fixture.install();
    let updated = Bootstrap::for_manuscript(
        original.record["manuscript"].clone(),
        &format!("{ORG}/{REPO}"),
        "dd1c1e3d893187a5e4cb5b5147f04ad4f5bf8cce",
    )
    .unwrap();
    assert_ne!(original.record, updated.record);

    let mut git = Git::default();
    let initial = git.protect(&original).unwrap();
    git.files.extend(files(&fixture.root, &[]).unwrap());
    git.files
        .insert("lean/README.md".into(), b"An owner update\n".to_vec());
    let baseline = git.files.clone();
    let recover = |git: &mut Git| {
        let remote = git.current();
        updated.protect_remote(
            git,
            REPO,
            remote,
            &json!({"default_branch":"main"}),
            123,
            false,
        )
    };

    let resumed = recover(&mut git).unwrap();
    assert!(resumed.preserve_harness);
    assert_eq!(resumed.intent, initial.intent);
    assert_eq!(git.files, baseline);
    assert_eq!(git.posts, 1);
    assert_eq!(git.intent_messages.len(), 1);

    let rules = std::mem::take(&mut git.rules);
    assert!(recover(&mut git).is_err());
    git.rules = rules;
    git.files.remove(MARKER);
    assert!(recover(&mut git).is_err());
    git.files = baseline.clone();

    let mut wrong_record = original.record.clone();
    wrong_record["manuscript"]["version"] = json!(2);
    git.files
        .insert(super::super::MARKER.into(), packed(&wrong_record));
    assert!(recover(&mut git).is_err());
    git.files = baseline;
    git.files.insert(
        ".github/workflows/paper-proof.yml".into(),
        b"Changed owner workflow\n".to_vec(),
    );
    assert!(recover(&mut git).is_err());
    assert_eq!(git.posts, 1);
    assert_eq!(git.intent_messages.len(), 1);
}

#[test]
fn single_use_rule_is_exact_and_capability_requires_real_protected_workflows() {
    let f = Fixture::new();
    let bootstrap = f.install();
    let registry = read(&f.root.join("lean/targets.json")).unwrap();
    // Exact published SDK templates at 681b062bdb46f03dd3a5452142589cfd9464b2db.
    // Keep the independent expected bytes available to the ordinary publisher,
    // which provides the pinned binary but no SDK source-checkout variable.
    let templates = BTreeMap::from([
        (
            "sdk/proof-harness/templates/paper/proof.yml",
            include_bytes!("../../../tests/fixtures/paper-workflows-681b062/proof.yml").as_slice(),
        ),
        (
            "sdk/proof-harness/templates/paper/publish.yml",
            include_bytes!("../../../tests/fixtures/paper-workflows-681b062/publish.yml")
                .as_slice(),
        ),
    ]);
    let policy = |protected, installed: &BTreeMap<String, Vec<u8>>| {
        crate::paper_targets::protected_preparation_policy_using(
            &format!("{ORG}/{REPO}"),
            &"a".repeat(40),
            &registry,
            &json!({"protected":protected}),
            &json!({"mathesis_repository":"the-omega-institute/mathesis"}),
            |checker| Ok(checker == REVISION),
            |repository, revision, path| {
                if repository == format!("{ORG}/{REPO}") {
                    return Ok(installed.get(path).cloned());
                }
                assert_eq!(repository, "the-omega-institute/mathesis");
                assert_eq!(revision, REVISION);
                Ok(templates.get(path).map(|bytes| bytes.to_vec()))
            },
        )
    };
    assert!(policy(false, &bootstrap.bundle).is_err());
    let mut api = Git::default();
    let result = api.protect(&bootstrap).unwrap();
    assert_eq!(result.remote.parent, api.head());
    assert_eq!(api.posts, 1);
    assert!(!result.preserve_harness);
    assert_eq!(
        api.rules[0]["rules"][0]["parameters"]["required_status_checks"],
        json!([{"context":NAME,"integration_id":15368}])
    );
    assert_eq!(
        api.rules[0]["bypass_actors"],
        json!([
        {"actor_id":123,"actor_type":"Integration","bypass_mode":"always"},
        {"actor_id":5,"actor_type":"RepositoryRole","bypass_mode":"always"}])
    );
    assert!(policy(true, &bootstrap.bundle).is_ok());
    for workflow in [
        ".github/workflows/paper-proof.yml",
        ".github/workflows/paper-publish.yml",
    ] {
        let mut changed = bootstrap.bundle.clone();
        changed
            .get_mut(workflow)
            .unwrap()
            .extend_from_slice(b"\n# unadmitted owner change\n");
        assert!(policy(true, &changed).is_err(), "each installed workflow must match its separately captured admitted template: {workflow}");
    }
    let intent = api.files[MARKER].clone();
    api.protect(&bootstrap).unwrap();
    assert_eq!(api.posts, 1);
    assert_eq!(api.intent_messages.len(), 1);
    assert_eq!(api.files[MARKER], intent);
    let mut other = Git::default();
    other.protect(&bootstrap).unwrap();
    assert_eq!(
        other.files[MARKER], intent,
        "request bytes have no transition entropy"
    );
    assert_ne!(
        other.intent_messages, api.intent_messages,
        "competing Git intents have sibling identities"
    );
}

#[test]
fn uncertain_intent_or_intervening_owner_commit_never_posts_settings() {
    let f = Fixture::new();
    let bootstrap = f.install();
    for racing in ["response", "commit", "default-branch"] {
        let mut api = Git {
            uncertain_intent: racing == "response",
            advance_after_intent: racing == "commit",
            switch_after_intent: racing == "default-branch",
            ..Git::default()
        };
        assert!(api.protect(&bootstrap).is_err());
        assert_eq!(api.posts, 0);
        assert_eq!(api.intent_messages.len(), 1);
        let original = api.files.clone();
        assert!(
            api.protect(&bootstrap).is_err(),
            "an intent without a rule cannot retry POST"
        );
        assert_eq!(api.files, original);
        assert_eq!(api.posts, 0);
        assert_eq!(api.intent_messages.len(), 1);
    }
}

#[test]
fn uncertain_post_only_recovers_an_existing_exact_rule_without_retry() {
    let f = Fixture::new();
    let bootstrap = f.install();
    for accepted in [true, false] {
        let mut api = Git {
            uncertain_post: Some(accepted),
            ..Git::default()
        };
        assert!(api.protect(&bootstrap).is_err());
        assert_eq!(api.posts, 1);
        let original = api.files.clone();
        assert_eq!(api.protect(&bootstrap).is_ok(), accepted);
        assert_eq!(api.posts, 1);
        assert_eq!(api.intent_messages.len(), 1);
        assert_eq!(api.files, original);
    }
}

#[test]
fn existing_custom_inherited_duplicate_or_malformed_policies_are_read_only_holds() {
    let f = Fixture::new();
    let bootstrap = f.install();
    for case in [
        "classic",
        "duplicate",
        "inherited",
        "name",
        "check",
        "integration",
        "bypass",
        "condition",
        "empty",
        "missing",
        "wrongtype",
        "parameters",
        "null-default",
    ] {
        let mut api = Git::default();
        api.install_rule(desired(123));
        match case {
            "classic" => api.classic = Some(json!({"enabled":true})),
            "duplicate" => api.rules.push(api.rules[0].clone()),
            "inherited" => api.rules[0]["source_type"] = json!("Organization"),
            "name" => api.rules[0]["name"] = json!("Owner's policy"),
            "check" => {
                api.rules[0]["rules"][0]["parameters"]["required_status_checks"][0]["context"] =
                    json!("Other")
            }
            "integration" => {
                api.rules[0]["rules"][0]["parameters"]["required_status_checks"][0]
                    ["integration_id"] = json!(999)
            }
            "bypass" => api.rules[0]["bypass_actors"][0]["actor_id"] = json!(999),
            "condition" => api.rules[0]["conditions"]["ref_name"]["include"] = json!(["~ALL"]),
            "empty" => api.rules[0]["rules"] = json!([]),
            "missing" => {
                api.rules[0].as_object_mut().unwrap().remove("rules");
            }
            "wrongtype" => api.rules[0]["rules"] = json!({"custom":true}),
            "parameters" => api.rules[0]["rules"][0]["parameters"] = Value::Null,
            "null-default" => {
                api.rules[0]["rules"][0]["parameters"]["do_not_enforce_on_create"] = Value::Null
            }
            _ => unreachable!(),
        }
        assert!(api.protect(&bootstrap).is_err(), "{case}");
        assert!(api.files.is_empty(), "{case}");
        assert_eq!(api.posts, 0, "{case}");
        assert!(api.intent_messages.is_empty(), "{case}");
    }
}

fn owner_candidate(api: &mut Git) {
    let mut registry: Value = serde_json::from_slice(&api.files["lean/targets.json"]).unwrap();
    registry["targets"]["owner-preparation"] = json!({"kind":"written-result","state":"preparing",
        "source":{"revision":"a".repeat(40),"path":"source.txt","sha256":"b".repeat(64),
            "locator":"Owner's source-bound preparation","authors":["Original author"],"prior_credit":"Original work retained by its author; no proof credit claimed."},
        "target_digest":"c".repeat(64),"reading":{"en":{"title":"Owner's candidate","statement":"A full source-bound candidate is being prepared.","value":"Preparation fixture; no ready contribution."},
            "zh":{"title":"作者正在准备的命题","statement":"这是等待来源审查的候选命题。","value":"保留原始准备，不授予贡献。"}}});
    api.files
        .insert("lean/targets.json".into(), packed(&registry));
    api.files.insert(
        "lean/proofs/owner/Solution.lean".into(),
        b"Owner's proof bytes".to_vec(),
    );
    api.files
        .insert("lean/README.md".into(), b"Owner's notes".to_vec());
}

#[test]
fn nonempty_targets_cannot_install_or_repair_but_completed_intent_allows_read_only_recovery() {
    let f = Fixture::new();
    let bootstrap = f.install();
    let mut api = Git {
        files: files(&f.root, &[]).unwrap(),
        ..Git::default()
    };
    let initial = api.files.clone();
    owner_candidate(&mut api);
    assert!(api.protect(&bootstrap).is_err());
    assert_eq!(api.posts, 0);
    assert!(api.intent_messages.is_empty());
    api.files = initial;
    assert!(api.protect(&bootstrap).unwrap().preserve_harness);
    owner_candidate(&mut api);
    let expected = api.files.clone();
    assert!(api.protect(&bootstrap).unwrap().preserve_harness);
    assert_eq!(api.files, expected);
    assert_eq!(api.posts, 1);
    api.rules.clear();
    assert!(api.protect(&bootstrap).is_err());
    assert_eq!(api.posts, 1);
    assert_eq!(api.files, expected);
}

#[test]
fn source_bytes_modes_and_default_branch_hold_before_intent_or_policy_mutation() {
    let f = Fixture::new();
    let bootstrap = f.install();
    for case in ["source", "pdf", "source-mode", "branch", "reference"] {
        let mut api = Git {
            files: files(&f.root, &[]).unwrap(),
            ..Git::default()
        };
        match case {
            "source" => {
                api.files
                    .insert("source.archive".into(), b"Changed source bytes".to_vec());
            }
            "pdf" => {
                api.files
                    .insert("paper.pdf".into(), b"Changed PDF bytes".to_vec());
            }
            "source-mode" => {
                api.modes.insert("source.archive".into(), "100755".into());
            }
            "reference" => {
                api.branch = Some(json!({"protected":false,"commit":{"sha":"f".repeat(40)}}))
            }
            _ => {}
        }
        let expected = api.files.clone();
        let remote = api.current();
        let info = json!({"default_branch":if case=="branch" {"develop"} else {"main"}});
        assert!(
            bootstrap
                .protect_remote(&mut api, REPO, remote, &info, 123, true)
                .is_err(),
            "{case}"
        );
        assert_eq!(api.posts, 0);
        assert!(api.intent_messages.is_empty());
        assert_eq!(api.files, expected);
    }
}

#[test]
fn effective_check_and_actual_protected_readback_are_required() {
    let f = Fixture::new();
    let bootstrap = f.install();
    for case in ["effective", "unprotected", "advanced"] {
        let mut api = Git::default();
        api.protect(&bootstrap).unwrap();
        match case {
            "effective" => api.effective = Some(json!([])),
            "unprotected" => {
                api.branch = Some(json!({"protected":false,"commit":{"sha":api.head()}}))
            }
            "advanced" => {
                api.branch = Some(json!({"protected":true,"commit":{"sha":"f".repeat(40)}}))
            }
            _ => unreachable!(),
        }
        assert!(api.protect(&bootstrap).is_err(), "{case}");
        assert_eq!(api.posts, 1);
        assert_eq!(api.intent_messages.len(), 1);
    }
}
