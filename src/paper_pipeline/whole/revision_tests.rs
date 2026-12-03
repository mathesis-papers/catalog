//! Transport and recovery evidence only; no mathematical admission or credit.
use super::*;
use crate::github::ledger_tests::Git;

fn rejected(root: &Path) -> (Plan, Value, Rehearsal, Replay) {
    let plan = fixture();
    let (proposal, _) = packets(&plan);
    let mut audit = source::tests::audit(&plan, &proposal);
    audit.entries[2].verdict = source::Verdict::Gap;
    audit.disposition = AuditDisposition::Revise;
    let mut provider = Replay::new(
        &plan,
        proposal,
        packed(&serde_json::to_value(audit).unwrap()),
    );
    let mut store = Rehearsal::open(root).unwrap();
    let mut run = start(plan.clone()).unwrap();
    assert_eq!(
        advance_with_planner(
            &mut run,
            &mut store,
            Some(&mut provider),
            &execution(root),
            |_| { panic!("a rejected preparation must never admit a target") }
        )
        .unwrap()
        .state,
        Phase::RequiresSourceRevision
    );
    (plan, run, store, provider)
}

fn original_files(plan: &Plan, store: &mut Rehearsal) -> BTreeMap<String, Vec<u8>> {
    let mut files: BTreeMap<_, _> = store
        .jobs()
        .unwrap()
        .into_iter()
        .map(|row| (format!("jobs/{}.json", s(&row["key"])), packed(&row)))
        .collect();
    for (stage, name) in [
        (Stage::Proposal, "whole-paper-proposal"),
        (Stage::Audit, "whole-paper-audit"),
    ] {
        let op = store
            .get(&source::operation_key(plan, stage))
            .unwrap()
            .unwrap();
        let path = output_path(&op, name);
        files.insert(path.clone(), store.bytes(&path).unwrap().unwrap());
    }
    for name in ["plan", "handoff"] {
        let path = evidence_path(&plan.key, name);
        files.insert(path.clone(), store.bytes(&path).unwrap().unwrap());
    }
    files.insert(
        "original/receipt.json".into(),
        b"\n{\"retain\":\"original credit and receipt\"}\n".to_vec(),
    );
    files
}

#[test]
fn explicit_revision_preserves_originals_and_requires_a_separate_activation() {
    let temp = tempfile::tempdir().unwrap();
    let (plan, parent, mut store, mut provider) = rejected(temp.path());
    let originals = original_files(&plan, &mut store);
    assert!(serde_json::to_value(&plan)
        .unwrap()
        .get("revision")
        .is_none());
    let mut child = revise(&parent, &mut store).unwrap();
    assert_ne!(child["key"], parent["key"]);
    assert_eq!(provider.creates.len(), 2);
    assert!(child["revision_activated"].is_null());
    let saved_parent = store.get(&plan.key).unwrap().unwrap();
    let mut unchanged = saved_parent.clone();
    unchanged
        .as_object_mut()
        .unwrap()
        .remove("preparation_revision");
    assert_eq!(unchanged, parent);
    assert_eq!(revise(&saved_parent, &mut store).unwrap(), child);
    assert!(advance_with_planner(
        &mut child,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!()
    )
    .is_err());
    assert_eq!(
        provider.creates.len(),
        2,
        "inactive revision cannot spend another call"
    );
    let mut original_resume = saved_parent.clone();
    assert_eq!(
        advance_with_planner(
            &mut original_resume,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!()
        )
        .unwrap()
        .state,
        Phase::RequiresSourceRevision
    );
    assert_eq!(
        provider.creates.len(),
        2,
        "original resume never follows the revision"
    );
    activate_revision(&mut child, &mut store).unwrap();
    let revised_plan = saved_plan(&child).unwrap();
    let revision = revised_plan.revision.as_ref().unwrap();
    assert_eq!(revision.parent.as_ref(), &plan);
    assert_eq!(revised_plan.input, plan.input);
    assert_eq!(revised_plan.sources, plan.sources);
    assert_eq!(
        revised_plan.resources["execution_policy"],
        plan.resources["execution_policy"]
    );
    let (proposal, _) = packets(&revised_plan);
    let mut audit = source::tests::audit(&revised_plan, &proposal);
    audit.entries[2].verdict = source::Verdict::Gap;
    audit.disposition = AuditDisposition::Revise;
    provider.outputs.insert(
        source::operation_key(&revised_plan, Stage::Proposal),
        proposal,
    );
    provider.outputs.insert(
        source::operation_key(&revised_plan, Stage::Audit),
        packed(&serde_json::to_value(audit).unwrap()),
    );
    assert_eq!(
        advance_with_planner(
            &mut child,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!()
        )
        .unwrap()
        .state,
        Phase::RequiresSourceRevision
    );
    assert_eq!(
        provider.creates.len(),
        4,
        "new author and separate auditor use distinct operations"
    );
    assert!(revise(&child, &mut store).is_err(), "one revision only");
    for (_, _, request) in &provider.creates[2..] {
        let request: Value = serde_json::from_slice(request).unwrap();
        let prompt = s(&request["initial_message"]);
        assert!(prompt.contains(&revision.proposal_sha256));
        assert!(prompt.contains(&revision.audit_sha256));
        assert!(prompt.contains("single explicitly requested preparation revision"));
    }
    for (path, bytes) in originals {
        if path.starts_with("jobs/") && path != format!("jobs/{}.json", plan.key) {
            assert_eq!(store.bytes(&path).unwrap().unwrap(), bytes);
        } else if path.starts_with("paper-sources/") || path.starts_with("whole-paper/") {
            assert_eq!(store.bytes(&path).unwrap().unwrap(), bytes);
        }
    }
}

#[test]
fn incomplete_unknown_or_advanced_parent_cannot_be_revised() {
    let temp = tempfile::tempdir().unwrap();
    let (plan, parent, mut store, provider) = rejected(temp.path());
    for field in ["phase", "children", "handoff_sha256", "execution_backend"] {
        let mut bad = parent.clone();
        bad[field] = match field {
            "children" => json!([{"key":"already advancing"}]),
            "phase" => json!("provider_uncertain"),
            _ => json!("changed original"),
        };
        store.save(&bad).unwrap();
        assert!(revise(&bad, &mut store).is_err(), "{field}");
        store.save(&parent).unwrap();
    }
    let key = source::operation_key(&plan, Stage::Audit);
    let op = store.get(&key).unwrap().unwrap();
    for (field, value) in [
        ("phase", json!("authoring")),
        ("cleanup_complete", json!(false)),
        ("output_saved", json!(false)),
        ("output_sha256", json!("0".repeat(64))),
    ] {
        let mut bad = op.clone();
        bad[field] = value;
        store.save(&bad).unwrap();
        assert!(revise(&parent, &mut store).is_err(), "{field}");
        store.save(&op).unwrap();
    }
    assert_eq!(store.jobs().unwrap().len(), 3);
    assert_eq!(provider.creates.len(), 2);
    assert!(
        source::revise_plan(&source::tests::fixture(), b"{}", b"{}").is_err(),
        "V1 is not silently upgraded"
    );
    let handoff = &parent["handoff"];
    let proposed = source::revise_plan(
        &plan,
        &store
            .bytes(&output_path(
                &json!({"key":source::operation_key(&plan,Stage::Proposal)}),
                "whole-paper-proposal",
            ))
            .unwrap()
            .unwrap(),
        &store
            .bytes(&output_path(&json!({"key":key}), "whole-paper-audit"))
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let mut changed = proposed.clone();
    changed
        .revision
        .as_mut()
        .unwrap()
        .audit_original_utf8
        .push(' ');
    assert!(source::validate_plan(&changed).is_err());
    changed = proposed;
    changed.input.prior_credit.push_str(" invented credit");
    assert!(source::validate_plan(&changed).is_err());
    assert_eq!(parent["handoff"], *handoff);
}

#[test]
fn local_revision_requires_original_completed_events_and_cli_selection_is_model_free() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("checkpoints");
    let (plan, mut parent, mut store, provider) = rejected(&root);
    parent["execution_backend"] = json!("local-codex");
    parent["execution_workspace"] = json!("local");
    let proposal = store
        .bytes(&output_path(
            &json!({"key":source::operation_key(&plan,Stage::Proposal)}),
            "whole-paper-proposal",
        ))
        .unwrap()
        .unwrap();
    for stage in [Stage::Proposal, Stage::Audit] {
        let key = source::operation_key(&plan, stage);
        let original = store.get(&key).unwrap().unwrap();
        let mut local = source::operation(
            &plan,
            stage,
            (stage == Stage::Audit).then_some(proposal.as_slice()),
            "local-codex",
            "local",
            provider::ORIGIN,
        )
        .unwrap();
        for field in [
            "phase",
            "output_saved",
            "output_sha256",
            "output_digest",
            "cleanup_complete",
        ] {
            local[field] = original[field].clone();
        }
        let events = b"{\"type\":\"thread.started\",\"thread_id\":\"fixture-completed\"}\n{\"type\":\"turn.completed\"}\n";
        local["local_started"] = json!(true);
        local["local_exit_code"] = json!(0);
        local["local_receipt"] = json!({"thread_id":"fixture-completed","events_sha256":sha(events),"stderr_sha256":sha(b""),
            "model_requested":local["request"]["profile"]["model"],"reasoning_effort_requested":local["request"]["profile"]["reasoning_effort"]});
        store
            .preserve(&local, &format!("paper-sources/{key}/events.jsonl"), events)
            .unwrap();
        store
            .preserve(&local, &format!("paper-sources/{key}/stderr.log"), b"")
            .unwrap();
        store.save(&local).unwrap();
    }
    store.save(&parent).unwrap();
    let audit_key = source::operation_key(&plan, Stage::Audit);
    let original = store.get(&audit_key).unwrap().unwrap();
    let mut unknown = original.clone();
    unknown["local_exit_code"] = json!(7);
    store.save(&unknown).unwrap();
    assert!(revise(&parent, &mut store).is_err());
    store.save(&original).unwrap();
    drop(store);
    // These are actual CLI calls over the retained fixture checkpoint. They
    // have no run/resume or provider boundary and require no native Lean tool.
    crate::cli::execute(vec![
        "paper-pipeline".into(),
        "revise".into(),
        "--key".into(),
        plan.key.clone(),
        "--workspace".into(),
        temp.path().display().to_string(),
        "--rehearsal".into(),
    ])
    .unwrap();
    let mut store = Rehearsal::open(&root).unwrap();
    let selected = store.get(&plan.key).unwrap().unwrap();
    let key = s(&selected["preparation_revision"]["key"]).to_owned();
    let child = store.get(&key).unwrap().unwrap();
    assert!(child["revision_activated"].is_null());
    assert_eq!(
        store
            .jobs()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == OPERATION)
            .count(),
        2
    );
    drop(store);
    crate::cli::execute(vec![
        "paper-pipeline".into(),
        "status".into(),
        "--key".into(),
        key,
        "--workspace".into(),
        temp.path().display().to_string(),
        "--rehearsal".into(),
    ])
    .unwrap();
    let mut store = Rehearsal::open(&root).unwrap();
    assert_eq!(store.get(s(&child["key"])).unwrap().unwrap(), child);
    assert_eq!(provider.creates.len(), 2);
}

struct CrashAfterChild<'a> {
    ledger: Ledger<'a>,
    parent: String,
    crash: bool,
}
impl Checkpoints for CrashAfterChild<'_> {
    fn get(&mut self, key: &str) -> Result<Option<Value>> {
        self.ledger.get(key)
    }
    fn jobs(&mut self) -> Result<Vec<Value>> {
        self.ledger.jobs()
    }
    fn create(&mut self, row: &Value) -> Result<()> {
        self.ledger.create(row)
    }
    fn save(&mut self, row: &Value) -> Result<()> {
        if self.crash && row["key"] == self.parent && row["preparation_revision"].is_object() {
            self.crash = false;
            return Err(Error::Uncertain("fixture crash before parent link".into()));
        }
        self.ledger.save(row)
    }
    fn bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        self.ledger.get_bytes(path)
    }
    fn preserve(&mut self, row: &Value, path: &str, bytes: &[u8]) -> Result<()> {
        self.ledger
            .put(row, BTreeMap::from([(path.into(), bytes.to_vec())]))
    }
}

#[test]
fn real_ledger_recovers_crash_created_child_and_fences_concurrent_revision_link() {
    let temp = tempfile::tempdir().unwrap();
    let (plan, parent, mut rehearsal, mut provider) = rejected(temp.path());
    let files = original_files(&plan, &mut rehearsal);
    let mut git = Git::new(&files);
    let objects = git.objects.clone();
    let mut store = CrashAfterChild {
        ledger: Ledger::new(&mut git, "production-state").unwrap(),
        parent: plan.key.clone(),
        crash: true,
    };
    assert!(revise(&parent, &mut store).is_err());
    let all = store.jobs().unwrap();
    let mut orphan = all
        .into_iter()
        .find(|r| r["plan"]["revision"].is_object())
        .unwrap();
    assert!(activate_revision(&mut orphan, &mut store).is_err());
    assert!(advance_with_planner(
        &mut orphan,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!()
    )
    .is_err());
    let child = revise(&parent, &mut store).unwrap();
    assert_eq!(child, orphan);
    drop(store);
    let before_race = objects.lock().unwrap().files();
    let mut loser = Git::new(&files);
    let mut winner = loser.peer();
    let winner_parent = parent.clone();
    let winner_key = plan.key.clone();
    loser.at("PATCH", "/refs/heads/main", move || {
        let mut ledger = Ledger::new(&mut winner, "production-state").unwrap();
        let mut selected = revise(&winner_parent, &mut ledger).unwrap();
        activate_revision(&mut selected, &mut ledger).unwrap();
        let mut original = ledger.get(&winner_key).unwrap().unwrap();
        original["opaque_receipt"] = json!({"retain":"concurrent original receipt"});
        ledger.save(&original).unwrap();
    });
    let race_objects = loser.objects.clone();
    let mut ledger = Ledger::new(&mut loser, "production-state").unwrap();
    assert!(
        revise(&parent, &mut ledger).is_err(),
        "loser must fail its real Git checkpoint fence"
    );
    let current = ledger.get(&plan.key).unwrap().unwrap();
    assert!(current["opaque_receipt"].is_object());
    let selected = revise(&current, &mut ledger).unwrap();
    assert_eq!(selected["revision_activated"], true);
    assert_eq!(
        provider.creates.len(),
        2,
        "selection/crash/race never dispatches another provider"
    );
    for snapshot in [before_race, race_objects.lock().unwrap().files()] {
        for (path, bytes) in &files {
            if path != &format!("jobs/{}.json", plan.key) {
                assert_eq!(snapshot[path], *bytes, "original bytes: {path}");
            }
        }
    }
}

#[test]
fn ordinary_reconciliation_retains_an_unactivated_revision_without_provider_calls() {
    struct EmptySources;
    impl super::super::super::reconcile::Sources for EmptySources {
        fn candidates(&mut self) -> Result<Vec<Value>> {
            Ok(vec![])
        }
        fn same_source(&mut self, _: &Value, _: &Value) -> Result<bool> {
            panic!("no fresh source")
        }
        fn plan(&mut self, _: &Value) -> Result<Value> {
            panic!("no replacement source plan")
        }
        fn repository(&mut self, _: &Value) -> Result<PathBuf> {
            panic!("inactive revision must not need a checkout")
        }
    }
    struct NoFetch;
    impl crate::doi::Fetch for NoFetch {
        fn fetch(&self, _: &str, _: usize) -> Result<Vec<u8>> {
            panic!("no public readback for inactive preparation")
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let (plan, parent, mut rehearsal, _) = rejected(temp.path());
    let files = original_files(&plan, &mut rehearsal);
    let mut git = Git::new(&files);
    let objects = git.objects.clone();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    let child = revise(&parent, &mut ledger).unwrap();
    drop(ledger);
    let before = objects.lock().unwrap().files();
    let feed = json!({"schema":"mathesis.paper-targets-index.v1","targets":[]});
    let controls = super::super::super::reconcile::Controls {
        apply: true,
        work: temp.path(),
        workspace: "collection",
        feed: &feed,
    };
    let result = super::super::super::reconcile::reconcile(
        &mut git,
        None,
        &mut EmptySources,
        &json!({"enabled":true,"state_repository":"production-state","authoring_concurrency":1,
            "whole_paper":{"enabled":true,"new_admissions":true,"backend":"cma"}}),
        &controls,
        &NoFetch,
    )
    .unwrap();
    let waiting = arr(&result["originals"])
        .iter()
        .find(|r| r["key"] == child["key"])
        .unwrap();
    assert_eq!(waiting["status"], "actionable_wait");
    assert!(s(&waiting["gap"]).contains("explicit paper-pipeline resume"));
    assert_eq!(objects.lock().unwrap().files(), before);
}

#[test]
fn source_first_mechanical_rejection_has_one_explicit_revision_without_fake_audit() {
    let temp = tempfile::tempdir().unwrap();
    let plan = source_first_fixture();
    let proposal = b"{}".to_vec();
    let mut provider = Replay::new(&plan, proposal.clone(), b"{}".to_vec());
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut parent = start(plan.clone()).unwrap();
    assert_eq!(
        advance_with_planner(
            &mut parent,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!()
        )
        .unwrap()
        .state,
        Phase::NeedsRepair
    );
    assert_eq!(provider.creates.len(), 1);
    let key = source::operation_key(&plan, Stage::Proposal);
    let op = store.get(&key).unwrap().unwrap();
    let path = output_path(&op, "whole-paper-proposal");
    assert!(store
        .get(&source::operation_key(&plan, Stage::Audit))
        .unwrap()
        .is_none());
    let mut incomplete = op.clone();
    incomplete["cleanup_complete"] = json!(false);
    store.save(&incomplete).unwrap();
    assert!(revise(&parent, &mut store).is_err());
    store.save(&op).unwrap();
    let mut child = revise(&parent, &mut store).unwrap();
    let saved_parent = store.get(&plan.key).unwrap().unwrap();
    assert_eq!(revise(&saved_parent, &mut store).unwrap(), child);
    assert_eq!(provider.creates.len(), 1);
    assert!(child["plan"]["revision"]["audit_original_utf8"].is_null());
    assert_eq!(
        child["plan"]["revision"]["mechanical_rejection"]["output_sha256"],
        sha(&proposal)
    );
    assert!(advance_with_planner(
        &mut child,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!()
    )
    .is_err());
    let mut original_resume = saved_parent.clone();
    assert_eq!(
        advance_with_planner(
            &mut original_resume,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!()
        )
        .unwrap()
        .state,
        Phase::NeedsRepair
    );
    assert_eq!(original_resume, saved_parent);
    activate_revision(&mut child, &mut store).unwrap();
    let revised = saved_plan(&child).unwrap();
    provider.outputs.insert(
        source::operation_key(&revised, Stage::Proposal),
        b"{}".to_vec(),
    );
    assert_eq!(
        advance_with_planner(
            &mut child,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!()
        )
        .unwrap()
        .state,
        Phase::NeedsRepair
    );
    assert_eq!(provider.creates.len(), 2);
    assert!(revise(&child, &mut store).is_err());
    assert_eq!(store.get(&key).unwrap().unwrap(), op);
    assert_eq!(store.bytes(&path).unwrap().unwrap(), proposal);
}

#[test]
fn source_anchor_batch_and_legacy_rejections_replay_without_rewriting_original_evidence() {
    for legacy in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let plan = source_first_fixture();
        let mut inventory = source_first_proposal(&plan);
        inventory.entries[1].clauses[0]
            .source
            .quote
            .make_ascii_uppercase();
        inventory.entries[2].clauses[0].source.occurrence = usize::MAX;
        let proposal = packed(&serde_json::to_value(inventory).unwrap());
        let mut provider = Replay::new(&plan, proposal.clone(), b"{}".to_vec());
        let mut store = Rehearsal::open(temp.path()).unwrap();
        let mut parent = start(plan.clone()).unwrap();
        let result = advance_with_planner(
            &mut parent,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!("invalid source anchors must not reach target planning"),
        )
        .unwrap();
        assert_eq!(result.state, Phase::NeedsRepair);
        assert!(s(&parent["last_error"]["message"]).contains("\"invalid\":2"));
        if legacy {
            // A synthetic pre-diagnostics receipt, with its original exact
            // deterministic text; selection must retain these saved bytes.
            parent["last_error"]["message"] =
                json!("stale or invented exact source clause/occurrence");
            store.save(&parent).unwrap();
        }
        let error = parent["last_error"].clone();
        let key = source::operation_key(&plan, Stage::Proposal);
        let operation = store.get(&key).unwrap().unwrap();
        let path = output_path(&operation, "whole-paper-proposal");
        let mut forged = parent.clone();
        forged["last_error"]["message"] = json!(format!("{} forged suffix", s(&error["message"])));
        assert!(revise(&forged, &mut store).is_err());
        let child = revise(&parent, &mut store).unwrap();
        let child_plan = saved_plan(&child).unwrap();
        let retained = child_plan.revision.as_ref().unwrap();
        assert_eq!(retained.proposal_original_utf8.as_bytes(), proposal);
        assert_eq!(
            retained.mechanical_rejection.as_ref().unwrap()["error"],
            error
        );
        let mut tampered = child.clone();
        tampered["plan"]["revision"]["mechanical_rejection"]["error"]["message"] =
            json!("stale or invented exact source clause/occurrence forged suffix");
        assert!(saved_plan(&tampered).is_err());
        assert_eq!(store.get(&key).unwrap().unwrap(), operation);
        assert_eq!(store.bytes(&path).unwrap().unwrap(), proposal);
        assert!(store
            .get(&source::operation_key(&plan, Stage::Audit))
            .unwrap()
            .is_none());
        assert_eq!(provider.creates.len(), 1);
        assert!(parent["handoff"].is_null());
        assert!(child["handoff"].is_null());
        assert_eq!(child["proof_credit"], false);
    }
}

#[test]
fn source_first_has_one_mechanical_and_one_real_audit_repair() {
    let temp = tempfile::tempdir().unwrap();
    let plan = source_first_fixture();
    let mut provider = Replay::new(&plan, b"{}".to_vec(), b"{}".to_vec());
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut original = start(plan.clone()).unwrap();
    let advance = |run: &mut Value, store: &mut Rehearsal, provider: &mut Replay| {
        advance_with_planner(
            run,
            store,
            Some(provider),
            &execution(temp.path()),
            |_| panic!(),
        )
        .unwrap()
    };
    assert_eq!(
        advance(&mut original, &mut store, &mut provider).state,
        Phase::NeedsRepair
    );
    let mut mechanical = revise(&original, &mut store).unwrap();
    activate_revision(&mut mechanical, &mut store).unwrap();
    let mech_plan = saved_plan(&mechanical).unwrap();
    let raw = packed(&serde_json::to_value(source_first_proposal(&mech_plan)).unwrap());
    let mut audit = source::tests::audit(&mech_plan, &raw);
    audit.disposition = AuditDisposition::Revise;
    audit.entries[0].verdict = source::Verdict::Gap;
    audit.selection_checks = Some(BTreeMap::from([(
        "least-extension".into(),
        "Independent fixture reviews the boundary cases and useful conclusion.".into(),
    )]));
    let raw_audit = packed(&serde_json::to_value(audit).unwrap());
    let producer_key = source::operation_key(&mech_plan, Stage::Proposal);
    let audit_key = source::operation_key(&mech_plan, Stage::Audit);
    provider.outputs.insert(producer_key.clone(), raw.clone());
    provider
        .outputs
        .insert(audit_key.clone(), raw_audit.clone());
    assert_eq!(
        advance(&mut mechanical, &mut store, &mut provider).state,
        Phase::RequiresSourceRevision
    );
    let audit_op = store.get(&audit_key).unwrap().unwrap();
    let mut incomplete = audit_op.clone();
    incomplete["cleanup_complete"] = json!(false);
    store.save(&incomplete).unwrap();
    assert!(revise(&mechanical, &mut store).is_err());
    store.save(&audit_op).unwrap();
    let mut revised = revise(&mechanical, &mut store).unwrap();
    let saved_mechanical = store.get(s(&mechanical["key"])).unwrap().unwrap();
    assert_eq!(revise(&saved_mechanical, &mut store).unwrap(), revised);
    assert_eq!(provider.creates.len(), 3);
    let revised_plan = saved_plan(&revised).unwrap();
    assert_eq!(
        revised_plan.revision.as_ref().unwrap().parent.as_ref(),
        &mech_plan
    );
    let revision_json = &revised["plan"]["revision"];
    assert_eq!(
        revision_json["audit_repair_evidence"]["audit_output_sha256"],
        sha(&raw_audit)
    );
    let prompt = source::operation(
        &revised_plan,
        Stage::Proposal,
        None,
        "cma",
        "collection",
        provider::ORIGIN,
    )
    .unwrap();
    assert!(s(&prompt["request"]["initial_message"])
        .contains("A weak inequality does not assert that equality is attainable"));
    activate_revision(&mut revised, &mut store).unwrap();
    provider.outputs.insert(
        source::operation_key(&revised_plan, Stage::Proposal),
        b"{}".to_vec(),
    );
    assert_eq!(
        advance(&mut revised, &mut store, &mut provider).state,
        Phase::NeedsRepair
    );
    assert!(revise(&revised, &mut store).is_err());
    assert_eq!(provider.creates.len(), 4);
    assert_eq!(store.get(&audit_key).unwrap().unwrap(), audit_op);
}
