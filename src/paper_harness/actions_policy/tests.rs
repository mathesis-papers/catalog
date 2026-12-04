use super::*;
use crate::paper_harness::tests::{Fixture, REPO, REVISION, WORK};

struct Git {
    files: BTreeMap<String, Vec<u8>>,
    policies: Vec<Value>,
    rule: Value,
    info: Value,
    sequence: u64,
    writes: usize,
    posts: usize,
    uncertain_intent: bool,
    uncertain_post: Option<bool>,
    advance_after_intent: bool,
    altered_workflow: bool,
}

impl Git {
    fn new() -> (Fixture, Self) {
        let fixture = Fixture::new();
        let bootstrap = fixture.install();
        let mut files = files(&fixture.root, &[]).unwrap();
        let rule = json!({"name":"Mathesis paper proof","target":"branch","enforcement":"active",
            "bypass_actors":[{"actor_id":123,"actor_type":"Integration","bypass_mode":"always"},
                {"actor_id":5,"actor_type":"RepositoryRole","bypass_mode":"always"}],
            "conditions":{"ref_name":{"include":["~DEFAULT_BRANCH"],"exclude":[]}},
            "rules":[{"type":"required_status_checks","parameters":{
                "required_status_checks":[{"context":"Mathesis paper proof","integration_id":15368}],
                "strict_required_status_checks_policy":true,"do_not_enforce_on_create":false}}]});
        files.insert(
            super::super::PROTECTION_MARKER.into(),
            packed(&json!({
            "schema":"mathesis.paper-harness-protection.v1","state":"create_attempted",
            "repository":format!("{ORG}/{REPO}"),"branch":"main",
            "bootstrap_sha256":digest(&bootstrap.record),"app_actor":123,"ruleset":rule})),
        );
        (
            fixture,
            Self {
                files,
                policies: vec![],
                rule,
                info: json!({"id":4242,"full_name":format!("{ORG}/{REPO}"),
            "default_branch":"main","private":false,"archived":false}),
                sequence: 1,
                writes: 0,
                posts: 0,
                uncertain_intent: false,
                uncertain_post: None,
                advance_after_intent: false,
                altered_workflow: false,
            },
        )
    }
    fn head(&self) -> String {
        format!("{:040x}", self.sequence)
    }
    fn current(&self) -> State {
        State {
            branch: "main".into(),
            parent: self.head(),
            tree: "b".repeat(40),
            entries: self
                .files
                .iter()
                .map(|(path, bytes)| {
                    (
                        path.clone(),
                        json!({"path":path,"type":"blob","mode":"100644","sha":blob_sha(bytes)}),
                    )
                })
                .collect(),
        }
    }
    fn reconcile(&mut self) -> Result<Option<Value>> {
        let state = self.current();
        let info = self.info.clone();
        reconcile(self, REPO, &state, &info, WORK, REVISION)
    }
    fn policy(payload: Value, id: u64) -> Value {
        let mut payload = payload;
        payload["id"] = json!(id);
        payload["target"] = json!("actions");
        payload["source_type"] = json!("Repository");
        payload["source"] = json!(format!("{ORG}/{REPO}"));
        payload
    }
}

impl Api for Git {
    fn publisher_app_actor(&mut self) -> Result<u64> {
        Ok(123)
    }
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        _: bool,
    ) -> Result<Option<Value>> {
        let prefix = format!("/repos/{ORG}/{REPO}");
        let path = path.strip_prefix(&prefix).expect("fixed owned repository");
        match (method, path) {
            ("GET", "/branches/main/protection") => Ok(None),
            ("GET", "/rulesets?includes_parents=true&per_page=100") => Ok(Some(
                json!([{"id":7,"name":"Mathesis paper proof","source_type":"Repository"}]),
            )),
            ("GET", "/rulesets/7") => {
                let mut rule = self.rule.clone();
                rule["id"] = json!(7);
                Ok(Some(rule))
            }
            ("GET", "/branches/main") => {
                Ok(Some(json!({"protected":true,"commit":{"sha":self.head()}})))
            }
            ("GET", "/rules/branches/main") => Ok(Some(self.rule["rules"].clone())),
            ("POST", "/actions/policies") => {
                assert_eq!(body.unwrap(), &desired());
                self.posts += 1;
                let uncertain = self.uncertain_post.take();
                if uncertain != Some(false) {
                    self.policies.push(Self::policy(body.unwrap().clone(), 31));
                }
                if uncertain.is_some() {
                    return Err(Error::Uncertain("policy response lost".into()));
                }
                Ok(self.policies.last().cloned())
            }
            ("GET", path) if path.starts_with("/actions/policies?") => {
                let page = path
                    .rsplit("page=")
                    .next()
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                Ok(Some(
                    json!({"total_count":self.policies.len(),"policies":self.policies.iter().skip((page-1)*100).take(100).collect::<Vec<_>>()}),
                ))
            }
            ("GET", path) if path.starts_with("/actions/policies/") => {
                let id = path.rsplit('/').next().unwrap().parse::<u64>().unwrap();
                Ok(self.policies.iter().find(|row| row["id"] == id).cloned())
            }
            _ => panic!("unexpected policy call {method} {path}"),
        }
    }
    fn repo(&mut self, _: &str, _: bool) -> Result<Option<Value>> {
        Ok(Some(self.info.clone()))
    }
    fn state(&mut self, _: &str) -> Result<State> {
        Ok(self.current())
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        let bytes = &self.files[s(&entry["path"])];
        ensure(entry["sha"] == blob_sha(bytes), "fixture blob fence")?;
        Ok(bytes.clone())
    }
    fn sync(
        &mut self,
        _: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        message: &str,
        before: Option<State>,
        _: &BTreeMap<String, String>,
    ) -> Result<Value> {
        ensure(
            before.unwrap().parent == self.head(),
            "fixture CAS rejected",
        )?;
        assert_eq!(files.len(), 1);
        assert!(files.contains_key(MARKER));
        assert!(managed(MARKER));
        assert!(!managed("paper.json"));
        assert!(message.contains("Transition: "));
        self.files.extend(files.clone());
        self.sequence += 1;
        self.writes += 1;
        let after = self.head();
        if self.advance_after_intent {
            self.sequence += 1;
        }
        if self.altered_workflow {
            self.files
                .get_mut(WORKFLOWS[0])
                .unwrap()
                .extend_from_slice(b"\nowner change");
        }
        if self.uncertain_intent {
            return Err(Error::Uncertain("intent response lost".into()));
        }
        Ok(json!({"after":after}))
    }
}

#[test]
fn exact_native_pair_is_enabled_once_and_existing_mapped_bootstrap_retries_read_only() {
    let (_fixture, mut git) = Git::new();
    git.files.insert(
        "lean/proofs/retained/Solution.lean".into(),
        b"original proof bytes".to_vec(),
    );
    let before = git.files.clone();
    let result = git.reconcile().unwrap().unwrap();
    assert_eq!(result["state"], "verified");
    assert_eq!(result["policy_id"], 31);
    assert_eq!(result["proof_credit"], false);
    assert_eq!(
        result["policy"]["conditions"]["workflow_path"]["include"],
        json!(WORKFLOWS)
    );
    assert_eq!(git.posts, 1);
    assert_eq!(git.writes, 1);
    for (path, bytes) in before {
        assert_eq!(git.files[&path], bytes, "preserve {path}");
    }
    let completed = git.files.clone();
    assert_eq!(git.reconcile().unwrap().unwrap(), result);
    assert_eq!(git.files, completed);
    assert_eq!(git.posts, 1);
    assert_eq!(git.writes, 1);
}

#[test]
fn owner_equal_or_unrelated_policies_are_preserved_and_stricter_unknown_policies_hold() {
    for case in 0..11 {
        let (_fixture, mut git) = Git::new();
        let mut policy = Git::policy(desired(), 61);
        match case {
            0 => policy["name"] = json!("Owner-selected label"),
            1 => {
                policy["conditions"]["workflow_path"]["include"] =
                    json!([".github/workflows/other.yml"])
            }
            2 => policy["rules"][0]["parameters"]["allowed_events"] = json!(["push"]),
            3 => policy["conditions"]["workflow_path"]["include"] = json!(["~ALL"]),
            4 => policy["source_type"] = json!("Organization"),
            5 => policy["rules"]
                .as_array_mut()
                .unwrap()
                .push(json!({"type":"unknown_future_rule"})),
            6 => policy["conditions"] = json!({}),
            7 => policy["conditions"]["workflow_path"]["exclude"] = json!([WORKFLOWS[0]]),
            8 => policy["conditions"]["unknown_future_condition"] = json!({"include":["main"]}),
            9 => {
                policy["enforcement"] = json!("evaluate");
            }
            _ => {
                git.policies.push(policy.clone());
            }
        }
        git.policies.push(policy.clone());
        let files = git.files.clone();
        let result = git.reconcile();
        if case <= 1 {
            assert!(result.is_ok(), "case {case}");
            assert_eq!(git.policies[0], policy);
            if case == 0 {
                let fact = result.unwrap().unwrap();
                assert_eq!(fact["observation"], "provider_readback");
                assert_eq!(fact["policy"], policy);
                assert!(fact.get("app_actor").is_none());
                assert!(fact.get("created_by").is_none());
                assert!(!git.files.contains_key(MARKER));
            }
            assert_eq!(git.posts, usize::from(case == 1));
            assert_eq!(git.writes, usize::from(case == 1));
        } else {
            assert!(result.is_err(), "case {case}");
            assert_eq!(git.files, files);
            assert_eq!(git.policies[0], policy);
            assert_eq!(git.posts, 0);
            assert_eq!(git.writes, 0);
        }
    }
}

#[test]
fn lost_intent_or_policy_response_never_replays_the_settings_write() {
    for created in [None, Some(false), Some(true)] {
        let (_fixture, mut git) = Git::new();
        if created.is_none() {
            git.uncertain_intent = true;
        } else {
            git.uncertain_post = created;
        }
        assert!(git.reconcile().is_err());
        let posts = git.posts;
        let files = git.files.clone();
        if created == Some(true) {
            assert!(git.reconcile().is_ok());
        } else {
            assert!(git.reconcile().is_err());
        }
        assert_eq!(git.posts, posts);
        assert_eq!(git.files, files);
        assert_eq!(git.writes, 1);
    }
}

#[test]
fn altered_bootstrap_native_workflow_protection_or_identity_refuses_before_policy_write() {
    for case in 0..7 {
        let (_fixture, mut git) = Git::new();
        match case {
            0 => {
                git.files.remove(super::super::MARKER);
            }
            1 => {
                git.files
                    .get_mut(WORKFLOWS[0])
                    .unwrap()
                    .extend_from_slice(b"\nowner change");
            }
            2 => {
                git.files
                    .get_mut(super::super::PROTECTION_MARKER)
                    .unwrap()
                    .push(b' ');
            }
            3 => git.info["id"] = json!(0),
            4 => git.info["full_name"] = json!("other/copied-paper"),
            5 => git.advance_after_intent = true,
            _ => git.altered_workflow = true,
        }
        let before = git.files.clone();
        let result = git.reconcile();
        if case == 0 {
            assert!(result.unwrap().is_none());
        } else {
            assert!(result.is_err(), "case {case}");
        }
        assert_eq!(git.posts, 0, "case {case}");
        for (path, bytes) in before {
            if case == 6 && path == WORKFLOWS[0] {
                continue;
            }
            assert_eq!(git.files[&path], bytes, "case {case}: {path}");
        }
    }
}

#[test]
fn later_manuscript_edition_keeps_original_frozen_history_receipts_and_proofs() {
    let (_fixture, mut git) = Git::new();
    for path in ["paper.json", "source.archive", "paper.pdf"] {
        git.files
            .insert(format!("versions/1/{path}"), git.files[path].clone());
    }
    git.files.insert(
        "lean/proofs/retained/Solution.lean".into(),
        b"original author proof bytes".to_vec(),
    );
    git.files.insert(
        "lean/receipts/retained.json".into(),
        b"original independent receipt bytes".to_vec(),
    );
    let mut registry: Value = serde_json::from_slice(&git.files["lean/targets.json"]).unwrap();
    registry["targets"]["owner-preparation"] = json!({"kind":"written-result","state":"preparing",
        "source":{"revision":"a".repeat(40),"path":"source.txt","sha256":"b".repeat(64),
            "locator":"Owner's next source-bound preparation","authors":["Original author"],"prior_credit":"Original author's work"},
        "target_digest":"c".repeat(64),"reading":{"en":{"title":"Owner's candidate",
            "statement":"A full source-bound candidate is being prepared.","value":"A retained preparation fixture."},
            "zh":{"title":"作者正在准备的命题","statement":"这是等待来源审查的候选命题。","value":"保留原始准备记录。"}}});
    git.files
        .insert("lean/targets.json".into(), packed(&registry));
    let mut paper: Value = serde_json::from_slice(&git.files["paper.json"]).unwrap();
    paper["work"]["current_version"] = json!(2);
    git.files.insert(
        "source.archive".into(),
        b"later edition's original source package".to_vec(),
    );
    git.files
        .insert("paper.pdf".into(), b"later edition's PDF".to_vec());
    for (kind, path) in [("source", "source.archive"), ("pdf", "paper.pdf")] {
        paper["files"][kind]["sha256"] = json!(sha(&git.files[path]));
    }
    git.files.insert("paper.json".into(), packed(&paper));
    let before = git.files.clone();
    let fact = git.reconcile().unwrap().unwrap();
    assert_eq!(fact["state"], "verified");
    assert_eq!(fact["proof_credit"], false);
    assert_eq!(git.posts, 1);
    for (path, bytes) in before {
        assert_eq!(git.files[&path], bytes, "preserve {path}");
    }
}

#[test]
fn mapped_owner_hold_continues_other_papers_while_new_bootstrap_stays_gated() {
    for new_bootstrap in [false, true] {
        let (_fixture, mut git) = Git::new();
        let mut stricter = Git::policy(desired(), 61);
        stricter["rules"][0]["parameters"]["allowed_events"] = json!(["push"]);
        git.policies.push(stricter);
        let before = git.files.clone();
        let info = git.info.clone();
        let result = publication_receipt(&mut git, REPO, &info, WORK, REVISION, new_bootstrap);
        assert_eq!(git.files, before);
        assert_eq!(git.posts, 0);
        assert_eq!(git.writes, 0);
        if new_bootstrap {
            assert!(result.is_err());
        } else {
            let hold = result.unwrap().unwrap();
            assert_eq!(hold["state"], "owner_hold");
            assert_eq!(hold["proof_credit"], false);
            assert!(hold["reason"]
                .as_str()
                .unwrap()
                .contains("stricter or unknown"));
            assert!(hold.get("policy_id").is_none());
            git.policies.clear();
            let next = publication_receipt(&mut git, REPO, &info, WORK, REVISION, false)
                .unwrap()
                .unwrap();
            assert_eq!(next["state"], "verified");
            assert_eq!(git.posts, 1);
        }
    }
}

#[test]
fn complete_bounded_policy_pages_are_inspected_before_a_grant() {
    let (_fixture, mut git) = Git::new();
    for id in 1..=101 {
        let mut policy = Git::policy(desired(), id);
        policy["conditions"]["workflow_path"]["include"] =
            json!([format!(".github/workflows/other-{id}.yml")]);
        git.policies.push(policy);
    }
    assert_eq!(existing(&mut git, REPO).unwrap(), None);
    assert_eq!(git.posts, 0);
    assert_eq!(git.writes, 0);
    git.policies[100]["conditions"]["workflow_path"]["include"] = json!(["~ALL"]);
    assert!(existing(&mut git, REPO).is_err());
    assert_eq!(git.posts, 0);
}
