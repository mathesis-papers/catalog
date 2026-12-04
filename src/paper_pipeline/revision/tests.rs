use super::*;

const CORRECTION: &str = "Preserve the exact source and correct the selected conclusion.";

fn save_terminal(store: &mut Rehearsal, run: &Value, stage: &str, raw: &[u8]) -> Value {
    let mut op = operation(run, stage, "local-codex", "local", provider::ORIGIN).unwrap();
    let key = s(&op["key"]).to_owned();
    let events = b"{\"type\":\"thread.started\",\"thread_id\":\"synthetic-test-thread\"}\n{\"type\":\"turn.completed\"}\n";
    op["phase"] = json!("awaiting_review");
    op["output_saved"] = json!(true);
    op["output_sha256"] = json!(sha(raw));
    op["cleanup_complete"] = json!(true);
    op["local_started"] = json!(true);
    op["local_exit_code"] = json!(0);
    op["local_receipt"] = json!({"thread_id":"synthetic-test-thread","events_sha256":sha(events),"stderr_sha256":sha(b""),"model_requested":op["request"]["profile"]["model"],"reasoning_effort_requested":op["request"]["profile"]["reasoning_effort"]});
    store
        .preserve(&op, &format!("paper-sources/{key}/events.jsonl"), events)
        .unwrap();
    store
        .preserve(&op, &format!("paper-sources/{key}/stderr.log"), b"")
        .unwrap();
    store.preserve(&op, &output_path(&op, stage), raw).unwrap();
    op
}

fn rejected(store: &mut Rehearsal) -> (Value, Value) {
    let resource = resources();
    let source = "Synthetic transport fixture.";
    let identity = json!({"intake":{"source":{"sha256":sha(source.as_bytes())},"target_id":"fixture","repository":"fixture/paper"}});
    let mut run = json!({"kind":KIND,"schema":KIND,"key":sha(&packed(&identity)),"identity":identity,
        "phase":"awaiting_preparation","source_bytes":source,"registry":{"environment":{"fixture":true}},"resources":resource,"resources_sha256":sha(&packed(&resource))});
    let raw = b"{\"source\":\"wrong synthetic identity\"}";
    let op = save_terminal(store, &run, "proposal", raw);
    run["phase"] = json!("needs_repair");
    run["last_error"] =
        json!({"message":finalize_proposal(&run,raw).unwrap_err().to_string(),"uncertain":false});
    store.save(&run).unwrap();
    (run, op)
}

#[test]
fn explicit_selection_activation_idempotency_and_original_freeze() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let (parent, original_operation) = rejected(&mut store);
    let mut child = revise(&parent, CORRECTION, &mut store).unwrap();
    let linked = store.get(s(&parent["key"])).unwrap().unwrap();
    let mut expected_parent = parent.clone();
    expected_parent["preparation_revision"] = linked["preparation_revision"].clone();
    assert_eq!(linked, expected_parent);
    assert_eq!(revise(&linked, CORRECTION, &mut store).unwrap(), child);
    assert!(revise(&linked, "different correction", &mut store).is_err());
    assert_ne!(child["key"], parent["key"]);
    assert_eq!(child["identity"], parent["identity"]);
    assert_ne!(
        operation_key(&child, "proposal"),
        operation_key(&parent, "proposal")
    );
    assert_ne!(
        operation_key(&child, "audit"),
        operation_key(&parent, "audit")
    );
    assert_eq!(effective(linked.clone(), &mut store).unwrap(), linked);
    assert!(gate(&child, &mut store).is_err());
    assert!(activate(&mut child, &mut store, "cma", "local").is_err());
    activate(&mut child, &mut store, "local-codex", "local").unwrap();
    assert_eq!(effective(linked.clone(), &mut store).unwrap(), child);
    assert!(revise(&child, CORRECTION, &mut store).is_err());
    let mut changed = child.clone();
    changed["source_bytes"] = json!("tampered source");
    assert!(gate(&changed, &mut store).is_err());
    let mut missing_link = child.clone();
    missing_link.as_object_mut().unwrap().remove("revision");
    assert!(gate(&missing_link, &mut store).is_err());
    let execution = Execution {
        backend: "local-codex",
        workspace: "local",
        work: temp.path(),
        capacity: None,
        lanes: None,
    };
    let mut original = linked.clone();
    assert_eq!(
        advance(&mut original, &mut store, None, &execution)
            .unwrap()
            .state,
        Phase::NeedsRepair
    );
    assert_eq!(original, linked);
    assert_eq!(
        store.get(s(&original_operation["key"])).unwrap().unwrap(),
        original_operation
    );
    assert!(store
        .get(&operation_key(&child, "proposal"))
        .unwrap()
        .is_none());
    assert!(store
        .get(&operation_key(&child, "audit"))
        .unwrap()
        .is_none());
}

#[test]
fn rejects_uncertain_missing_tampered_and_owner_activity_and_recovers_unlinked_intent() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let (parent, op) = rejected(&mut store);
    for (field, value) in [
        ("phase", json!("provider_uncertain")),
        ("maintenance", json!({"state":"unknown"})),
        ("preparation_revision", Value::Null),
    ] {
        let mut changed = parent.clone();
        changed[field] = value;
        store.save(&changed).unwrap();
        assert!(revise(&changed, CORRECTION, &mut store).is_err());
    }
    store.save(&parent).unwrap();
    for (field, value) in [
        ("cleanup_complete", json!(false)),
        ("output_sha256", json!("changed")),
        ("local_receipt", Value::Null),
    ] {
        let mut changed = op.clone();
        changed[field] = value;
        store.save(&changed).unwrap();
        assert!(revise(&parent, CORRECTION, &mut store).is_err());
    }
    store.save(&op).unwrap();
    let child = planned(
        &parent,
        original_evidence(&parent, CORRECTION, &mut store).unwrap(),
    );
    store.create(&child).unwrap();
    let mut unlinked = child.clone();
    assert!(activate(&mut unlinked, &mut store, "local-codex", "local").is_err());
    assert_eq!(revise(&parent, CORRECTION, &mut store).unwrap(), child);
}

#[test]
#[ignore = "requires retained actual rejected proposal checkpoint and original receipts; no provider calls"]
fn retained_rejected_provider_bytes_are_replayable_without_reauthoring() {
    let path = PathBuf::from(std::env::var_os("MATHESIS_REJECTED_TARGET_CHECKPOINT").unwrap());
    let parent = read(&path).unwrap();
    let checkpoints = path.parent().unwrap().parent().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let copied = temp.path().join("checkpoints");
    crate::collection::copy_tree(checkpoints, &copied).unwrap();
    let mut store = Rehearsal::open(&copied).unwrap();
    let op = store
        .get(&operation_key(&parent, "proposal"))
        .unwrap()
        .unwrap();
    let raw = store.bytes(&output_path(&op, "proposal")).unwrap().unwrap();
    assert_eq!(sha(&raw), op["output_sha256"]);
    assert!(finalize_proposal(&parent, &raw).is_err());
    let child = revise(&parent, CORRECTION, &mut store).unwrap();
    assert_eq!(s(&child["revision"]["original_raw"]).as_bytes(), raw);
    assert_eq!(child["identity"], parent["identity"]);
    assert_eq!(store.get(s(&op["key"])).unwrap().unwrap(), op);
    assert!(store
        .get(&operation_key(&child, "proposal"))
        .unwrap()
        .is_none());
    let mut child = child;
    let whole_key = s(&parent["whole_paper"]["plan_key"]);
    let mut whole = store.get(whole_key).unwrap().unwrap();
    let original_whole = whole.clone();
    let prior = whole["children"].as_array().unwrap()[..2].to_vec();
    // A synthetic occupied admission slot prevents any paid call in this temp replay.
    store
        .save(&json!({"key":"f".repeat(64),"kind":OPERATION,"phase":"authoring"}))
        .unwrap();
    let execution = Execution {
        backend: "local-codex",
        workspace: "local",
        work: temp.path(),
        capacity: Some(1),
        lanes: None,
    };
    whole::advance(&mut whole, None, &mut store, None, &execution).unwrap();
    assert_eq!(whole["active_child"], parent["key"]);
    assert_eq!(
        &whole["children"].as_array().unwrap()[..2],
        prior.as_slice()
    );
    activate(&mut child, &mut store, "local-codex", "local").unwrap();
    whole::advance(&mut whole, None, &mut store, None, &execution).unwrap();
    assert_eq!(whole["active_child"], child["key"]);
    assert_eq!(
        &whole["children"].as_array().unwrap()[..2],
        prior.as_slice()
    );
    let link = &whole["children"][2];
    assert_eq!(link["key"], parent["key"]);
    assert_eq!(link["effective_key"], child["key"]);
    assert_eq!(link["original_outcome"]["state"], "needs_repair");
    let retained_original_outcome = link["original_outcome"].clone();
    let current_child = store.get(s(&child["key"])).unwrap().unwrap();
    whole::observe_child(&mut whole, &current_child, &mut store).unwrap();
    assert_eq!(
        whole["children"][2]["original_outcome"],
        retained_original_outcome
    );
    assert_eq!(whole["children"][2]["outcome"]["key"], child["key"]);
    assert_eq!(whole["plan"], original_whole["plan"]);
    assert!(store
        .get(&operation_key(&child, "proposal"))
        .unwrap()
        .is_none());
    assert!(store
        .get(&operation_key(&child, "audit"))
        .unwrap()
        .is_none());
    assert_eq!(read(&path).unwrap(), parent);
}

#[test]
#[ignore = "requires caller-built native harness and a retained valid target rehearsal used as synthetic audit-revise fixture"]
fn independently_rejected_audit_reuses_native_validator_and_preserves_both_raw_packets() {
    let path = PathBuf::from(std::env::var_os("MATHESIS_PAPER_REHEARSAL_RUN").unwrap());
    let original = read(&path).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = json!({"schema":KIND,"kind":KIND,"key":original["key"],"phase":"awaiting_preparation","identity":original["identity"],"source_bytes":original["source_bytes"],"registry":original["registry"],"resources":original["resources"],"resources_sha256":original["resources_sha256"]});
    if let Some(context) = original.get("whole_paper") {
        run["whole_paper"] = context.clone();
    }
    let raw = packed(&original["proposal"]);
    let producer = save_terminal(&mut store, &run, "proposal", &raw);
    run["proposal"] = finalize_proposal(&run, &raw).unwrap();
    run["producer_raw_sha256"] = json!(sha(&raw));
    run["proposal_sha256"] = json!(sha(&packed(&run["proposal"])));
    store
        .preserve(
            &run,
            &format!(
                "paper-sources/{}/finalized-proposal.json",
                producer["key"].as_str().unwrap()
            ),
            &packed(&run["proposal"]),
        )
        .unwrap();
    // This is an intentionally synthetic audit rejection for the native API replay.
    let mut audit = original["audit"].clone();
    audit["disposition"] = json!("revise");
    audit["clauses"][0]["verdict"] = json!("gap");
    audit["omitted_source_clauses"] =
        json!(["Synthetic source correspondence gap for correction test"]);
    let audit_raw = packed(&audit);
    let auditor = save_terminal(&mut store, &run, "audit", &audit_raw);
    run["audit"] = audit;
    run["audit_sha256"] = json!(sha(&audit_raw));
    let validation = validate_preparation(&run).unwrap();
    assert_eq!(
        validation["validation"]["state"],
        "requires_source_revision"
    );
    run["validation"] = validation["validation"].clone();
    run["candidate_registry"] = validation["registry"].clone();
    run["phase"] = json!("requires_source_revision");
    store.save(&run).unwrap();
    let mut child = revise(&run, CORRECTION, &mut store).unwrap();
    assert_eq!(
        s(&child["revision"]["original_audit"]["raw"]).as_bytes(),
        audit_raw
    );
    activate(&mut child, &mut store, "local-codex", "local").unwrap();
    assert_eq!(store.get(s(&producer["key"])).unwrap().unwrap(), producer);
    assert_eq!(store.get(s(&auditor["key"])).unwrap().unwrap(), auditor);
}

#[test]
#[ignore = "requires caller-built native harness and retained prepared source-first target bytes"]
fn source_first_mechanical_then_audit_correction_preserves_every_receipt() {
    let checkpoint =
        PathBuf::from(std::env::var_os("MATHESIS_PREPARED_SOURCE_FIRST_TARGET").unwrap());
    let accepted = read(&checkpoint).unwrap();
    assert!(independent(&accepted));
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut root = json!({"schema":KIND,"kind":KIND,"key":accepted["key"],"phase":"awaiting_preparation","identity":accepted["identity"],"source_bytes":accepted["source_bytes"],"registry":accepted["registry"],"resources":accepted["resources"],"resources_sha256":accepted["resources_sha256"],"whole_paper":accepted["whole_paper"],"preparation_profile":accepted["preparation_profile"]});
    let rejected = b"{}";
    let original = save_terminal(&mut store, &root, "proposal", rejected);
    root["phase"] = json!("needs_repair");
    root["last_error"] = json!({"message":finalize_proposal(&root,rejected).unwrap_err().to_string(),"uncertain":false});
    store.save(&root).unwrap();

    let mut mechanical = revise(&root, CORRECTION, &mut store).unwrap();
    activate(&mut mechanical, &mut store, "local-codex", "local").unwrap();
    let mut proposal = accepted["proposal"].clone();
    proposal["producer_operation"] = json!(operation_key(&mechanical, "proposal"));
    proposal["review_scope"]["preparer"] = proposal["producer_operation"].clone();
    proposal["review_scope"]["reviewer"] = json!(operation_key(&mechanical, "audit"));
    proposal["review_scope"]["correspondence"]["reviewer"] =
        proposal["review_scope"]["reviewer"].clone();
    let raw = packed(&proposal);
    let producer = save_terminal(&mut store, &mechanical, "proposal", &raw);
    mechanical["proposal"] = finalize_proposal(&mechanical, &raw).unwrap();
    mechanical["producer_raw_sha256"] = json!(sha(&raw));
    mechanical["proposal_sha256"] = json!(sha(&packed(&mechanical["proposal"])));
    store
        .preserve(
            &mechanical,
            &format!(
                "paper-sources/{}/finalized-proposal.json",
                s(&producer["key"])
            ),
            &packed(&mechanical["proposal"]),
        )
        .unwrap();
    let mut audit = accepted["audit"].clone();
    audit["reviewer_operation"] = json!(operation_key(&mechanical, "audit"));
    audit["proposal_digest"] = mechanical["proposal_sha256"].clone();
    audit["disposition"] = json!("revise");
    audit["clauses"][0]["verdict"] = json!("gap");
    audit["omitted_source_clauses"] = json!(["Synthetic source correspondence gap"]);
    let audit_raw = packed(&audit);
    let auditor = save_terminal(&mut store, &mechanical, "audit", &audit_raw);
    mechanical["audit"] = audit;
    mechanical["audit_sha256"] = json!(sha(&audit_raw));
    let validated = validate_preparation(&mechanical).unwrap();
    assert_eq!(validated["validation"]["state"], "requires_source_revision");
    mechanical["validation"] = validated["validation"].clone();
    mechanical["candidate_registry"] = validated["registry"].clone();
    mechanical["phase"] = json!("requires_source_revision");
    store.save(&mechanical).unwrap();

    let mut mathematical = revise(&mechanical, CORRECTION, &mut store).unwrap();
    let mechanical = store.get(s(&mechanical["key"])).unwrap().unwrap();
    let root = store.get(s(&root["key"])).unwrap().unwrap();
    assert_eq!(
        revise(&mechanical, CORRECTION, &mut store).unwrap(),
        mathematical
    );
    assert_eq!(effective(root.clone(), &mut store).unwrap(), mechanical);
    assert!(gate(&mathematical, &mut store).is_err());
    activate(&mut mathematical, &mut store, "local-codex", "local").unwrap();
    assert_eq!(
        history(root.clone(), &mut store).unwrap(),
        vec![root, mechanical, mathematical.clone()]
    );
    assert_eq!(
        s(&mathematical["revision"]["original_audit"]["raw"]).as_bytes(),
        audit_raw
    );
    mathematical["phase"] = json!("requires_source_revision");
    assert!(!can_correct(&mathematical));
    store.save(&mathematical).unwrap();
    assert!(revise(&mathematical, CORRECTION, &mut store).is_err());
    for op in [original, producer, auditor] {
        assert_eq!(store.get(s(&op["key"])).unwrap().unwrap(), op);
    }
}

#[test]
fn only_fixed_scope_wrapper_sdk_rejections_qualify_for_explicit_correction() {
    for wrapper in ["namespace", "section", "end"] {
        let message = format!("SDK preparation-check refused: mathesis-proof-harness: paper targets support the fixed Mathlib proposition language: forbidden construct: {wrapper}\n");
        assert!(scope_wrapper_rejection(&message));
        assert!(!scope_wrapper_rejection(&format!("{message}other error")));
    }
    for message in [
        "SDK preparation-check refused: mathesis-proof-harness: paper targets support the fixed Mathlib proposition language: forbidden construct: axiom\n",
        "native preflight unavailable",
        "forbidden construct: namespace",
    ] {
        assert!(!scope_wrapper_rejection(message));
    }
}

#[test]
#[ignore = "requires retained actual post-audit syntax refusal and caller-built pinned native harness; no provider calls"]
fn retained_post_audit_syntax_refusal_allows_one_explicit_revision() {
    let path = PathBuf::from(std::env::var_os("MATHESIS_POST_AUDIT_REJECTED_TARGET").unwrap());
    let original = read(&path).unwrap();
    let checkpoints = path.parent().unwrap().parent().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let copied = temp.path().join("checkpoints");
    crate::collection::copy_tree(checkpoints, &copied).unwrap();
    let mut store = Rehearsal::open(&copied).unwrap();
    assert!(post_audit_syntax_rejection(&original));
    assert_eq!(
        validate_preparation(&original).unwrap_err().to_string(),
        original["last_error"]["message"].as_str().unwrap()
    );
    let producer = store
        .get(&operation_key(&original, "proposal"))
        .unwrap()
        .unwrap();
    let auditor = store
        .get(&operation_key(&original, "audit"))
        .unwrap()
        .unwrap();
    let producer_path = output_path(&producer, "proposal");
    let audit_path = output_path(&auditor, "audit");
    let finalized_path = format!(
        "paper-sources/{}/finalized-proposal.json",
        s(&producer["key"])
    );
    let proposal_raw = store.bytes(&producer_path).unwrap().unwrap();
    let audit_raw = store.bytes(&audit_path).unwrap().unwrap();
    for artifact in [producer_path, audit_path, finalized_path] {
        let file = copied.join(artifact);
        let bytes = fs::read(&file).unwrap();
        let mut changed = bytes.clone();
        changed.push(b' ');
        fs::write(&file, changed).unwrap();
        assert!(revise(&original, CORRECTION, &mut store).is_err());
        fs::write(&file, bytes).unwrap();
    }
    for (field, value) in [
        ("phase", json!("provider_uncertain")),
        ("phase", json!("published")),
        ("maintenance", json!({"state":"unknown"})),
        ("owner_handoff", json!({"state":"unknown"})),
        ("owner_publication", json!({"state":"published"})),
        ("publication", json!({"state":"published"})),
        (
            "last_error",
            json!({"message":"unknown SDK error","uncertain":false}),
        ),
        (
            "last_error",
            json!({"message":original["last_error"]["message"],"uncertain":true}),
        ),
    ] {
        let mut changed = original.clone();
        changed[field] = value;
        store.save(&changed).unwrap();
        assert!(revise(&changed, CORRECTION, &mut store).is_err());
    }
    store.save(&original).unwrap();
    let whole_key = s(&original["whole_paper"]["plan_key"]);
    let whole = store.get(whole_key).unwrap().unwrap();
    let mut unlinked = whole.clone();
    unlinked["children"] = json!([]);
    store.save(&unlinked).unwrap();
    assert!(revise(&original, CORRECTION, &mut store).is_err());
    store.save(&whole).unwrap();
    let handoff_file = copied.join(s(&whole["handoff_path"]));
    let handoff = fs::read(&handoff_file).unwrap();
    let mut changed_handoff = handoff.clone();
    changed_handoff.push(b' ');
    fs::write(&handoff_file, changed_handoff).unwrap();
    assert!(revise(&original, CORRECTION, &mut store).is_err());
    fs::write(&handoff_file, handoff).unwrap();
    for operation in [&producer, &auditor] {
        for (field, value) in [
            ("cleanup_complete", json!(false)),
            ("local_receipt", Value::Null),
            ("phase", json!("authoring")),
        ] {
            let mut changed = operation.clone();
            changed[field] = value;
            store.save(&changed).unwrap();
            assert!(revise(&original, CORRECTION, &mut store).is_err());
        }
        store.save(operation).unwrap();
    }
    let mut child = revise(&original, CORRECTION, &mut store).unwrap();
    let linked = store.get(s(&original["key"])).unwrap().unwrap();
    let mut expected = original.clone();
    expected["preparation_revision"] = linked["preparation_revision"].clone();
    assert_eq!(linked, expected);
    assert_eq!(revise(&linked, CORRECTION, &mut store).unwrap(), child);
    assert!(revise(&linked, "another correction", &mut store).is_err());
    assert_eq!(child["identity"], original["identity"]);
    assert_eq!(child["resources"], original["resources"]);
    assert_eq!(
        child["revision"]["rejection"],
        original["last_error"]["message"]
    );
    assert_eq!(
        s(&child["revision"]["original_raw"]).as_bytes(),
        proposal_raw
    );
    assert_eq!(
        s(&child["revision"]["original_audit"]["raw"]).as_bytes(),
        audit_raw
    );
    assert_eq!(store.get(s(&producer["key"])).unwrap().unwrap(), producer);
    assert_eq!(store.get(s(&auditor["key"])).unwrap().unwrap(), auditor);
    assert!(gate(&child, &mut store).is_err());
    assert_eq!(effective(linked.clone(), &mut store).unwrap(), linked);
    activate(&mut child, &mut store, "local-codex", "local").unwrap();
    assert_eq!(effective(linked, &mut store).unwrap(), child);
    assert!(!can_correct(&child));
    assert!(store
        .get(&operation_key(&child, "proposal"))
        .unwrap()
        .is_none());
    assert!(store
        .get(&operation_key(&child, "audit"))
        .unwrap()
        .is_none());
    assert_eq!(read(&path).unwrap(), original);
}
