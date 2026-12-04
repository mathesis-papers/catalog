//! Orchestration/transport fixtures. No mathematical admission, provider call,
//! Lean build or research credit is claimed by this suite.
use super::*;

#[path = "revision_tests.rs"]
mod revision_tests;

fn fixture() -> Plan {
    let original = source::tests::fixture();
    source::plan_from_bytes(
        &original.input,
        &original
            .sources
            .iter()
            .map(|s| (s.member.path.clone(), s.text.as_bytes().to_vec()))
            .collect(),
        &packed(&original.registry),
        &original
            .existing_targets
            .iter()
            .map(|(id, s)| (id.clone(), s.as_bytes().to_vec()))
            .collect(),
        &super::super::resources(),
    )
    .unwrap()
}
fn packets(plan: &Plan) -> (Vec<u8>, Vec<u8>) {
    let proposal = serde_json::to_vec_pretty(&source::tests::proposal(plan)).unwrap();
    let audit = serde_json::to_vec_pretty(&source::tests::audit(plan, &proposal)).unwrap();
    (proposal, audit)
}
fn execution(work: &Path) -> Execution<'_> {
    Execution {
        backend: "cma",
        workspace: "collection",
        work,
        capacity: None,
        lanes: None,
    }
}
fn child_plan(plan: &Plan, intake: &Intake) -> Result<Value> {
    let member = plan
        .sources
        .iter()
        .find(|s| s.member.path == intake.source.path)
        .unwrap();
    super::super::loaded_plan(
        intake,
        member.text.clone(),
        plan.registry.clone(),
        &packed(&plan.registry),
    )
}

struct Replay {
    outputs: BTreeMap<String, Vec<u8>>,
    creates: Vec<(String, String, Vec<u8>)>,
    handles: BTreeMap<String, String>,
    deleted: BTreeSet<String>,
    lose_create: bool,
    origin: &'static str,
}
impl Replay {
    fn new(plan: &Plan, proposal: Vec<u8>, audit: Vec<u8>) -> Self {
        Self {
            outputs: BTreeMap::from([
                (source::operation_key(plan, Stage::Proposal), proposal),
                (source::operation_key(plan, Stage::Audit), audit),
            ]),
            creates: vec![],
            handles: BTreeMap::new(),
            deleted: BTreeSet::new(),
            lose_create: false,
            origin: provider::ORIGIN,
        }
    }
}
impl Provider for Replay {
    fn new_operation_origin(&self) -> &str {
        self.origin
    }
    fn facts(&mut self, _: &str, workspace: &str) -> Result<String> {
        assert_eq!(workspace, "collection");
        Ok("fixture-sandbox".into())
    }
    fn call(
        &mut self,
        origin: &str,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        key: Option<&str>,
        _: bool,
    ) -> Result<Option<Value>> {
        if method == "POST" && path == "/api/v1/agents" {
            let idempotency = key.unwrap();
            let key = idempotency
                .strip_prefix("mathesis:paper-preparation:")
                .unwrap();
            self.creates
                .push((origin.into(), idempotency.into(), body.unwrap().to_vec()));
            let handle = format!("fixture-{}", &key[..16]);
            self.handles.insert(handle.clone(), key.into());
            if self.lose_create {
                self.lose_create = false;
                return Err(Error::Uncertain(
                    "fixture lost original create receipt".into(),
                ));
            }
            return Ok(Some(json!({"id":handle})));
        }
        if let Some(handle) = path.strip_prefix("/api/v1/agent-lifecycle/") {
            let key = &self.handles[handle];
            return Ok(Some(if self.outputs.contains_key(key) {
                json!({"status":"succeeded","agent_id":handle})
            } else {
                json!({"status":"running"})
            }));
        }
        if let Some(handle) = path.strip_prefix("/api/v1/agents/") {
            assert!(self.handles.contains_key(handle));
            if method == "DELETE" {
                self.deleted.insert(handle.into());
                return Ok(None);
            }
            assert_eq!(method, "GET");
            return Ok(Some(
                json!({"status":if self.deleted.contains(handle) {"deleted"} else {"stopped"},
                "sandbox":{"id":"fixture-sandbox"},"worktree":{"path":"/home/fixture/worktree"},
                "first_message":{"state":"completed"}}),
            ));
        }
        panic!("unexpected fixture call {method} {path}")
    }
    fn file(&mut self, op: &Value, path: &str) -> Result<Vec<u8>> {
        assert_eq!(
            path,
            format!(
                "{}{stage}.json",
                provider::artifact_prefix(op)?,
                stage = s(&op["identity"]["stage"])
            )
        );
        Ok(self.outputs[s(&op["key"])].clone())
    }
}

#[test]
fn v2_child_keeps_selected_conclusion_even_when_another_theorem_shares_its_source() {
    let plan = fixture();
    let (proposal, audit) = packets(&plan);
    let handoff = source::validate(&plan, &proposal, &audit).unwrap();
    let candidate = &handoff.candidates[0];
    let intake: Intake = serde_json::from_value(candidate.intake.clone()).unwrap();
    let mut run = child_plan(&plan, &intake).unwrap();
    run["whole_paper"] = child_context(
        &plan,
        &handoff,
        candidate,
        "fixture/original-handoff.json",
        &json!("e".repeat(64)),
    )
    .unwrap();
    let conclusion = &candidate.clauses["statement"].quote;
    let different_result = &handoff.inventory.entries[1].clauses[0].source.quote;
    assert_ne!(conclusion, different_result);
    // This is only a packet/source-selection fixture. The placeholder Lean is
    // deliberately unchanged: byte coverage does not establish correspondence.
    let mut child_proposal = json!({
        "producer_operation":super::super::operation_key(&run,"proposal"),
        "repository":intake.repository,"target_id":intake.target_id,"kind":intake.kind,
        "source":intake.source,"source_digest":intake.source.sha256,
        "environment":plan.registry["environment"],
        "target":{"lean":"import Mathlib\ndef wishpool_target_prop : Prop := True\n","target_digest":"HOST_SHA256"},
        "review_scope":{"target_digest":"HOST_SHA256"},
        "clauses":[{"source":"source.md","excerpt":different_result}]
    });
    let wrong = serde_json::to_vec_pretty(&child_proposal).unwrap();
    let error = super::super::finalize_proposal(&run, &wrong).unwrap_err();
    assert!(error.to_string().contains("omits selected conclusion"));
    assert_eq!(
        serde_json::from_slice::<Value>(&wrong).unwrap(),
        child_proposal
    );
    let mut retained = run.clone();
    retained["proposal"] = child_proposal.clone();
    retained["phase"] = json!("awaiting_audit");
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let outcome =
        super::super::advance(&mut retained, &mut store, None, &execution(temp.path())).unwrap();
    assert_eq!(outcome.state, Phase::NeedsRepair);
    assert_eq!(retained["proposal"], child_proposal);
    assert!(store
        .get(&super::super::operation_key(&retained, "audit"))
        .unwrap()
        .is_none());

    // Several exact source clauses may jointly cover one selected conclusion;
    // no single-excerpt or producer clause-label convention is imposed.
    let split = conclusion.len() / 2;
    assert!(conclusion.is_char_boundary(split));
    child_proposal["clauses"] = json!([
        {"source":"source.md","excerpt":&conclusion[..split]},
        {"source":"source.md","excerpt":&conclusion[split..]}
    ]);
    let correct = serde_json::to_vec_pretty(&child_proposal).unwrap();
    super::super::finalize_proposal(&run, &correct).unwrap();
    child_proposal["clauses"][1]["excerpt"] = json!(&conclusion[split + 1..]);
    assert!(super::super::finalize_proposal(&run, &packed(&child_proposal)).is_err());
    child_proposal["clauses"] = json!([{"source":"other.md","excerpt":conclusion}]);
    assert!(super::super::finalize_proposal(&run, &packed(&child_proposal)).is_err());

    // A saved V1 child and the original single-target route keep their contract
    // and do not gain a retrospective V2 source-selection requirement.
    run["whole_paper"]["inventory"]["schema"] = json!("mathesis.whole-paper-decomposition.v1");
    super::super::finalize_proposal(&run, &wrong).unwrap();
    run.as_object_mut().unwrap().remove("whole_paper");
    super::super::finalize_proposal(&run, &wrong).unwrap();
}

#[test]
fn full_source_caller_runs_producer_then_auditor_then_existing_candidate_intake() {
    let plan = fixture();
    let (proposal, audit) = packets(&plan);
    let handoff = source::validate(&plan, &proposal, &audit).unwrap();
    let mut provider = Replay::new(&plan, proposal.clone(), audit.clone());
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let mut planned_intakes = Vec::new();
    let result = advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |intake| {
            planned_intakes.push(serde_json::to_value(intake)?);
            child_plan(&plan, intake)
        },
    )
    .unwrap();
    assert_eq!(result.state, Phase::AwaitingPreparation); // original child is provisioning
    assert_eq!(planned_intakes, vec![handoff.candidates[0].intake.clone()]);
    assert_eq!(provider.creates.len(), 3);
    let requests: Vec<Value> = provider
        .creates
        .iter()
        .map(|(_, _, b)| serde_json::from_slice(b).unwrap())
        .collect();
    let full_source = &plan.sources[0].text;
    // Prompts contain JSON-escaped complete source, never just excerpts.
    let escaped = serde_json::to_string(full_source).unwrap();
    for request in &requests {
        assert!(s(&request["initial_message"]).contains(&escaped));
        assert_eq!(
            request["profile"]["model"],
            plan.resources["execution_policy"]["model"]
        );
        assert_eq!(
            request["profile"]["reasoning_effort"],
            plan.resources["execution_policy"]["reasoning_effort"]
        );
    }
    assert!(s(&requests[0]["name"]).contains("whole-paper-proposal"));
    assert!(s(&requests[1]["name"]).contains("whole-paper-audit"));
    assert!(s(&requests[1]["initial_message"]).contains(&sha(&proposal)));
    assert!(s(&requests[2]["initial_message"]).contains("whole_paper"));
    assert!(s(&requests[2]["initial_message"]).contains("dependency_entries"));
    assert_eq!(
        run["handoff"]["inventory"]["entries"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        run["handoff"]["inventory"]["entries"][5]["disposition"],
        "source_incomplete"
    );
    assert_eq!(run["handoff"]["source_admitted"], false);
    assert_eq!(run["handoff"]["proof_credit"], false);
    assert_eq!(
        run["children"][0]["dependency_entries"],
        json!(["closure-definition"])
    );
    assert_eq!(
        store.bytes(s(&run["handoff_path"])).unwrap().unwrap(),
        packed(&run["handoff"])
    );
    for (stage, name, original) in [
        (Stage::Proposal, "whole-paper-proposal", proposal),
        (Stage::Audit, "whole-paper-audit", audit),
    ] {
        let op = store
            .get(&source::operation_key(&plan, stage))
            .unwrap()
            .unwrap();
        assert_eq!(
            store.bytes(&output_path(&op, name)).unwrap().unwrap(),
            original
        );
        assert_eq!(op["cleanup_complete"], true);
    }
    let before = provider.creates.clone();
    let child_key = run["active_child"].clone();
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("must resume original child"),
    )
    .unwrap();
    assert_eq!(provider.creates, before);
    assert_eq!(run["active_child"], child_key);
}

#[test]
fn uncertain_full_source_create_reuses_original_request_origin_and_idempotency() {
    let plan = fixture();
    let (proposal, audit) = packets(&plan);
    let mut provider = Replay::new(&plan, proposal, audit);
    provider.lose_create = true;
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let unknown =
        json!({"key":"f".repeat(64),"kind":"future-opaque-job","phase":"unknown","keep":[1,2]});
    store.save(&unknown).unwrap();
    assert_eq!(
        advance_with_planner(
            &mut run,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!("uncertain producer cannot hand off")
        )
        .unwrap()
        .state,
        Phase::ProviderUncertain
    );
    let key = source::operation_key(&plan, Stage::Proposal);
    let original = store.get(&key).unwrap().unwrap();
    provider.origin = provider::LEGACY;
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |i| child_plan(&plan, i),
    )
    .unwrap();
    assert_eq!(provider.creates[0], provider.creates[1]);
    let recovered = store.get(&key).unwrap().unwrap();
    for field in [
        "request",
        "request_serialized",
        "identity",
        "idempotency_key",
        "cma_origin",
    ] {
        assert_eq!(original[field], recovered[field]);
    }
    assert_eq!(provider.handles.len(), 3); // retry was the original idempotent operation
    assert_eq!(store.get(s(&unknown["key"])).unwrap().unwrap(), unknown);
}

#[test]
fn audit_revise_and_invalid_original_output_never_start_partial_candidates() {
    for invalid in [false, true] {
        let plan = fixture();
        let (proposal, _) = packets(&plan);
        let mut audit = source::tests::audit(&plan, &proposal);
        audit.entries[2].verdict = source::Verdict::Gap;
        if !invalid {
            audit.disposition = AuditDisposition::Revise;
        }
        let audit = serde_json::to_vec(&audit).unwrap();
        let mut provider = Replay::new(&plan, proposal, audit.clone());
        let temp = tempfile::tempdir().unwrap();
        let mut store = Rehearsal::open(temp.path()).unwrap();
        let mut run = start(plan.clone()).unwrap();
        let expected = if invalid {
            Phase::NeedsRepair
        } else {
            Phase::RequiresSourceRevision
        };
        for _ in 0..2 {
            assert_eq!(
                advance_with_planner(
                    &mut run,
                    &mut store,
                    Some(&mut provider),
                    &execution(temp.path()),
                    |_| panic!("no partial intake")
                )
                .unwrap()
                .state,
                expected
            );
        }
        assert_eq!(provider.creates.len(), 2);
        assert!(run["children"].as_array().unwrap().is_empty());
        let op = store
            .get(&source::operation_key(&plan, Stage::Audit))
            .unwrap()
            .unwrap();
        let path = output_path(&op, "whole-paper-audit");
        assert_eq!(store.bytes(&path).unwrap().unwrap(), audit);
        assert!(store.preserve(&op, &path, b"replacement").is_err());
    }
}

#[test]
fn exact_saved_request_mismatch_and_local_uncertainty_do_not_start_replacements() {
    let plan = fixture();
    let (proposal, audit) = packets(&plan);
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let mut op = source::operation(
        &plan,
        Stage::Proposal,
        None,
        "local-codex",
        "local",
        provider::ORIGIN,
    )
    .unwrap();
    op["phase"] = json!("authoring");
    op["local_started"] = json!(true);
    op["opaque_original_receipt"] = json!({"keep":true});
    store.save(&op).unwrap();
    let local = Execution {
        backend: "local-codex",
        workspace: "local",
        work: temp.path(),
        capacity: None,
        lanes: None,
    };
    for _ in 0..2 {
        assert_eq!(
            advance_with_planner(&mut run, &mut store, None, &local, |_| panic!("no handoff"))
                .unwrap()
                .state,
            Phase::ProviderUncertain
        );
    }
    assert_eq!(store.get(s(&op["key"])).unwrap().unwrap(), op);
    op["request"]["profile"]["model"] = json!("different provider policy");
    store.save(&op).unwrap();
    assert_eq!(
        advance_with_planner(&mut run, &mut store, None, &local, |_| panic!("no handoff"))
            .unwrap()
            .state,
        Phase::NeedsRepair
    );
    let mut provider = Replay::new(&plan, proposal, audit);
    assert_eq!(
        advance_with_planner(
            &mut run,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!("no handoff")
        )
        .unwrap()
        .state,
        Phase::NeedsRepair
    );
    assert!(provider.creates.is_empty());
}

#[test]
fn missing_original_bytes_remain_uncertain_without_a_new_operation() {
    let plan = fixture();
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let mut op = source::operation(
        &plan,
        Stage::Proposal,
        None,
        "cma",
        "collection",
        provider::ORIGIN,
    )
    .unwrap();
    op["phase"] = json!("awaiting_review");
    op["output_saved"] = json!(true);
    op["output_sha256"] = json!("f".repeat(64));
    store.save(&op).unwrap();
    let (proposal, audit) = packets(&plan);
    let mut provider = Replay::new(&plan, proposal, audit);
    for _ in 0..2 {
        assert_eq!(
            advance_with_planner(
                &mut run,
                &mut store,
                Some(&mut provider),
                &execution(temp.path()),
                |_| panic!("no handoff without original bytes")
            )
            .unwrap()
            .state,
            Phase::ProviderUncertain
        );
    }
    assert!(provider.creates.is_empty());
    assert_eq!(store.get(s(&op["key"])).unwrap().unwrap(), op);
}

#[test]
fn dependencies_order_candidates_and_owner_gate_prevents_sibling_registry_overwrite() {
    let plan = fixture();
    let mut proposal = source::tests::proposal(&plan);
    // A second candidate uses a distinct exact source conclusion. It depends
    // transitively on least-extension through a noncandidate supporting entry.
    let mut second = proposal.entries[2].clone();
    second.id = "second-result".into();
    second.primary = false;
    second.clauses[0].source.quote = plan.sources[0]
        .text
        .split("\n\n")
        .nth(6)
        .unwrap()
        .trim_end()
        .into();
    second.dependencies = vec!["intermediate".into()];
    let mut middle = proposal.entries[0].clone();
    middle.id = "intermediate".into();
    middle.dependencies = vec!["least-extension".into()];
    for coverage in &mut proposal.coverage {
        if coverage.entries.contains(&"closure-definition".to_string()) {
            coverage.entries.push("intermediate".into());
        }
        if coverage
            .entries
            .iter()
            .any(|id| id == "least-extension" || id == "finite-iteration")
        {
            coverage.entries.push("second-result".into());
        }
    }
    // The second result shares definition/credit/proof anchors with the first.
    proposal.entries.insert(0, second);
    proposal.entries.push(middle);
    let proposal = serde_json::to_vec(&proposal).unwrap();
    let audit = serde_json::to_vec(&source::tests::audit(&plan, &proposal)).unwrap();
    let handoff = source::validate(&plan, &proposal, &audit).unwrap();
    assert_eq!(
        candidate_order(&handoff),
        vec!["least-extension", "second-result"]
    );
    let mut provider = Replay::new(&plan, proposal, audit);
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let mut prepared = Vec::new();
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |intake| {
            prepared.push(intake.target_id.clone());
            let mut child = child_plan(&plan, intake)?;
            child["phase"] = json!("awaiting_owner_admission");
            Ok(child)
        },
    )
    .unwrap();
    assert_eq!(prepared.len(), 1);
    assert_eq!(run["phase"], "awaiting_owner_admission");
    assert_eq!(run["children"].as_array().unwrap().len(), 1);
    assert_eq!(provider.creates.len(), 2);
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("owner gate still pending"),
    )
    .unwrap();
    let key = s(&run["active_child"]).to_owned();
    let mut first = store.get(&key).unwrap().unwrap();
    first["phase"] = json!("published"); // fixture of existing publisher's result
    first["publication"] = json!({"state":"ready","registry_revision":"c".repeat(40)});
    first["proposal"] = json!({"target":{"target_digest":"d".repeat(64)}});
    store.save(&first).unwrap();
    advance_with_planner(&mut run,&mut store,Some(&mut provider),&execution(temp.path()),|intake| {
        assert_eq!(intake.base_revision,"c".repeat(40));
        assert_eq!(serde_json::to_value(intake)?["source"],handoff.candidates.iter().find(|c|c.entry_id == "second-result").unwrap().intake["source"]);
        let mut child = child_plan(&plan,intake)?;
        let first_id = s(&first["identity"]["intake"]["target_id"]);
        child["registry"]["targets"][first_id] = json!({"target_digest":first["proposal"]["target"]["target_digest"],"source":first["identity"]["intake"]["source"]});
        child["phase"] = json!("awaiting_owner_admission");
        Ok(child)
    }).unwrap();
    assert_eq!(run["children"].as_array().unwrap().len(), 2);
    assert_eq!(
        run["handoff"]["candidates"][0]["intake"]["base_revision"],
        plan.input.base_revision
    );
    assert_eq!(
        run["children"][1]["intake"]["base_revision"],
        "c".repeat(40)
    );
}

#[test]
fn shared_clause_candidates_advance_serially_and_preserve_the_first_admitted_target() {
    let (plan, inventory) = source::tests::shared_conclusions(&super::super::resources());
    let proposal = serde_json::to_vec_pretty(&inventory).unwrap();
    let audit = serde_json::to_vec_pretty(&source::tests::audit(&plan, &proposal)).unwrap();
    let handoff = source::validate(&plan, &proposal, &audit).unwrap();
    assert_eq!(
        candidate_order(&handoff),
        vec!["least-extension", "fixed-join"]
    );
    assert_eq!(
        serde_json::to_value(&handoff.candidates[0].clauses).unwrap(),
        serde_json::to_value(&handoff.candidates[1].clauses).unwrap()
    );
    let mut provider = Replay::new(&plan, proposal.clone(), audit.clone());
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let mut planned = Vec::new();
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |intake| {
            planned.push(intake.target_id.clone());
            let mut child = child_plan(&plan, intake)?;
            // Transport fixture of an existing admission gate, not an audit or CI.
            child["phase"] = json!("awaiting_owner_admission");
            Ok(child)
        },
    )
    .unwrap();
    assert_eq!(run["phase"], "awaiting_owner_admission");
    assert_eq!(planned.len(), 1);
    assert_eq!(run["children"].as_array().unwrap().len(), 1);
    let original_handoff = store.bytes(s(&run["handoff_path"])).unwrap().unwrap();
    let original_requests = provider.creates.clone();
    assert_eq!(original_requests.len(), 2); // independent full-source operations
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("the first owner gate must finish before any sibling is planned"),
    )
    .unwrap();
    assert_eq!(run["children"].as_array().unwrap().len(), 1);

    let first_key = s(&run["active_child"]).to_owned();
    let mut first = store.get(&first_key).unwrap().unwrap();
    let first_id = s(&first["identity"]["intake"]["target_id"]).to_owned();
    // Only the existing publisher can establish this state in production.
    first["phase"] = json!("published");
    first["publication"] = json!({"state":"ready","registry_revision":"d".repeat(40)});
    first["proposal"] =
        json!({"target":{"target_digest":sha(b"fixture first admitted target bytes")}});
    store.save(&first).unwrap();
    let admitted = json!({"kind":first["identity"]["intake"]["kind"],
        "target_digest":first["proposal"]["target"]["target_digest"],
        "source":first["identity"]["intake"]["source"],"state":"ready"});
    let mut next_registry = plan.registry.clone();
    next_registry["targets"][&first_id] = admitted.clone();
    let published_registry = next_registry.clone();
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |intake| {
            assert_eq!(intake.base_revision, "d".repeat(40));
            assert_ne!(intake.target_id, first_id);
            // The real planner rejects an ID already in the published base. Use
            // that same condition before loading this immutable registry fixture.
            assert!(next_registry["targets"].get(&intake.target_id).is_none());
            planned.push(intake.target_id.clone());
            let mut child = super::super::loaded_plan(
                intake,
                plan.sources[0].text.clone(),
                next_registry.clone(),
                &packed(&next_registry),
            )?;
            child["phase"] = json!("awaiting_owner_admission");
            Ok(child)
        },
    )
    .unwrap();
    assert_eq!(run["phase"], "awaiting_owner_admission");
    assert_eq!(planned.len(), 2);
    assert_ne!(planned[0], planned[1]);
    assert_eq!(run["children"].as_array().unwrap().len(), 2);
    let second_key = s(&run["active_child"]).to_owned();
    assert_ne!(first_key, second_key);
    let mut second = store.get(&second_key).unwrap().unwrap();
    assert_eq!(second["registry"], published_registry);
    assert_eq!(second["registry"]["targets"][&first_id], admitted);
    assert_eq!(
        second["registry"]["targets"]["intersections"],
        plan.registry["targets"]["intersections"]
    );
    assert_eq!(store.get(&first_key).unwrap().unwrap(), first);
    // The second child also waits at its own original owner/CI/publication gate.
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("resume the two original children, never replace them"),
    )
    .unwrap();
    assert_eq!(run["phase"], "awaiting_owner_admission");
    second["phase"] = json!("published");
    second["publication"] = json!({"state":"ready","registry_revision":"e".repeat(40)});
    store.save(&second).unwrap();
    let result = advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("all candidates already have original child links"),
    )
    .unwrap();
    assert_eq!(result.state, Phase::CandidateIntakeComplete);
    assert!(run["active_child"].is_null());
    assert_eq!(store.get(&first_key).unwrap().unwrap(), first);
    assert_eq!(store.get(&second_key).unwrap().unwrap(), second);
    assert_eq!(
        store.bytes(s(&run["handoff_path"])).unwrap().unwrap(),
        original_handoff
    );
    assert_eq!(provider.creates, original_requests);
    for (stage, name, original) in [
        (Stage::Proposal, "whole-paper-proposal", proposal),
        (Stage::Audit, "whole-paper-audit", audit),
    ] {
        let op = store
            .get(&source::operation_key(&plan, stage))
            .unwrap()
            .unwrap();
        assert_eq!(
            store.bytes(&output_path(&op, name)).unwrap().unwrap(),
            original
        );
    }
    assert_eq!(
        run["handoff"]["candidates"][0]["intake"]["base_revision"],
        plan.input.base_revision
    );
    assert_eq!(
        run["children"][1]["intake"]["base_revision"],
        "d".repeat(40)
    );
    assert_eq!(run["proof_credit"], false);
}

#[test]
fn duplicate_generated_identity_is_rejected_before_handoff_preservation_or_child_planning() {
    let (plan, mut inventory) = source::tests::shared_conclusions(&super::super::resources());
    let least = inventory
        .entries
        .iter()
        .find(|e| e.id == "least-extension")
        .unwrap()
        .clone();
    let join = &mut inventory.entries[0];
    let mut alias = least
        .clauses
        .iter()
        .find(|c| c.id == "statement")
        .unwrap()
        .clone();
    alias.id = "statement-alias".into();
    join.clauses.push(alias);
    join.brief.as_mut().unwrap().conclusions = least.brief.unwrap().conclusions;
    join.brief
        .as_mut()
        .unwrap()
        .conclusions
        .clauses
        .push("statement-alias".into());
    let proposal = serde_json::to_vec(&inventory).unwrap();
    source::validate_proposal(&plan, &proposal).unwrap();
    let audit = serde_json::to_vec(&source::tests::audit(&plan, &proposal)).unwrap();
    let mut provider = Replay::new(&plan, proposal.clone(), audit.clone());
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let result = advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("duplicate generated IDs must not reach the child planner"),
    )
    .unwrap();
    assert_eq!(result.state, Phase::NeedsRepair);
    assert!(s(&run["last_error"]["message"]).contains("duplicate generated candidate target ID"));
    assert!(run["handoff"].is_null());
    assert!(run["children"].as_array().unwrap().is_empty());
    assert!(store
        .bytes(&evidence_path(&plan.key, "handoff"))
        .unwrap()
        .is_none());
    assert_eq!(provider.creates.len(), 2);
    for (stage, name, original) in [
        (Stage::Proposal, "whole-paper-proposal", proposal),
        (Stage::Audit, "whole-paper-audit", audit),
    ] {
        let op = store
            .get(&source::operation_key(&plan, stage))
            .unwrap()
            .unwrap();
        assert_eq!(
            store.bytes(&output_path(&op, name)).unwrap().unwrap(),
            original
        );
    }
}

#[test]
fn legacy_saved_handoff_is_retained_as_a_compatibility_boundary_without_rekeying() {
    let (plan, inventory) = source::tests::shared_conclusions(&super::super::resources());
    let proposal = serde_json::to_vec(&inventory).unwrap();
    let audit = serde_json::to_vec(&source::tests::audit(&plan, &proposal)).unwrap();
    let mut legacy = source::validate(&plan, &proposal, &audit).unwrap();
    for candidate in &mut legacy.candidates {
        // The former production derivation, including its shared-map collision.
        candidate.intake["target_id"] = json!(format!(
            "paper-{}",
            &sha(&packed(
                &json!({"repository":plan.input.repository,"clauses":candidate.clauses})
            ))[..24]
        ));
    }
    assert_eq!(
        legacy.candidates[0].intake["target_id"],
        legacy.candidates[1].intake["target_id"]
    );
    let original = packed(&serde_json::to_value(&legacy).unwrap());
    let mut run = start(plan.clone()).unwrap();
    run["handoff"] = serde_json::to_value(&legacy).unwrap();
    run["handoff_path"] = json!(evidence_path(&plan.key, "handoff"));
    run["handoff_sha256"] = json!(sha(&original));
    let first_candidate = legacy
        .candidates
        .iter()
        .find(|c| c.entry_id == "least-extension")
        .unwrap();
    let intake: Intake = serde_json::from_value(first_candidate.intake.clone()).unwrap();
    let mut admitted_child = child_plan(&plan, &intake).unwrap();
    admitted_child["phase"] = json!("published");
    admitted_child["publication"] = json!({"state":"ready","registry_revision":"d".repeat(40)});
    run["active_child"] = admitted_child["key"].clone();
    run["children"] = json!([{"entry_id":first_candidate.entry_id,"key":admitted_child["key"],
        "intake":first_candidate.intake,"dependency_entries":first_candidate.dependency_entries}]);
    let original_children = run["children"].clone();
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    store
        .preserve(&run, s(&run["handoff_path"]), &original)
        .unwrap();
    store.save(&admitted_child).unwrap();
    let mut provider = Replay::new(&plan, proposal, audit);
    let mut requests = None;
    for _ in 0..2 {
        let result = advance_with_planner(
            &mut run,
            &mut store,
            Some(&mut provider),
            &execution(temp.path()),
            |_| panic!("a saved original handoff cannot be silently rekeyed"),
        )
        .unwrap();
        assert_eq!(result.state, Phase::NeedsRepair);
        assert!(s(&run["last_error"]["message"]).contains("saved whole-paper handoff differs"));
        assert_eq!(run["handoff"], serde_json::to_value(&legacy).unwrap());
        assert_eq!(
            store.bytes(s(&run["handoff_path"])).unwrap().unwrap(),
            original
        );
        assert_eq!(run["children"], original_children);
        assert_eq!(run["active_child"], admitted_child["key"]);
        assert_eq!(
            store.get(s(&admitted_child["key"])).unwrap().unwrap(),
            admitted_child
        );
        if let Some(ref original_requests) = requests {
            assert_eq!(&provider.creates, original_requests);
        } else {
            requests = Some(provider.creates.clone());
        }
    }
    assert_eq!(provider.creates.len(), 2);
}

#[test]
fn persisted_plan_recovers_original_proposal_audit_and_noncanonical_wire() {
    let plan = fixture();
    let (proposal, _) = packets(&plan);
    let mut audit = source::tests::audit(&plan, &proposal);
    audit.disposition = AuditDisposition::Revise;
    let audit = serde_json::to_vec_pretty(&audit).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let run = start(plan.clone()).unwrap();
    store.save(&run).unwrap();
    let recovered = saved_plan(&store.get(&plan.key).unwrap().unwrap()).unwrap();
    assert_eq!(recovered, plan);
    assert_ne!(
        serde_json::to_string(&recovered.resources).unwrap(),
        serde_json::to_string(&plan.resources).unwrap()
    );
    let mut originals = Vec::new();
    for (stage, name, bytes) in [
        (Stage::Proposal, "whole-paper-proposal", &proposal),
        (Stage::Audit, "whole-paper-audit", &audit),
    ] {
        let producer = (stage == Stage::Audit).then_some(proposal.as_slice());
        let mut op = source::operation(
            &plan,
            stage,
            producer,
            "local-codex",
            "local",
            provider::ORIGIN,
        )
        .unwrap();
        let rebuilt = source::operation(
            &recovered,
            stage,
            producer,
            "local-codex",
            "local",
            provider::ORIGIN,
        )
        .unwrap();
        // Preserve the actual defect: equal Plan values re-encode their nested
        // Value maps differently, making the old exact request check fail.
        assert_eq!(op["identity"], rebuilt["identity"]);
        assert_ne!(op["request"], rebuilt["request"]);
        assert!(same_paper_request(&op["request"], &rebuilt["request"]).unwrap());
        let mut changed = op["request"].clone();
        changed["initial_message"] = json!(format!(
            "{}\nChanged trailing instructions",
            s(&changed["initial_message"])
        ));
        assert!(!same_paper_request(&changed, &rebuilt["request"]).unwrap());
        if stage == Stage::Audit {
            let (prefix, tail) = s(&op["request"]["initial_message"])
                .rsplit_once("\n\nComplete host packet:\n")
                .unwrap();
            let mut stream = serde_json::Deserializer::from_str(tail).into_iter::<Value>();
            let mut packet = stream.next().unwrap().unwrap();
            let suffix = &tail[stream.byte_offset()..];
            packet["proposal_original_utf8"] =
                json!(format!("{}\n", s(&packet["proposal_original_utf8"])));
            changed["initial_message"] = json!(format!(
                "{prefix}\n\nComplete host packet:\n{}{suffix}",
                serde_json::to_string(&packet).unwrap()
            ));
            assert!(!same_paper_request(&changed, &rebuilt["request"]).unwrap());
        }
        let wire = format!(
            " \n{}\n ",
            serde_json::to_string_pretty(&sorted(&op["request"])).unwrap()
        );
        assert_ne!(op["request_serialized"], wire);
        op["request_serialized"] = json!(wire);
        op["phase"] = json!("awaiting_review");
        op["output_saved"] = json!(true);
        op["output_sha256"] = json!(sha(bytes));
        op["output_digest"] = op["output_sha256"].clone();
        op["cleanup_complete"] = json!(true);
        op["opaque_original_receipt"] = json!({"fixture":["original",1]});
        op["local_receipt"] = json!({"fixture":"original-local-receipt"});
        let path = output_path(&op, name);
        store.preserve(&op, &path, bytes).unwrap();
        let job_path = temp.path().join(format!("jobs/{}.json", s(&op["key"])));
        let job_bytes = fs::read(&job_path).unwrap();
        originals.push((op, path, bytes.to_vec(), job_path, job_bytes));
    }
    drop(store);
    let local = Execution {
        backend: "local-codex",
        workspace: "local",
        work: temp.path(),
        capacity: None,
        lanes: None,
    };
    for _ in 0..2 {
        let mut store = Rehearsal::open(temp.path()).unwrap();
        let mut run = store.get(&plan.key).unwrap().unwrap();
        assert_eq!(
            advance_with_planner(&mut run, &mut store, None, &local, |_| {
                panic!("a retained revise audit cannot start a candidate")
            })
            .unwrap()
            .state,
            Phase::RequiresSourceRevision
        );
        assert_eq!(run["proposal_sha256"], sha(&proposal));
        assert_eq!(run["handoff"]["audit_sha256"], sha(&audit));
        for (op, path, bytes, job_path, job_bytes) in &originals {
            let saved = store.get(s(&op["key"])).unwrap().unwrap();
            assert_eq!(saved, *op);
            assert_eq!(
                provider::request_bytes(&saved).unwrap(),
                s(&op["request_serialized"]).as_bytes()
            );
            assert_eq!(store.bytes(path).unwrap().unwrap(), *bytes);
            assert_eq!(fs::read(job_path).unwrap(), *job_bytes);
        }
    }
}

#[test]
fn cli_resume_and_status_use_saved_full_source_and_original_operations_only() {
    let plan = fixture();
    let (proposal, _) = packets(&plan);
    let mut audit = source::tests::audit(&plan, &proposal);
    audit.disposition = AuditDisposition::Revise;
    let audit = serde_json::to_vec(&audit).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(&temp.path().join("checkpoints")).unwrap();
    let run = start(plan.clone()).unwrap();
    store.save(&run).unwrap();
    let mut originals: Vec<Vec<u8>> = Vec::new();
    for (stage, name, bytes) in [
        (Stage::Proposal, "whole-paper-proposal", proposal),
        (Stage::Audit, "whole-paper-audit", audit),
    ] {
        let producer_bytes = if stage == Stage::Audit {
            Some(originals[0].clone())
        } else {
            None
        };
        let mut op = source::operation(
            &plan,
            stage,
            producer_bytes.as_deref(),
            "local-codex",
            "local",
            provider::ORIGIN,
        )
        .unwrap();
        op["output_sha256"] = json!(sha(&bytes));
        op["phase"] = json!("awaiting_review");
        op["cleanup_complete"] = json!(true);
        op["opaque_original_receipt"] = json!({"fixture":true});
        store
            .preserve(&op, &output_path(&op, name), &bytes)
            .unwrap();
        originals.push(bytes);
    }
    let original_jobs = store.jobs().unwrap();
    drop(store);
    for action in ["status", "resume", "resume"] {
        crate::cli::execute(vec![
            "paper-pipeline".into(),
            action.into(),
            "--key".into(),
            plan.key.clone(),
            "--workspace".into(),
            temp.path().to_str().unwrap().into(),
            "--rehearsal".into(),
        ])
        .unwrap();
    }
    let mut store = Rehearsal::open(&temp.path().join("checkpoints")).unwrap();
    for original in original_jobs.iter().filter(|j| j["kind"] == OPERATION) {
        assert_eq!(store.get(s(&original["key"])).unwrap().unwrap(), *original);
    }
    assert_eq!(
        store.get(&plan.key).unwrap().unwrap()["phase"],
        "requires_source_revision"
    );
    assert_eq!(
        crate::common::capacity_phase(&store.get(&plan.key).unwrap().unwrap()),
        "published"
    );
}

#[test]
#[ignore = "requires retained whole-paper and child checkpoints plus caller-built native harness; no model or Lean calls"]
fn cli_resumes_retained_whole_paper_without_reauthoring() {
    let path = PathBuf::from(
        std::env::var_os("MATHESIS_WHOLE_PAPER_REHEARSAL_RUN")
            .expect("retained whole-paper checkpoint"),
    );
    let original = read(&path).unwrap();
    assert_eq!(original["kind"], KIND);
    assert_eq!(original["phase"], "awaiting_owner_admission");
    let temp = tempfile::tempdir().unwrap();
    crate::collection::copy_tree(
        path.parent().unwrap().parent().unwrap(),
        &temp.path().join("checkpoints"),
    )
    .unwrap();
    let mut store = Rehearsal::open(&temp.path().join("checkpoints")).unwrap();
    let operations: Vec<_> = store
        .jobs()
        .unwrap()
        .into_iter()
        .filter(|j| j["kind"] == OPERATION)
        .collect();
    drop(store);
    crate::cli::execute(vec![
        "paper-pipeline".into(),
        "resume".into(),
        "--key".into(),
        s(&original["key"]).into(),
        "--workspace".into(),
        temp.path().to_str().unwrap().into(),
        "--rehearsal".into(),
    ])
    .unwrap();
    let mut store = Rehearsal::open(&temp.path().join("checkpoints")).unwrap();
    for op in operations {
        assert_eq!(store.get(s(&op["key"])).unwrap().unwrap(), op);
    }
    assert_eq!(
        store.get(s(&original["key"])).unwrap().unwrap()["phase"],
        "awaiting_owner_admission"
    );
}

#[test]
#[ignore = "requires a caller-selected complete real source checkout/input and native registry validator; read-only, no model/Lean calls"]
fn cli_plan_reads_selected_real_paper_and_installed_registry() {
    let input_path = PathBuf::from(
        std::env::var_os("MATHESIS_WHOLE_PAPER_INPUT")
            .expect("complete source-selection Input JSON"),
    );
    let repo = PathBuf::from(
        std::env::var_os("MATHESIS_WHOLE_PAPER_REPOSITORY").expect("real paper Git checkout"),
    );
    let input: Input = serde_json::from_value(read(&input_path).unwrap()).unwrap();
    let run = super::plan(&repo, &input).unwrap();
    let plan = saved_plan(&run).unwrap();
    assert_eq!(plan.sources.len(), input.members.len());
    assert_eq!(
        plan.existing_targets.len(),
        object(&plan.registry["targets"]).unwrap().len()
    );
    for source in &plan.sources {
        assert_eq!(sha(source.text.as_bytes()), source.member.sha256);
    }
    crate::cli::execute(vec![
        "paper-pipeline".into(),
        "plan".into(),
        "--input".into(),
        input_path.to_str().unwrap().into(),
        "--paper-repository".into(),
        repo.to_str().unwrap().into(),
    ])
    .unwrap();
    assert_eq!(run["phase"], "awaiting_preparation");
    assert!(run["handoff"].is_null());
}

#[test]
#[ignore = "caller-selected historical PRODUCT checkpoint roots, read-only replay; no model or audit creation"]
fn original_hanna_v1_products_remain_rejected_before_future_audit() {
    let roots: Vec<String> = serde_json::from_str(
        &std::env::var("MATHESIS_V1_HANNA_PRODUCT_ROOTS")
            .expect("JSON array of two original checkpoint roots"),
    )
    .unwrap();
    assert_eq!(roots.len(), 2);
    for (root, length, expected) in [
        (
            &roots[0],
            87790,
            "093cf7f4a02d1315fe08f38a48edafd771c108ad3a06dede8d3e2a1ecf4b01fd",
        ),
        (
            &roots[1],
            77416,
            "932fea04c5eecf6ee9cbfc7a2323ab975646d7fabea51fb0f760d24fe2da5212",
        ),
    ] {
        let root = Path::new(root);
        let plans: Vec<_> = std::fs::read_dir(root.join("whole-paper"))
            .unwrap()
            .map(|e| e.unwrap().path().join("plan.json"))
            .collect();
        assert_eq!(plans.len(), 1);
        let plan_bytes = std::fs::read(&plans[0]).unwrap();
        let plan: Plan = serde_json::from_slice(&plan_bytes).unwrap();
        assert_eq!(
            plan.resources["schema"],
            "mathesis.whole-paper-resources.v1"
        );
        source::validate_plan(&plan).unwrap();
        let key = source::operation_key(&plan, Stage::Proposal);
        let output_path = root
            .join("paper-sources")
            .join(&key)
            .join("whole-paper-proposal.json");
        let original = std::fs::read(&output_path).unwrap();
        assert_eq!(original.len(), length);
        assert_eq!(sha(&original), expected);
        let saved: Value = serde_json::from_slice(
            &std::fs::read(root.join("jobs").join(format!("{key}.json"))).unwrap(),
        )
        .unwrap();
        let rebuilt = source::operation(
            &plan,
            Stage::Proposal,
            None,
            s(&saved["execution_backend"]),
            s(&saved["request"]["workspace_id"]),
            s(&saved["cma_origin"]),
        )
        .unwrap();
        assert!(same_paper_request(&saved["request"], &rebuilt["request"]).unwrap());
        assert_eq!(
            provider::request_bytes(&saved).unwrap(),
            s(&saved["request_serialized"]).as_bytes()
        );
        assert!(source::validate_proposal(&plan, &original)
            .unwrap_err()
            .to_string()
            .contains("facet"));
        assert!(source::operation(
            &plan,
            Stage::Audit,
            Some(&original),
            "local-codex",
            "local",
            crate::provider::ORIGIN
        )
        .is_err());
        // Resume only copied PRODUCT JSON, never worker reasoning/log files.
        let mut run: Value = serde_json::from_slice(
            &fs::read(root.join("jobs").join(format!("{}.json", plan.key))).unwrap(),
        )
        .unwrap();
        let temp = tempfile::tempdir().unwrap();
        let mut store = Rehearsal::open(temp.path()).unwrap();
        store.save(&run).unwrap();
        store
            .preserve(
                &saved,
                &super::super::output_path(&saved, "whole-paper-proposal"),
                &original,
            )
            .unwrap();
        let before = fs::read(temp.path().join(format!("jobs/{key}.json"))).unwrap();
        let local = Execution {
            backend: "local-codex",
            workspace: "local",
            work: temp.path(),
            capacity: None,
            lanes: None,
        };
        for _ in 0..2 {
            let outcome = advance_with_planner(&mut run, &mut store, None, &local, |_| {
                panic!("rejected V1 cannot start children")
            })
            .unwrap();
            assert_eq!(outcome.state, Phase::NeedsRepair);
            assert!(s(&run["last_error"]["message"]).contains("facet"));
            assert!(store
                .get(&source::operation_key(&plan, Stage::Audit))
                .unwrap()
                .is_none());
            assert_eq!(
                fs::read(temp.path().join(format!("jobs/{key}.json"))).unwrap(),
                before
            );
            assert_eq!(
                store
                    .bytes(&super::super::output_path(&saved, "whole-paper-proposal"))
                    .unwrap()
                    .unwrap(),
                original
            );
        }
        assert_eq!(std::fs::read(output_path).unwrap(), original);
        assert_eq!(std::fs::read(&plans[0]).unwrap(), plan_bytes);
    }
}

#[test]
fn frozen_v1_child_context_is_byte_identical_and_v2_index_tampering_fails_recovery() {
    let frozen: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/whole-paper/v1-replay.json"
    ))
    .unwrap();
    let plan: Plan = serde_json::from_value(frozen["plan"].clone()).unwrap();
    let handoff = source::validate(
        &plan,
        s(&frozen["proposal_utf8"]).as_bytes(),
        s(&frozen["audit_utf8"]).as_bytes(),
    )
    .unwrap();
    let context = child_context(
        &plan,
        &handoff,
        &handoff.candidates[0],
        &evidence_path(&plan.key, "handoff"),
        &frozen["handoff_sha256"],
    )
    .unwrap();
    assert_eq!(sha(&packed(&context)), frozen["child_context_sha256"]);
    assert!(context.get("claimed_uses").is_none());

    let plan = fixture();
    let (proposal, audit) = packets(&plan);
    let handoff = source::validate(&plan, &proposal, &audit).unwrap();
    let canonical = serde_json::to_value(&handoff).unwrap();
    assert_eq!(handoff.schema, "mathesis.whole-paper-handoff.v2");
    let digest = json!(sha(&packed(&canonical)));
    let context = child_context(
        &plan,
        &handoff,
        &handoff.candidates[0],
        &evidence_path(&plan.key, "handoff"),
        &digest,
    )
    .unwrap();
    assert_eq!(context["claimed_uses"], canonical["claimed_uses"]);
    assert_eq!(context["claimed_uses"]["proposal_sha256"], sha(&proposal));
    assert_eq!(context["inventory"], canonical["inventory"]);
    for change in 0..4 {
        let mut damaged = canonical.clone();
        match change {
            0 => damaged["claimed_uses"]["entries"]["least-extension"]["statement"] = json!([]),
            1 => damaged["claimed_uses"]["proposal_sha256"] = json!("0".repeat(64)),
            2 => damaged["claimed_uses"]["schema"] = json!("mathesis.whole-paper-claimed-uses.v3"),
            _ => {
                damaged.as_object_mut().unwrap().remove("claimed_uses");
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let mut store = Rehearsal::open(temp.path()).unwrap();
        let mut run = start(plan.clone()).unwrap();
        run["handoff"] = damaged.clone();
        run["handoff_path"] = json!(evidence_path(&plan.key, "handoff"));
        run["handoff_sha256"] = json!(sha(&packed(&damaged)));
        store
            .preserve(&run, s(&run["handoff_path"]), &packed(&damaged))
            .unwrap();
        let mut provider = Replay::new(&plan, proposal.clone(), audit.clone());
        for _ in 0..2 {
            let result = advance_with_planner(
                &mut run,
                &mut store,
                Some(&mut provider),
                &execution(temp.path()),
                |_| panic!("tampered handoff cannot start a child"),
            )
            .unwrap();
            assert_eq!(result.state, Phase::NeedsRepair);
            assert!(s(&run["last_error"]["message"]).contains("saved whole-paper handoff differs"));
            assert_eq!(run["handoff"], damaged);
            assert_eq!(
                store.bytes(s(&run["handoff_path"])).unwrap().unwrap(),
                packed(&damaged)
            );
            assert!(run["children"].as_array().unwrap().is_empty());
        }
        assert_eq!(provider.creates.len(), 2);
    }
}

fn source_first_fixture() -> Plan {
    let original = fixture();
    let environment = original.registry["environment"].clone();
    let file = "fixture profile bytes";
    let context = source::SourcePreparation {
        pdf_reading: None,
        work: json!({"publication":"public","license":"CC-BY-4.0","work":"closure-fixture","current_version":1,"source":{"sha256":"f".repeat(64),"bytes":100}}),
        repository_id: 123,
        current_repository: original.input.repository.clone(),
        tree: "d".repeat(40),
        archive_format: "zip".into(),
        archive_members: original
            .input
            .members
            .iter()
            .map(|m| (m.path.clone(), m.clone()))
            .collect(),
        member_kinds: original
            .input
            .members
            .iter()
            .map(|m| (m.path.clone(), source::member_kind(&m.path).into()))
            .collect(),
        registry_original_utf8: None,
        prior_formalization: json!({"coverage":"unknown","published_index":[{"fixture":"reported existing intersection result"}]}),
        profile: json!({"schema":"mathesis.paper-preparation-profile.v1","profile":"mathlib","environment":environment,"files":{"lean-toolchain":file},"file_sha256":{"lean-toolchain":sha(file.as_bytes())}}),
    };
    source::source_first_plan(
        &original.input,
        &original
            .sources
            .iter()
            .map(|s| (s.member.path.clone(), s.text.as_bytes().to_vec()))
            .collect(),
        &BTreeMap::new(),
        context,
        &super::super::resources(),
    )
    .unwrap()
}

fn source_first_proposal(plan: &Plan) -> source::Decomposition {
    let mut proposal = source::tests::proposal(plan);
    for entry in &mut proposal.entries {
        entry.comparisons.clear();
        if entry.disposition == source::Disposition::ReuseExisting {
            entry.disposition = source::Disposition::KnownInSource;
        }
    }
    let relationships = proposal.entries.iter().filter(|entry|entry.role != source::Role::Definition && entry.id != "least-extension").map(|entry|(entry.id.clone(),source::EntryRelationship{relation:source::EntryRelation::Distinct,argument:"Fixture inventory reasoning covers the mathematical conclusion and assumptions.".into(),independent_use:"The least extension result has a separate use of canonical closure constraints.".into()})).collect();
    proposal.selection = Some(BTreeMap::from([(
        "least-extension".into(),
        source::Selection {
            priority: 1,
            reason: "Main result establishes the canonical least extension of a closure operator."
                .into(),
            relationships,
        },
    )]));
    proposal
}

#[test]
fn source_first_discovery_enters_same_durable_candidate_lane_without_an_owner_registry() {
    let plan = source_first_fixture();
    assert!(plan.registry.is_null());
    assert!(plan.existing_targets.is_empty());
    assert_eq!(
        plan.source_preparation
            .as_ref()
            .unwrap()
            .prior_formalization["coverage"],
        "unknown"
    );
    let proposal = source_first_proposal(&plan);
    let mut false_interface = proposal.clone();
    let candidate = false_interface
        .entries
        .iter_mut()
        .find(|entry| entry.id == "least-extension")
        .unwrap();
    candidate.disposition = source::Disposition::InterfaceLimit;
    candidate
        .gaps
        .push("Fixture claims a cross-member gap, but all dependencies share one source.".into());
    false_interface.selection.as_mut().unwrap().clear();
    assert!(source::validate_proposal(
        &plan,
        &packed(&serde_json::to_value(false_interface).unwrap())
    )
    .is_err());
    let mut equivalent = proposal.clone();
    equivalent
        .selection
        .as_mut()
        .unwrap()
        .get_mut("least-extension")
        .unwrap()
        .relationships
        .get_mut("intersection-result")
        .unwrap()
        .relation = source::EntryRelation::Equivalent;
    assert!(
        source::validate_proposal(&plan, &packed(&serde_json::to_value(equivalent).unwrap()))
            .is_err()
    );
    let mut incomplete_context = plan.clone();
    incomplete_context
        .source_preparation
        .as_mut()
        .unwrap()
        .archive_members
        .clear();
    assert!(source::validate_plan(&incomplete_context).is_err());
    let raw = packed(&serde_json::to_value(&proposal).unwrap());
    let mut audit = source::tests::audit(&plan, &raw);
    audit.selection_checks = Some(BTreeMap::from([(
        "least-extension".into(),
        "Separate fixture auditor checks the priority and related result assessments.".into(),
    )]));
    let audit = packed(&serde_json::to_value(&audit).unwrap());
    let handoff = source::validate(&plan, &raw, &audit).unwrap();
    assert_eq!(candidate_order(&handoff), vec!["least-extension"]);
    let mut provider = Replay::new(&plan, raw, audit);
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let result = advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("source-first preparation cannot invoke owner registry planning"),
    )
    .unwrap();
    assert_eq!(result.state, Phase::AwaitingPreparation);
    assert_eq!(provider.creates.len(), 3);
    let child = store.get(s(&run["active_child"])).unwrap().unwrap();
    assert!(child["registry"].is_null());
    assert!(child["candidate_registry"].is_null());
    assert_eq!(
        child["identity"]["source_preparation"]["plan_key"],
        plan.key
    );
    assert_eq!(
        child["preparation_profile"],
        plan.source_preparation.unwrap().profile
    );
    assert!(super::super::bundle(&child, None, b"{}").is_err());

    let producer_key = operation_key(&child, "proposal");
    provider
        .outputs
        .insert(producer_key.clone(), b"{}".to_vec());
    advance(
        &mut run,
        None,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
    )
    .unwrap();
    assert_eq!(run["phase"], "needs_repair");
    let mut rejected = store.get(s(&child["key"])).unwrap().unwrap();
    let original_producer = store.get(&producer_key).unwrap().unwrap();
    assert_eq!(original_producer["cleanup_complete"], true);
    let mut bad_receipt = original_producer.clone();
    bad_receipt["output_sha256"] = json!("changed");
    store.save(&bad_receipt).unwrap();
    let mut adapter = Some(&mut provider as &mut dyn Provider);
    assert!(super::super::reconcile::correct_target(
        &mut rejected,
        &mut store,
        &mut adapter,
        "collection"
    )
    .is_err());
    assert!(rejected["preparation_revision"].is_null());
    store.save(&original_producer).unwrap();
    assert!(!super::super::reconcile::correct_target(
        &mut rejected,
        &mut store,
        &mut adapter,
        "different-workspace"
    )
    .unwrap());
    assert!(super::super::reconcile::correct_target(
        &mut rejected,
        &mut store,
        &mut adapter,
        "collection"
    )
    .unwrap());
    assert!(!super::super::reconcile::correct_target(
        &mut rejected,
        &mut store,
        &mut adapter,
        "collection"
    )
    .unwrap());
    assert_eq!(provider.creates.len(), 3);
    let correction_key = rejected["preparation_revision"]["key"].clone();
    advance(
        &mut run,
        None,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
    )
    .unwrap();
    assert_eq!(provider.creates.len(), 4);
    assert_eq!(run["active_child"], correction_key);
    assert_eq!(
        run["children"][0]["original_outcome"]["state"],
        "needs_repair"
    );
    assert_eq!(
        store.get(&producer_key).unwrap().unwrap(),
        original_producer
    );
}

#[test]
fn source_first_awaits_current_public_edition_before_fresh_provider_intents() {
    use super::super::reconcile::{source_identity, Admissions};
    use crate::github::APP;
    use std::cell::Cell;

    struct LiveEdition<'a> {
        work: &'a Value,
        state: Cell<&'static str>,
        reads: Cell<usize>,
    }
    impl crate::doi::Fetch for LiveEdition<'_> {
        fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
            assert_eq!(
                url,
                format!("{APP}/api/v1/collected-papers/closure-fixture")
            );
            self.reads.set(self.reads.get() + 1);
            match self.state.get() {
                "withdrawn" => Err(Error::Http {
                    service: "fixture".into(),
                    method: "GET".into(),
                    path: url.into(),
                    status: 404,
                    code: None,
                    field: None,
                    diagnostic: String::new(),
                }),
                state => {
                    let mut detail = json!({"id":self.work["work"],"revision":"1",
                        "license":self.work["license"],"source":self.work["source"],
                        "authors":self.work["authors"],"title":self.work["title"]});
                    match state {
                        "private" => detail["source"] = Value::Null,
                        "new_version" => detail["revision"] = json!("2"),
                        "changed_archive" => detail["source"]["sha256"] = json!("7".repeat(64)),
                        "public" => {}
                        _ => panic!("unknown fixture live state"),
                    }
                    Ok(packed(&detail))
                }
            }
        }
    }

    let plan = source_first_fixture();
    let work = &plan.source_preparation.as_ref().unwrap().work;
    let public = LiveEdition {
        work,
        state: Cell::new("public"),
        reads: Cell::new(0),
    };
    let proposal = packed(&serde_json::to_value(source_first_proposal(&plan)).unwrap());
    let mut audit = source::tests::audit(&plan, &proposal);
    audit.selection_checks = Some(BTreeMap::from([(
        "least-extension".into(),
        "Independent fixture source reading checks the priority and dependencies.".into(),
    )]));
    let audit = packed(&serde_json::to_value(audit).unwrap());
    let mut provider = Replay::new(&plan, proposal, audit);
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    run["published_source"] = source_identity(work).unwrap();
    let proposal_key = source::operation_key(&plan, Stage::Proposal);
    let audit_key = source::operation_key(&plan, Stage::Audit);
    let mut execution = execution(temp.path());
    execution.capacity = Some(1);
    let tick = |run: &mut Value, store: &mut Rehearsal, provider: &mut Replay| {
        advance(
            run,
            None,
            &mut Admissions {
                store,
                public: &public,
                enabled: true,
            },
            Some(provider),
            &execution,
        )
        .unwrap()
    };
    public.state.set("new_version");
    tick(&mut run, &mut store, &mut provider);
    assert!(store.get(&proposal_key).unwrap().is_none());
    assert!(provider.creates.is_empty());

    public.state.set("public");
    let original_output = provider.outputs.remove(&proposal_key).unwrap();
    tick(&mut run, &mut store, &mut provider);
    assert_eq!(provider.creates.len(), 1);

    // The original lifecycle and its cleanup continue while its successor is
    // independently checked at the fresh paid admission boundary.
    provider
        .outputs
        .insert(proposal_key.clone(), original_output);
    for state in ["withdrawn", "private", "new_version", "changed_archive"] {
        public.state.set(state);
        tick(&mut run, &mut store, &mut provider);
        assert!(store.get(&audit_key).unwrap().is_none());
        assert_eq!(provider.creates.len(), 1);
        assert_eq!(
            store.get(&proposal_key).unwrap().unwrap()["cleanup_complete"],
            true
        );
    }

    public.state.set("public");
    let original_audit = provider.outputs.remove(&audit_key).unwrap();
    tick(&mut run, &mut store, &mut provider);
    assert_eq!(provider.creates.len(), 2);
    provider.outputs.insert(audit_key, original_audit);
    public.state.set("private");
    tick(&mut run, &mut store, &mut provider);
    let child = store.get(s(&run["active_child"])).unwrap().unwrap();
    let child_key = operation_key(&child, "proposal");
    assert!(store.get(&child_key).unwrap().is_none());
    assert_eq!(provider.creates.len(), 2);

    public.state.set("public");
    tick(&mut run, &mut store, &mut provider);
    assert_eq!(provider.creates.len(), 3);
    assert!(store.get(&child_key).unwrap().is_some());
    assert_eq!(public.reads.get(), 9);
}

/// A source-first plan whose audited inventory selects two independent
/// candidates (`least-extension` and `fixed-join`), with their raw packets.
fn two_candidate_source_first() -> (Plan, Vec<u8>, Vec<u8>) {
    let (shared, mut inventory) = source::tests::shared_conclusions(&super::super::resources());
    let environment = shared.registry["environment"].clone();
    let file = "fixture profile bytes";
    let context = source::SourcePreparation {
        pdf_reading: None,
        work: json!({"publication":"public","license":"CC-BY-4.0","work":"closure-fixture","current_version":1,"source":{"sha256":"f".repeat(64),"bytes":100}}),
        repository_id: 123,
        current_repository: shared.input.repository.clone(),
        tree: "d".repeat(40),
        archive_format: "zip".into(),
        archive_members: shared
            .input
            .members
            .iter()
            .map(|m| (m.path.clone(), m.clone()))
            .collect(),
        member_kinds: shared
            .input
            .members
            .iter()
            .map(|m| (m.path.clone(), source::member_kind(&m.path).into()))
            .collect(),
        registry_original_utf8: None,
        prior_formalization: json!({"coverage":"unknown","published_index":[]}),
        profile: json!({"schema":"mathesis.paper-preparation-profile.v1","profile":"mathlib","environment":environment,"files":{"lean-toolchain":file},"file_sha256":{"lean-toolchain":sha(file.as_bytes())}}),
    };
    let plan = source::source_first_plan(
        &shared.input,
        &shared
            .sources
            .iter()
            .map(|s| (s.member.path.clone(), s.text.as_bytes().to_vec()))
            .collect(),
        &BTreeMap::new(),
        context,
        &super::super::resources(),
    )
    .unwrap();
    inventory.plan_key = plan.key.clone();
    inventory.producer_operation = source::operation_key(&plan, Stage::Proposal);
    for entry in &mut inventory.entries {
        entry.comparisons.clear();
        if entry.disposition == source::Disposition::ReuseExisting {
            entry.disposition = source::Disposition::KnownInSource;
        }
    }
    let selected = ["least-extension", "fixed-join"];
    let selection = selected
        .iter()
        .enumerate()
        .map(|(rank, id)| {
            let relationships = inventory.entries.iter().filter(|e| e.role != source::Role::Definition && e.id != *id).map(|e| (e.id.clone(), source::EntryRelationship {
                relation: source::EntryRelation::Distinct,
                argument: "Fixture inventory reasoning covers the mathematical conclusion and assumptions.".into(),
                independent_use: "Each selected result has a separate use of canonical closure constraints.".into(),
            })).collect();
            (id.to_string(), source::Selection {
                priority: rank as u32 + 1,
                reason: "Selected fixture result with an independent use of closure constraints.".into(),
                relationships,
            })
        })
        .collect();
    inventory.selection = Some(selection);
    let proposal = packed(&serde_json::to_value(&inventory).unwrap());
    let mut audit = source::tests::audit(&plan, &proposal);
    audit.selection_checks = Some(
        selected
            .iter()
            .map(|id| {
                (
                    id.to_string(),
                    "Separate fixture auditor checks priority and related result assessments."
                        .into(),
                )
            })
            .collect(),
    );
    let audit = packed(&serde_json::to_value(&audit).unwrap());
    (plan, proposal, audit)
}

#[test]
fn independent_candidates_all_advance_in_one_run_and_the_first_unfinished_stays_active() {
    let (plan, proposal, audit) = two_candidate_source_first();
    let handoff = source::validate(&plan, &proposal, &audit).unwrap();
    assert_eq!(
        candidate_order(&handoff),
        vec!["least-extension", "fixed-join"]
    );
    let mut provider = Replay::new(&plan, proposal, audit);
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = start(plan.clone()).unwrap();
    let result = advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("source-first preparation cannot invoke owner registry planning"),
    )
    .unwrap();
    // Neither child's provider work is finished: the run reports the first.
    assert_eq!(result.state, Phase::AwaitingPreparation);
    assert_eq!(run["phase"], "awaiting_preparation");
    let children = run["children"].as_array().unwrap();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0]["entry_id"], "least-extension");
    assert_eq!(children[1]["entry_id"], "fixed-join");
    assert_eq!(run["active_child"], children[0]["key"]);
    assert_ne!(children[0]["key"], children[1]["key"]);
    // Both children were advanced (not only the first blocked one): the two
    // original full-source operations plus one producer operation per child.
    assert_eq!(provider.creates.len(), 4);
    for link in children {
        assert_eq!(link["outcome"]["state"], "awaiting_preparation");
        let child = store.get(s(&link["key"])).unwrap().unwrap();
        let producer = store.get(&operation_key(&child, "proposal")).unwrap();
        assert!(producer.is_some(), "child operation was admitted");
    }
    // A second advance reuses the same children and operations.
    advance_with_planner(
        &mut run,
        &mut store,
        Some(&mut provider),
        &execution(temp.path()),
        |_| panic!("existing children are never replanned"),
    )
    .unwrap();
    assert_eq!(run["children"].as_array().unwrap().len(), 2);
    assert_eq!(run["active_child"], run["children"][0]["key"]);
    assert_eq!(provider.creates.len(), 4);
}
