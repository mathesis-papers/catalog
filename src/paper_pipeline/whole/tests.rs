//! Orchestration/transport fixtures. No mathematical admission, provider call,
//! Lean build or research credit is claimed by this suite.
use super::*;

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
