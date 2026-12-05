//! Controlled ordinary caller -> real production Ledger -> existing whole
//! stage/admission/provider interfaces. No remote or mathematical acceptance.
use super::*;
use crate::{github::State, whole_paper};

#[path = "cleanup_tests.rs"]
mod cleanup_tests;

#[derive(Default)]
struct Git {
    files: BTreeMap<String, Vec<u8>>,
    blobs: BTreeMap<String, Vec<u8>>,
    revision: usize,
    enumerations: usize,
}
impl Api for Git {
    fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
        panic!("caller must never write or query an external owner API in these fixtures")
    }
    fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
        assert_eq!(name, "production-state");
        Ok(Some(json!({"private":true})))
    }
    fn state(&mut self, name: &str) -> Result<State> {
        assert_eq!(name, "production-state");
        self.enumerations += 1;
        Ok(State {
            branch: "main".into(),
            parent: format!("{:040x}", self.revision),
            tree: "a".repeat(40),
            entries: self
                .files
                .iter()
                .map(|(p, b)| {
                    (
                        p.clone(),
                        json!({"sha":blob_sha(b),"mode":"100644","type":"blob"}),
                    )
                })
                .collect(),
        })
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        Ok(self.blobs[s(&entry["sha"])].clone())
    }
    fn sync(
        &mut self,
        _: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        _: &str,
        state: Option<State>,
        _: &BTreeMap<String, String>,
    ) -> Result<Value> {
        ensure(
            state.unwrap().parent == format!("{:040x}", self.revision),
            "fixture conditional Git conflict",
        )?;
        for (p, b) in files {
            assert!(managed(p));
            self.files.insert(p.clone(), b.clone());
            self.blobs.insert(blob_sha(b), b.clone());
        }
        self.revision += 1;
        Ok(json!({"fixture_only":true}))
    }
}

#[derive(Default)]
struct Pending {
    creates: usize,
    observes: usize,
    facts: usize,
}
impl Provider for Pending {
    fn facts(&mut self, _: &str, _: &str) -> Result<String> {
        self.facts += 1;
        Ok("fixture-sandbox".into())
    }
    fn call(
        &mut self,
        _: &str,
        method: &str,
        path: &str,
        _: Option<&[u8]>,
        _: Option<&str>,
        _: bool,
    ) -> Result<Option<Value>> {
        if method == "POST" {
            assert_eq!(path, "/api/v1/agents");
            self.creates += 1;
            Ok(Some(json!({"id":"original-handle"})))
        } else {
            assert_eq!(method, "GET");
            assert_eq!(path, "/api/v1/agent-lifecycle/original-handle");
            self.observes += 1;
            Ok(Some(json!({"status":"pending"})))
        }
    }
}
struct NoPublic;
impl Fetch for NoPublic {
    fn fetch(&self, _: &str, _: usize) -> Result<Vec<u8>> {
        panic!("no published child in this fixture")
    }
}

struct Facts {
    candidate: Value,
    plan: Value,
    plans: usize,
    candidates: usize,
    resumed: Vec<Value>,
    gap: bool,
}
impl Facts {
    fn new() -> Self {
        Self {
            candidate: json!({"work":"fixture-work","publication":"public","license":"CC-BY-4.0",
            "current_version":1,"source":{"sha256":"d".repeat(64)}}),
            plan: whole::start(whole_paper::tests::fixture()).unwrap(),
            plans: 0,
            candidates: 0,
            resumed: vec![],
            gap: false,
        }
    }
}
impl Sources for Facts {
    fn candidates(&mut self) -> Result<Vec<Value>> {
        self.candidates += 1;
        Ok(vec![self.candidate.clone()])
    }
    fn same_source(&mut self, candidate: &Value, original: &Value) -> Result<bool> {
        Ok(original["published_source"] == source_identity(candidate)?)
    }
    fn plan(&mut self, _: &Value) -> Result<Value> {
        self.plans += 1;
        ensure(
            !self.gap,
            "controlled missing owner-installed preparation capability",
        )?;
        Ok(self.plan.clone())
    }
    fn repository(&mut self, original: &Value) -> Result<PathBuf> {
        // Candidate selection has not run when original recovery happens.
        self.resumed.push(original.clone());
        Ok(PathBuf::from("unused-immutable-source-fixture"))
    }
}
fn config() -> Value {
    json!({"enabled":true,"whole_paper":{"enabled":true,"new_admissions":true,"backend":"cma"},
    "state_repository":"production-state","authoring_concurrency":1})
}
fn feed() -> Value {
    json!({"schema":"mathesis.paper-targets-index.v1","targets":[]})
}
fn invoke(
    git: &mut Git,
    provider: &mut Pending,
    facts: &mut Facts,
    config: &Value,
    apply: bool,
) -> Value {
    let temp = tempfile::tempdir().unwrap();
    let feed = feed();
    reconcile(
        git,
        Some(provider),
        facts,
        config,
        &Controls {
            apply,
            work: temp.path(),
            workspace: "collection",
            feed: &feed,
        },
        &NoPublic,
    )
    .unwrap()
}
fn records(git: &mut Git) -> Vec<Value> {
    Ledger::new(git, "production-state")
        .unwrap()
        .jobs()
        .unwrap()
}

#[test]
fn initial_source_repeats_and_changed_head_policy_resume_original_plan_request_and_handle() {
    let mut git = Git::default();
    let mut provider = Pending::default();
    let mut facts = Facts::new();
    let first = invoke(&mut git, &mut provider, &mut facts, &config(), true);
    assert_eq!(first["sources"][0]["status"], "selected_new_source");
    assert_eq!(provider.creates, 1);
    assert_eq!(facts.plans, 1);
    let original = records(&mut git)
        .into_iter()
        .find(|r| r["kind"] == whole::KIND)
        .unwrap();
    let operation = records(&mut git)
        .into_iter()
        .find(|r| r["kind"] == OPERATION)
        .unwrap();
    // A new deployment/HEAD would choose a different key if replanned. It is
    // deliberately never read: same immutable published source retains its key.
    facts.plan["plan"]["input"]["base_revision"] = json!("e".repeat(40));
    facts.plan["plan"]["resources"]["execution_policy"]["model"] = json!("unrelated-new-policy");
    let second = invoke(&mut git, &mut provider, &mut facts, &config(), true);
    assert_eq!(second["sources"][0]["status"], "retained_original");
    assert_eq!(facts.plans, 1);
    assert_eq!(provider.creates, 1);
    assert_eq!(facts.resumed[1]["plan"], original["plan"]);
    let restored = records(&mut git)
        .into_iter()
        .find(|r| r["kind"] == OPERATION)
        .unwrap();
    for field in [
        "key",
        "identity",
        "request_serialized",
        "cma_origin",
        "lifecycle_id",
        "execution_backend",
    ] {
        assert_eq!(restored[field], operation[field], "{field}");
    }
    assert!(provider.observes >= 2);
}

#[test]
fn dry_run_and_disabled_do_not_even_acquire_facts_credentials_or_ledger() {
    let mut git = Git::default();
    let mut provider = Pending::default();
    let mut facts = Facts::new();
    assert_eq!(
        invoke(&mut git, &mut provider, &mut facts, &config(), false)["status"],
        "skipped_dry_run"
    );
    let mut disabled = config();
    disabled["whole_paper"]["enabled"] = json!(false);
    assert_eq!(
        invoke(&mut git, &mut provider, &mut facts, &disabled, true)["status"],
        "skipped_disabled"
    );
    assert_eq!(
        (
            git.enumerations,
            provider.creates,
            provider.facts,
            facts.candidates,
            facts.plans
        ),
        (0, 0, 0, 0, 0)
    );
}

#[test]
fn missing_capability_and_unknown_intent_or_full_capacity_have_zero_provider_calls() {
    let mut facts = Facts::new();
    facts.gap = true;
    let mut git = Git::default();
    let mut provider = Pending::default();
    assert_eq!(
        invoke(&mut git, &mut provider, &mut facts, &config(), true)["sources"][0]["status"],
        "source_or_capability_gap"
    );
    assert!(git.files.is_empty());
    assert_eq!((provider.creates, provider.facts), (0, 0));
    for phase in ["authoring", "intent"] {
        let mut facts = Facts::new();
        let mut git = Git::default();
        let unknown = json!({"key":"unrelated-original","kind":"unknown-owner","phase":phase,"opaque":{"retain":true}});
        Ledger::new(&mut git, "production-state")
            .unwrap()
            .create(&unknown)
            .unwrap();
        let before = git.files["jobs/unrelated-original.json"].clone();
        invoke(&mut git, &mut provider, &mut facts, &config(), true);
        assert_eq!(provider.creates, 0);
        assert_eq!(provider.facts, 0);
        assert_eq!(git.files["jobs/unrelated-original.json"], before);
        assert!(!records(&mut git).iter().any(|r| r["kind"] == OPERATION));
    }
}

#[test]
fn missing_foreign_binary_and_partial_packages_never_reach_provider_admission() {
    struct Case(Facts, &'static str);
    impl Sources for Case {
        fn candidates(&mut self) -> Result<Vec<Value>> {
            self.0.candidates()
        }
        fn same_source(&mut self, c: &Value, r: &Value) -> Result<bool> {
            self.0.same_source(c, r)
        }
        fn repository(&mut self, r: &Value) -> Result<PathBuf> {
            self.0.repository(r)
        }
        fn plan(&mut self, _: &Value) -> Result<Value> {
            let mut plan = whole_paper::tests::fixture();
            let mut bytes: BTreeMap<String, Vec<u8>> = plan
                .sources
                .iter()
                .map(|s| (s.member.path.clone(), s.text.as_bytes().to_vec()))
                .collect();
            match self.1 {
                "missing" => {
                    bytes.clear();
                }
                "foreign" => {
                    plan.registry["repository"] = json!("foreign/copied-paper");
                }
                "binary" => {
                    let b = b"%PDF-binary manuscript".to_vec();
                    plan.input.members[0].sha256 = sha(&b);
                    bytes.insert(plan.input.members[0].path.clone(), b);
                }
                "partial-package" => {
                    let mut member = plan.input.members[0].clone();
                    member.path = "appendix.txt".into();
                    plan.input.members.push(member);
                }
                _ => panic!("unknown controlled source case"),
            }
            let targets = plan
                .existing_targets
                .iter()
                .map(|(id, s)| (id.clone(), s.as_bytes().to_vec()))
                .collect();
            // Original mechanical validator, without a lexical truth policy.
            let run = whole::start(whole_paper::plan_from_bytes(
                &plan.input,
                &bytes,
                &packed(&plan.registry),
                &targets,
                &super::super::resources(),
            )?)?;
            Ok(run)
        }
    }
    for case in ["missing", "foreign", "partial-package", "binary"] {
        let mut facts = Case(Facts::new(), case);
        let mut git = Git::default();
        let mut provider = Pending::default();
        let temp = tempfile::tempdir().unwrap();
        let feed = feed();
        let report = reconcile(
            &mut git,
            Some(&mut provider),
            &mut facts,
            &config(),
            &Controls {
                apply: true,
                work: temp.path(),
                workspace: "collection",
                feed: &feed,
            },
            &NoPublic,
        )
        .unwrap();
        assert_eq!(
            report["sources"][0]["status"], "source_or_capability_gap",
            "{case}"
        );
        assert_eq!((provider.creates, provider.facts), (0, 0), "{case}");
        assert!(git.files.is_empty(), "{case}");
    }
}

#[test]
fn disabling_new_admission_also_fences_delayed_stages_of_original_parents() {
    let mut git = Git::default();
    let mut provider = Pending::default();
    let mut facts = Facts::new();
    let mut run = facts.plan.clone();
    run["published_source"] = source_identity(&facts.candidate).unwrap();
    run["execution_backend"] = json!("cma");
    run["execution_workspace"] = json!("collection");
    Ledger::new(&mut git, "production-state")
        .unwrap()
        .create(&run)
        .unwrap();
    let mut config = config();
    config["whole_paper"]["new_admissions"] = json!(false);
    invoke(&mut git, &mut provider, &mut facts, &config, true);
    assert_eq!(facts.plans, 0);
    assert_eq!((provider.creates, provider.facts), (0, 0));
    assert!(!records(&mut git).iter().any(|r| r["kind"] == OPERATION));
}

#[test]
fn saved_local_backend_or_foreign_workspace_is_an_actionable_wait_not_cma_replacement() {
    for (backend, workspace) in [
        ("local-codex", "local"),
        ("cma", "original-other-workspace"),
    ] {
        let mut git = Git::default();
        let mut provider = Pending::default();
        let mut facts = Facts::new();
        let mut run = facts.plan.clone();
        run["published_source"] = source_identity(&facts.candidate).unwrap();
        run["execution_backend"] = json!(backend);
        run["execution_workspace"] = json!(workspace);
        Ledger::new(&mut git, "production-state")
            .unwrap()
            .create(&run)
            .unwrap();
        let report = invoke(&mut git, &mut provider, &mut facts, &config(), true);
        assert_eq!(report["originals"][0]["status"], "actionable_wait");
        assert_eq!(report["sources"][0]["status"], "retained_original");
        assert_eq!((provider.creates, provider.facts, facts.plans), (0, 0, 0));
        assert_eq!(records(&mut git)[0], run);
    }
}

#[test]
fn caller_consumes_only_exact_owner_admitted_elaborated_publication_and_actual_api_readback() {
    struct Public {
        row: Value,
        api_present: bool,
    }
    impl Fetch for Public {
        fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
            Ok(packed(&if url.ends_with(crate::paper_targets::FEED) {
                json!({"schema":"mathesis.paper-targets-index.v1","targets":[self.row]})
            } else {
                json!({"revision":1,"paper_targets":if self.api_present {vec![self.row.clone()]}else{vec![]}})
            }))
        }
    }
    let mut git = Git::default();
    let temp = tempfile::tempdir().unwrap();
    let mut child = json!({"key":"child","kind":KIND,"phase":"awaiting_elaboration",
        "identity":{"intake":{"repository":"fixture/paper","target_id":"exact","source":{"sha256":"a".repeat(64)}}},
        "registry":{"environment":{"fixture":true}},"proposal":{"target":{"target_digest":"b".repeat(64)}}});
    let mut public = Public {
        row: json!({"identity":"fixture/paper/exact","state":"ready",
        "source_blob_sha256":"a".repeat(64),"target_sha256":"b".repeat(64),"environment":{"fixture":true},
        "admission":{"owner_admission":{"fixture_only":true}}}),
        api_present: false,
    };
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    ledger.create(&child).unwrap();
    let owner = public.row["admission"]["owner_admission"].clone();
    public.row["admission"]["owner_admission"] = Value::Null;
    let missing_owner = json!({"schema":"mathesis.paper-targets-index.v1","targets":[public.row]});
    assert!(finish_child(
        &mut child,
        &mut ledger,
        &Controls {
            apply: true,
            work: temp.path(),
            workspace: "collection",
            feed: &missing_owner
        },
        &public
    )
    .is_err());
    assert_eq!(child["phase"], "awaiting_owner_admission");
    assert!(child["readback"].is_null());
    // No original audited packet exists in this fixture, so existing bundle
    // validation refuses a draft rather than manufacturing owner acceptance.
    public.row["admission"]["owner_admission"] = owner;
    let f = json!({"schema":"mathesis.paper-targets-index.v1","targets":[public.row]});
    finish_child(
        &mut child,
        &mut ledger,
        &Controls {
            apply: true,
            work: temp.path(),
            workspace: "collection",
            feed: &f,
        },
        &public,
    )
    .unwrap();
    assert_eq!(child["phase"], "awaiting_elaboration");
    assert!(child["readback"].is_null());
    public.row["elaboration"] = json!({"original_pinned_receipt":"fixture-only"});
    let f = json!({"schema":"mathesis.paper-targets-index.v1","targets":[public.row]});
    assert!(finish_child(
        &mut child,
        &mut ledger,
        &Controls {
            apply: true,
            work: temp.path(),
            workspace: "collection",
            feed: &f
        },
        &public
    )
    .is_err());
    assert_ne!(child["phase"], "published");
    public.api_present = true;
    finish_child(
        &mut child,
        &mut ledger,
        &Controls {
            apply: true,
            work: temp.path(),
            workspace: "collection",
            feed: &f,
        },
        &public,
    )
    .unwrap();
    assert_eq!(child["phase"], "published");
    assert!(child["proof_credit"].is_null());
}

#[test]
fn real_published_scoped_originals_wait_without_replanning_or_paid_replacement() {
    use crate::paper_targets::whole_source::published_tests::PublishedFixture;
    struct RealFacts<'a>(&'a PublishedFixture, usize);
    impl Sources for RealFacts<'_> {
        fn candidates(&mut self) -> Result<Vec<Value>> {
            Ok(vec![self.0.work.clone()])
        }
        fn same_source(&mut self, candidate: &Value, original: &Value) -> Result<bool> {
            self.0.same_source(candidate, original)
        }
        fn plan(&mut self, _: &Value) -> Result<Value> {
            self.1 += 1;
            panic!("an original scoped source cannot become a replacement full-package author")
        }
        fn repository(&mut self, _: &Value) -> Result<PathBuf> {
            Ok(self.0.repo.clone())
        }
    }
    let fixture = PublishedFixture::new();
    let input = fixture.scoped_input();
    let mut whole = fixture.run(&input);
    whole["phase"] = json!("candidate_intake_complete");
    whole["execution_backend"] = json!("cma");
    whole["execution_workspace"] = json!("collection");
    let mut op = whole_paper::operation(
        &serde_json::from_value(whole["plan"].clone()).unwrap(),
        whole_paper::Stage::Proposal,
        None,
        "cma",
        "collection",
        crate::provider::ORIGIN,
    )
    .unwrap();
    op["phase"] = json!("execution_uncertain");
    op["lifecycle_id"] = json!("original-uncertain-handle");
    op["local_receipt"] = json!({"original":"retained"});
    let child = json!({"kind":KIND,"key":"legacy-scoped-child",
        "phase":"requires_source_revision","identity":{"intake":{
        "repository":input.repository,"source":input.members[0]}},
        "execution_backend":"cma","execution_workspace":"collection"});
    let child_orphan = json!({"kind":OPERATION,"key":"legacy-scoped-orphan",
        "phase":"execution_uncertain","identity":{"run":"missing-original-parent","input":{
        "repository":input.repository,"source":input.members[0]}},
        "request_serialized":"original wire bytes","lifecycle_id":"original-child-handle"});
    for originals in [
        vec![whole, op.clone()],
        vec![op],
        vec![child],
        vec![child_orphan],
    ] {
        let mut git = Git::default();
        for original in &originals {
            Ledger::new(&mut git, "production-state")
                .unwrap()
                .create(original)
                .unwrap();
        }
        let before = git.files.clone();
        let mut facts = RealFacts(&fixture, 0);
        let mut provider = Pending::default();
        let temp = tempfile::tempdir().unwrap();
        let mut enabled = config();
        // Fresh admission is enabled ONLY in this controlled negative test: a
        // missed original would try to plan. Production flags are unchanged.
        enabled["authoring_concurrency"] = json!(1);
        let report = reconcile(
            &mut git,
            Some(&mut provider),
            &mut facts,
            &enabled,
            &Controls {
                apply: true,
                work: temp.path(),
                workspace: "collection",
                feed: &feed(),
            },
            &NoPublic,
        )
        .unwrap();
        assert_eq!(report["sources"][0]["status"], "source_or_capability_gap");
        assert!(s(&report["sources"][0]["gap"]).contains("covers 1 of 5"));
        assert_eq!(facts.1, 0);
        assert_eq!((provider.creates, provider.facts), (0, 0));
        assert_eq!(git.files, before);
    }
}

#[test]
fn source_slot_does_not_count_legacy_terminal_or_uncertain_jobs() {
    let run = |phase, source_first| {
        json!({"kind":whole::KIND,"phase":phase,
        "plan":{"source_preparation":if source_first {json!({})}else{Value::Null}}})
    };
    for phase in [
        "awaiting_preparation",
        "awaiting_audit",
        "awaiting_candidate_intake",
    ] {
        assert!(active_source(&run(phase, true)));
        assert!(!active_source(&run(phase, false)));
    }
    for phase in [
        "provider_uncertain",
        "needs_repair",
        "requires_source_revision",
        "prepared",
    ] {
        assert!(!active_source(&run(phase, true)));
    }
}

/// Source-first facts with several eligible published works, each planned
/// under its own whole-paper key.
struct Live;
impl Fetch for Live {
    fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
        let id = url
            .strip_prefix(&format!("{}/api/v1/collected-papers/", crate::github::APP))
            .expect("only the current collected edition is read");
        Ok(serde_json::to_vec(
            &json!({"id":id,"revision":"1","license":"CC-BY-4.0",
            "source":{"sha256":"f".repeat(64),"bytes":100},"authors":null,"title":null}),
        )?)
    }
}
struct Multi {
    works: Vec<Value>,
}
impl Multi {
    fn new(count: usize) -> Self {
        Self {
            works: (0..count)
                .map(|i| {
                    json!({"work":format!("fixture-work-{i}"),"publication":"public",
                    "license":"CC-BY-4.0","current_version":1,
                    "source":{"sha256":"f".repeat(64),"bytes":100}})
                })
                .collect(),
        }
    }
}
impl Sources for Multi {
    fn source_first(&self) -> bool {
        true
    }
    fn candidates(&mut self) -> Result<Vec<Value>> {
        Ok(self.works.clone())
    }
    fn same_source(&mut self, candidate: &Value, original: &Value) -> Result<bool> {
        Ok(original["published_source"] == source_identity(candidate)?)
    }
    fn plan(&mut self, candidate: &Value) -> Result<Value> {
        let repository = format!("fixture-owner/{}", s(&candidate["work"]));
        whole::start(whole_paper::tests::source_first_fixture_in(&repository))
    }
    fn repository(&mut self, _: &Value) -> Result<PathBuf> {
        Ok(PathBuf::from("unused-immutable-source-fixture"))
    }
}
fn multi_config(limit: Option<u64>) -> Value {
    let mut config = config();
    config["authoring_concurrency"] = json!(8);
    if let Some(limit) = limit {
        config["whole_paper"]["source_concurrency"] = json!(limit);
    }
    config
}
fn invoke_multi(git: &mut Git, provider: &mut Pending, facts: &mut Multi, config: &Value) -> Value {
    let temp = tempfile::tempdir().unwrap();
    let feed = feed();
    reconcile(
        git,
        Some(provider),
        facts,
        config,
        &Controls {
            apply: true,
            work: temp.path(),
            workspace: "collection",
            feed: &feed,
        },
        &Live,
    )
    .unwrap()
}
fn statuses(report: &Value) -> Vec<&str> {
    report["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| s(&r["status"]))
        .collect()
}

#[test]
fn source_concurrency_is_bounded_to_one_through_thirty_two_defaulting_to_one() {
    let with =
        |value: Value| source_concurrency(&json!({"whole_paper":{"source_concurrency":value}}));
    assert_eq!(source_concurrency(&json!({})), 1);
    assert_eq!(source_concurrency(&json!({"whole_paper":{}})), 1);
    assert_eq!(with(json!(0)), 1);
    assert_eq!(with(json!(1)), 1);
    assert_eq!(with(json!(2)), 2);
    assert_eq!(with(json!(32)), 32);
    assert_eq!(with(json!(33)), 1);
    assert_eq!(with(json!(-1)), 1);
    assert_eq!(with(json!("2")), 1);
    assert_eq!(with(json!(2.5)), 1);
}

#[test]
fn source_concurrency_two_admits_two_new_sources_in_one_run_and_default_admits_one() {
    let mut git = Git::default();
    let mut provider = Pending::default();
    let mut facts = Multi::new(3);
    let report = invoke_multi(&mut git, &mut provider, &mut facts, &multi_config(Some(2)));
    assert_eq!(report["status"], "reconciled");
    assert_eq!(
        statuses(&report),
        ["selected_new_source", "selected_new_source"]
    );
    let runs = records(&mut git)
        .into_iter()
        .filter(|r| r["kind"] == whole::KIND)
        .count();
    assert_eq!(runs, 2);
    assert_eq!(provider.creates, 2);
    // Both slots are now occupied; the third source waits.
    let again = invoke_multi(&mut git, &mut provider, &mut facts, &multi_config(Some(2)));
    assert_eq!(again["status"], "source_slot_occupied");
    assert_eq!(again["active_sources"], 2);
    assert_eq!(again["source_concurrency"], 2);
    assert_eq!(again["sources"], json!([]));
    assert_eq!(provider.creates, 2);

    let mut git = Git::default();
    let mut provider = Pending::default();
    let mut facts = Multi::new(3);
    let report = invoke_multi(&mut git, &mut provider, &mut facts, &multi_config(None));
    assert_eq!(statuses(&report), ["selected_new_source"]);
    assert_eq!(provider.creates, 1);
    let again = invoke_multi(&mut git, &mut provider, &mut facts, &multi_config(None));
    assert_eq!(again["status"], "source_slot_occupied");
    assert_eq!(again["active_sources"], 1);
}

#[test]
fn source_concurrency_fills_only_the_free_slots_of_partially_occupied_limit() {
    let mut git = Git::default();
    let mut provider = Pending::default();
    let mut facts = Multi::new(4);
    // One source in flight under the default limit.
    let first = invoke_multi(&mut git, &mut provider, &mut facts, &multi_config(None));
    assert_eq!(statuses(&first), ["selected_new_source"]);
    // Raising the limit to three admits exactly the two missing sources.
    let report = invoke_multi(&mut git, &mut provider, &mut facts, &multi_config(Some(3)));
    assert_eq!(report["status"], "reconciled");
    let new = statuses(&report)
        .into_iter()
        .filter(|status| *status == "selected_new_source")
        .count();
    assert_eq!(new, 2);
    let runs = records(&mut git)
        .into_iter()
        .filter(|r| r["kind"] == whole::KIND && active_source(r))
        .count();
    assert_eq!(runs, 3);
}

#[test]
fn preparation_lane_defaults_to_collection_and_accepts_only_known_lanes() {
    assert_eq!(super::preparation_lane(&json!({})).unwrap(), "collection");
    assert_eq!(
        super::preparation_lane(&json!({"whole_paper":{"lane":"external"}})).unwrap(),
        "external"
    );
    assert!(super::preparation_lane(&json!({"whole_paper":{"lane":"video"}})).is_err());
    assert!(super::preparation_lane(&json!({"whole_paper":{"lane":3}})).is_err());
}
