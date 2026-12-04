use super::*;

#[test]
fn new_current_name_intake_keeps_origin_identity_and_recovers_original_provider_bytes() {
    use crate::paper_targets::location::RepositoryOrigin;
    let packet: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/paper-targets/repository-location.json"
    ))
    .unwrap();
    let registry: Value = serde_json::from_str(s(&packet["anchor_registry"])).unwrap();
    let origin_name = s(&registry["repository"]);
    let current = s(&packet["repository"]["full_name"]);
    let source = "Synthetic original manuscript bytes; no mathematical or proof credit.";
    let brief = json!({"definitions":"Fixture definitions","domains":"Fixture domains","quantifiers":"Fixture quantifiers",
        "assumptions":"Fixture assumptions","conclusions":"Fixture conclusion","boundaries":"Fixture boundaries",
        "nonvacuity":"Fixture nonvacuity","why_useful":"Fixture transport only"});
    let mut intake: Intake = serde_json::from_value(json!({"schema":"mathesis.paper-intake.v1",
        "repository":origin_name,"branch":"main","base_revision":packet["checked_revision"],"target_id":"new-target",
        "kind":"written-result","source":{"revision":"b".repeat(40),"path":"source.md","sha256":sha(source.as_bytes()),
        "locator":"Synthetic whole source","authors":["Fixture author"],"prior_credit":"Original fixture credit"},"brief":brief})).unwrap();
    let bytes = packed(&registry);
    let legacy = loaded_plan(&intake, source.into(), registry.clone(), &bytes).unwrap();
    assert!(crate::paper_targets::location::intake_origin(
        current,
        &registry,
        s(&packet["checked_revision"]),
        None
    )
    .is_err());
    assert_eq!(
        crate::paper_targets::location::intake_origin(
            origin_name,
            &registry,
            s(&packet["checked_revision"]),
            None
        )
        .unwrap()
        .origin(),
        origin_name
    );
    assert_eq!(
        loaded_plan_at_origin(
            &intake,
            source.into(),
            registry.clone(),
            &bytes,
            &RepositoryOrigin::strict(origin_name)
        )
        .unwrap(),
        legacy
    );
    let origin = RepositoryOrigin::captured(
        current,
        &registry,
        &packet["repository"],
        s(&packet["checked_revision"]),
        Some(s(&packet["merged_continuity"]).as_bytes()),
        &packet,
    )
    .unwrap();
    intake.repository = current.into();
    assert!(loaded_plan(&intake, source.into(), registry.clone(), &bytes).is_err());
    let migrated =
        loaded_plan_at_origin(&intake, source.into(), registry.clone(), &bytes, &origin).unwrap();
    assert_eq!(migrated, legacy);
    assert_eq!(intake.repository, current); // caller's input was not rewritten
    assert_eq!(migrated["registry"]["repository"], origin_name);
    assert_eq!(
        migrated["identity"]["intake"]["source"]["prior_credit"],
        "Original fixture credit"
    );
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut operation =
        super::operation(&legacy, "proposal", "cma", "collection", provider::ORIGIN).unwrap();
    let original_request = operation["request_serialized"].clone();
    let original_key = operation["key"].clone();
    let output = b"Original pre-rename provider handoff bytes\n";
    operation["phase"] = json!("awaiting_review");
    operation["output_saved"] = json!(true);
    operation["output_sha256"] = json!(sha(output));
    operation["cleanup_complete"] = json!(true);
    operation["original_receipt"] = json!({"agent_id":"original-agent","credit":"original-author"});
    store
        .preserve(&operation, &output_path(&operation, "proposal"), output)
        .unwrap();
    for _ in 0..2 {
        assert_eq!(
            stage_output(
                &migrated,
                "proposal",
                "cma",
                "collection",
                &mut None,
                &mut store,
                temp.path(),
                None
            )
            .unwrap()
            .unwrap(),
            output
        );
        let saved = store.get(s(&original_key)).unwrap().unwrap();
        assert_eq!(saved, operation);
        assert_eq!(saved["request_serialized"], original_request);
    }
    intake.repository = "foreign/copied-paper".into();
    assert!(loaded_plan_at_origin(&intake, source.into(), registry, &bytes, &origin).is_err());
}

#[path = "admission_tests.rs"]
mod admission_tests;
#[path = "intent_tests.rs"]
mod intent_tests;

#[cfg(unix)]
#[path = "local_environment_tests.rs"]
mod local_environment_tests;

#[cfg(unix)]
#[path = "lock_tests.rs"]
mod lock_tests;

fn run() -> Value {
    let resource = resources();
    let source="Synthetic rehearsal: for every natural number n, n + 0 = n. This fixture has no research credit.";
    let mut run = json!({"kind":KIND,"schema":KIND,"phase":"awaiting_preparation",
        "identity":{"intake":{"repository":"fixture/paper","branch":"main","base_revision":"b".repeat(40),
            "target_id":"add-zero","kind":"written-result","source":{"revision":"b".repeat(40),"path":"source.md",
                "sha256":sha(source.as_bytes()),"locator":"Whole synthetic statement","authors":["Synthetic author"],"prior_credit":"Transport rehearsal; no research credit"}}},
        "registry":{"environment":{"lean_toolchain":"leanprover/lean4:v4.35.0","mathlib_revision":"56a005855ea17e0b0958f73ec801ae140b0a1679"}},
        "source_bytes":source,"resources_sha256":sha(&packed(&resource)),"resources":resource});
    run["key"] = json!(sha(&packed(&run["identity"])));
    run
}

#[test]
fn both_providers_receive_the_same_owned_policy_source_and_profile() {
    let run = run();
    let local = operation(
        &run,
        "proposal",
        "local-codex",
        "collection",
        provider::ORIGIN,
    )
    .unwrap();
    let hosted = operation(&run, "proposal", "cma", "collection", provider::ORIGIN).unwrap();
    assert_eq!(local["request"], hosted["request"]);
    assert_eq!(local["key"], hosted["key"]);
    assert_eq!(local["request"]["profile"]["model"], "gpt-6.2-sol");
    assert_eq!(local["request"]["profile"]["reasoning_effort"], "high");
    let prompt = s(&local["request"]["initial_message"]);
    assert!(prompt.contains(POLICY));
    assert!(prompt.contains(&sha(POLICY.as_bytes())));
    assert!(prompt.contains(s(&run["source_bytes"])));
    assert!(!prompt.contains("/Users/macstudio/"));
    assert_ne!(
        operation_key(&run, "proposal"),
        operation_key(&run, "audit")
    );
    let mut broken = run.clone();
    broken["resources"]["policy"] = json!("changed without pin");
    assert!(operation(&broken, "proposal", "cma", "collection", provider::ORIGIN).is_err());
}

#[test]
fn material_recovery_does_not_take_paper_or_unknown_saved_jobs() {
    let material = json!({"schema":"mathesis.cma-content.v1","phase":"intent","identity":{"paper":{"id":"legacy-work"}},"opaque":{"retain":true}});
    assert!(crate::hosted::owns_material_job(&material));
    for kind in [
        KIND,
        whole::KIND,
        OPERATION,
        "mathesis.target-preparation.v1",
        "future-owner-protocol",
    ] {
        let mut separate = material.clone();
        separate["kind"] = json!(kind);
        assert!(!crate::hosted::owns_material_job(&separate));
        assert_eq!(separate["opaque"], material["opaque"]);
    }
    assert!(!crate::hosted::owns_material_job(
        &json!({"schema":"future.saved.v2","phase":"intent"})
    ));
    assert!(!crate::hosted::owns_material_job(&run()));
}

struct Uncertain {
    calls: Vec<(String, String, Vec<u8>)>,
}
impl Provider for Uncertain {
    fn facts(&mut self, _: &str, _: &str) -> Result<String> {
        Ok("sandbox".into())
    }
    fn call(
        &mut self,
        _: &str,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        key: Option<&str>,
        _: bool,
    ) -> Result<Option<Value>> {
        assert_eq!(method, "POST");
        assert_eq!(path, "/api/v1/agents");
        self.calls
            .push((path.into(), key.unwrap().into(), body.unwrap().to_vec()));
        Err(Error::Uncertain("synthetic lost create receipt".into()))
    }
}
#[test]
fn uncertain_create_keeps_original_request_identity_and_unknown_jobs() {
    let root = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(root.path()).unwrap();
    let unknown = json!({"key":"f".repeat(64),"kind":"future-owner-job","phase":"unknown","opaque":{"keep":[1,2]}});
    store.save(&unknown).unwrap();
    let mut run = run();
    store.save(&run).unwrap();
    let mut provider = Uncertain { calls: Vec::new() };
    let execution = Execution {
        backend: "cma",
        workspace: "collection",
        work: root.path(),
        capacity: None,
        lanes: None,
    };
    assert_eq!(
        advance(&mut run, &mut store, Some(&mut provider), &execution)
            .unwrap()
            .state,
        Phase::ProviderUncertain
    );
    let original = store
        .get(&operation_key(&run, "proposal"))
        .unwrap()
        .unwrap();
    assert_eq!(original["phase"], "intent");
    drop(store);
    let mut store = Rehearsal::open(root.path()).unwrap();
    run = store.get(s(&run["key"])).unwrap().unwrap();
    assert_eq!(
        advance(&mut run, &mut store, Some(&mut provider), &execution)
            .unwrap()
            .state,
        Phase::ProviderUncertain
    );
    assert_eq!(provider.calls.len(), 2);
    assert_eq!(provider.calls[0], provider.calls[1]);
    assert_eq!(store.get(s(&unknown["key"])).unwrap().unwrap(), unknown);
    assert!(run["proposal"].is_null());
    assert_eq!(run["proof_credit"], Value::Null);
}

#[test]
fn local_crash_without_completed_output_never_spawns_a_replacement() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let run = run();
    let mut op = operation(&run, "proposal", "local-codex", "local", provider::ORIGIN).unwrap();
    op["phase"] = json!("authoring");
    op["local_started"] = json!(true);
    op["unknown_saved_field"] = json!({"preserve":true});
    store.save(&op).unwrap();
    assert!(matches!(
        local_codex(&mut op, &mut store, temp.path(), 1),
        Err(Error::Uncertain(_))
    ));
    assert_eq!(op["phase"], "authoring");
    assert!(op["local_pid"].is_null());
    assert_eq!(op["unknown_saved_field"]["preserve"], true);
}

#[test]
fn original_output_is_immutable_and_recovery_reads_it_without_provider_calls() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let run = run();
    let mut op = operation(&run, "proposal", "local-codex", "local", provider::ORIGIN).unwrap();
    let bytes = b"{this malformed original is evidence, not a reason for another paid operation}";
    op["output_sha256"] = json!(sha(bytes));
    op["phase"] = json!("awaiting_review");
    let path = output_path(&op, "proposal");
    store.preserve(&op, &path, bytes).unwrap();
    assert!(store.preserve(&op, &path, b"replacement").is_err());
    assert_eq!(
        stage_output(
            &run,
            "proposal",
            "local-codex",
            "local",
            &mut None,
            &mut store,
            temp.path(),
            None
        )
        .unwrap()
        .unwrap(),
        bytes
    );
    assert!(serde_json::from_slice::<Value>(bytes).is_err());
}

#[test]
fn per_target_outputs_recover_after_persistence_without_changing_original_wire() {
    for stage in ["proposal", "audit"] {
        for whole_paper_child in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let mut store = Rehearsal::open(temp.path()).unwrap();
            let mut run = run();
            if stage == "audit" {
                run["proposal"] =
                    json!({"statement":"Original synthetic statement", "unknown":{"z":1,"a":2}});
            }
            if whole_paper_child {
                run["whole_paper"] = json!({"plan_key":"e".repeat(64),"candidate":{"entry_id":"fixture","clauses":["second","first"]}});
            }
            let mut op = operation(&run, stage, "local-codex", "local", provider::ORIGIN).unwrap();
            let wire = format!(
                "\n{}\n",
                serde_json::to_string_pretty(&sorted(&op["request"])).unwrap()
            );
            assert_ne!(op["request_serialized"], wire);
            op["request_serialized"] = json!(wire);
            op["opaque_original_receipt"] = json!({"keep":[1,"original"]});
            op["local_receipt"] = json!({"fixture":"original-receipt"});
            op["phase"] = json!("awaiting_review");
            op["cleanup_complete"] = json!(true);
            let bytes = b"Original output bytes, even if malformed, must be returned verbatim.\n";
            op["output_saved"] = json!(true);
            op["output_sha256"] = json!(sha(bytes));
            let path = output_path(&op, stage);
            store.save(&run).unwrap();
            store.preserve(&op, &path, bytes).unwrap();
            drop(store);
            for _ in 0..2 {
                let mut store = Rehearsal::open(temp.path()).unwrap();
                let recovered = store.get(s(&run["key"])).unwrap().unwrap();
                let rebuilt =
                    operation(&recovered, stage, "local-codex", "local", provider::ORIGIN).unwrap();
                assert_eq!(op["identity"], rebuilt["identity"]);
                assert_ne!(op["request"], rebuilt["request"]);
                assert_eq!(
                    stage_output(
                        &recovered,
                        stage,
                        "local-codex",
                        "local",
                        &mut None,
                        &mut store,
                        temp.path(),
                        None
                    )
                    .unwrap()
                    .unwrap(),
                    bytes
                );
                let saved = store.get(s(&op["key"])).unwrap().unwrap();
                assert_eq!(saved, op);
                assert_eq!(
                    provider::request_bytes(&saved).unwrap(),
                    s(&op["request_serialized"]).as_bytes()
                );
                assert_eq!(store.bytes(&path).unwrap().unwrap(), bytes);
            }
        }
    }
}

fn change_host_packet(request: &mut Value, change: impl FnOnce(&mut Value)) {
    let (prefix, packet) = s(&request["initial_message"])
        .rsplit_once("\n\nComplete host packet:\n")
        .unwrap();
    let mut packet: Value = serde_json::from_str(packet).unwrap();
    change(&mut packet);
    request["initial_message"] = json!(format!(
        "{prefix}\n\nComplete host packet:\n{}",
        serde_json::to_string(&packet).unwrap()
    ));
}

#[test]
fn saved_request_semantic_changes_are_rejected_before_reading_retained_output() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let mut run = run();
    run["identity"]["intake"]["brief"] = json!({"conclusions":"Original exact conclusion"});
    run["identity"]["intake"]["source"]["authors"] = json!(["First author", "Second author"]);
    let original = operation(&run, "proposal", "local-codex", "local", provider::ORIGIN).unwrap();
    let mut changes = Vec::new();
    for pointer in [
        "/source_bytes",
        "/intake/brief/conclusions",
        "/intake/source/sha256",
        "/environment/lean_toolchain",
        "/resources/policy",
        "/resources/model",
        "/proposal_digest",
    ] {
        let mut changed = original.clone();
        change_host_packet(&mut changed["request"], |packet| {
            *packet.pointer_mut(pointer).unwrap() = json!("Changed semantic input");
        });
        changes.push(changed);
    }
    let mut changed = original.clone();
    change_host_packet(&mut changed["request"], |packet| {
        packet["intake"]["source"]["authors"]
            .as_array_mut()
            .unwrap()
            .reverse();
    });
    changes.push(changed);
    for pointer in [
        "/profile/model",
        "/profile/reasoning_effort",
        "/workspace_id",
        "/name",
    ] {
        let mut changed = original.clone();
        *changed["request"].pointer_mut(pointer).unwrap() = json!("Changed request field");
        changes.push(changed);
    }
    let mut changed = original.clone();
    changed["request"]["initial_message"] = json!(format!(
        "Changed instructions\n{}",
        s(&changed["request"]["initial_message"])
    ));
    changes.push(changed);
    let mut changed = original.clone();
    changed["execution_backend"] = json!("cma");
    changes.push(changed);
    let mut changed = original.clone();
    changed["idempotency_key"] = json!("replacement-operation");
    changes.push(changed);
    let mut changed = original.clone();
    changed["identity"]["input"]["target_id"] = json!("different-target");
    changes.push(changed);
    // Duplicate packet keys must not disappear into Value's last-key-wins map.
    let mut changed = original.clone();
    changed["request"]["initial_message"] = json!(s(&changed["request"]["initial_message"])
        .replacen(
            "Complete host packet:\n{",
            "Complete host packet:\n{\"source_bytes\":\"conflicting source\",",
            1
        ));
    changes.push(changed);
    for mut changed in changes {
        // Keep wire and parsed request consistent: rejection must check meaning,
        // not rely on a stale request_serialized field to detect these changes.
        changed["request_serialized"] =
            json!(serde_json::to_string_pretty(&changed["request"]).unwrap());
        changed["phase"] = json!("awaiting_review");
        changed["cleanup_complete"] = json!(true);
        let bytes = b"Original saved output";
        changed["output_sha256"] = json!(sha(bytes));
        store
            .preserve(&changed, &output_path(&changed, "proposal"), bytes)
            .unwrap();
        assert!(stage_output(
            &run,
            "proposal",
            "local-codex",
            "local",
            &mut None,
            &mut store,
            temp.path(),
            None
        )
        .is_err());
        assert_eq!(store.get(s(&changed["key"])).unwrap().unwrap(), changed);
    }
    let mut changed = original;
    changed["request_serialized"] = json!("{}");
    store.save(&changed).unwrap();
    assert!(stage_output(
        &run,
        "proposal",
        "local-codex",
        "local",
        &mut None,
        &mut store,
        temp.path(),
        None
    )
    .is_err());
    assert_eq!(store.get(s(&changed["key"])).unwrap().unwrap(), changed);
}

#[test]
fn compilation_or_model_ready_labels_cannot_produce_public_readiness() {
    let mut run = run();
    run["proposal"] = json!({"target":{"target_digest":"c".repeat(64)}});
    let row = json!({"identity":"fixture/paper/add-zero","source_blob_sha256":run["identity"]["intake"]["source"]["sha256"],
        "target_sha256":"c".repeat(64),"environment":run["registry"]["environment"],"state":"ready"});
    observe_feed(
        &mut run,
        &json!({"schema":"mathesis.paper-targets-index.v1","targets":[row]}),
    )
    .unwrap();
    assert_eq!(run["phase"], "awaiting_owner_admission");
    assert!(run["readback"].is_null());
    let mut row = run["publication"].clone();
    row["admission"]["owner_admission"] = json!({"actual_owner_merge":"fixture only"});
    row["state"] = json!("preparing");
    observe_feed(
        &mut run,
        &json!({"schema":"mathesis.paper-targets-index.v1","targets":[row]}),
    )
    .unwrap();
    assert_eq!(run["phase"], "awaiting_elaboration");
    let mut row = run["publication"].clone();
    row["source_blob_sha256"] = json!("0".repeat(64));
    observe_feed(
        &mut run,
        &json!({"schema":"mathesis.paper-targets-index.v1","targets":[row]}),
    )
    .unwrap();
    assert_eq!(run["phase"], "stale_source");
}

#[test]
fn referenced_location_feed_retains_the_selected_publication_packet() {
    let mut run = run();
    run["proposal"] = json!({"target":{"target_digest":"c".repeat(64)}});
    let location = json!({"continuity":{"origin_repository":"fixture/paper"},
        "repository":{"full_name":"fixture/new-paper"},"checked_revision":"a".repeat(40),
        "anchor_registry":"original registry bytes\n","head_registry":"original registry bytes\n"});
    let key = compact_digest(&location);
    let row = json!({"identity":"fixture/paper/add-zero","id":"add-zero",
        "repository_url":"https://github.com/fixture/new-paper","registry_revision":"a".repeat(40),
        "source_blob_sha256":run["identity"]["intake"]["source"]["sha256"],
        "target_sha256":"c".repeat(64),"environment":run["registry"]["environment"],"state":"ready",
        "repository_location_ref":key});
    let mut feed = json!({"schema":"mathesis.paper-targets-index.v2","targets":[row],"repository_locations":{}});
    feed["repository_locations"][&key] = location.clone();
    observe_feed(&mut run, &feed).unwrap();
    assert_eq!(run["phase"], "awaiting_owner_admission");
    assert_eq!(run["publication"]["repository_location"], location);
    assert!(run["publication"].get("repository_location_ref").is_none());
    assert!(run["readback"].is_null());
}

struct PublicReadback {
    feed: Value,
    snapshot: Value,
}
impl crate::doi::Fetch for PublicReadback {
    fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
        if url.ends_with("paper-targets-index.json") {
            Ok(packed(&self.feed))
        } else if url.ends_with("/api/v1/formalization-requests") {
            Ok(packed(&self.snapshot))
        } else {
            panic!("unexpected public read {url}")
        }
    }
}
#[test]
fn public_completion_needs_both_exact_feed_and_existing_api_readback() {
    let mut run = run();
    run["proposal"] = json!({"target":{"target_digest":"c".repeat(64)}});
    let row = json!({"identity":"fixture/paper/add-zero","source_blob_sha256":run["identity"]["intake"]["source"]["sha256"],
        "target_sha256":"c".repeat(64),"environment":run["registry"]["environment"],"state":"ready",
        "admission":{"owner_admission":{"fixture_only":true}},"elaboration":{"fixture_only":true},
        "source_sha256":"d".repeat(64),"registry_revision":"e".repeat(40),"registry_sha256":"f".repeat(64),"harness_revision":"b".repeat(40)});
    let mut public = PublicReadback {
        feed: json!({"schema":"mathesis.paper-targets-index.v1","targets":[row]}),
        snapshot: json!({"revision":1,"paper_targets":[]}),
    };
    assert!(readback(&mut run, &public).is_err());
    assert_eq!(run["phase"], "awaiting_discovery");
    public.snapshot["paper_targets"] = public.feed["targets"].clone();
    readback(&mut run, &public).unwrap();
    assert_eq!(run["phase"], "published");
    public.snapshot["paper_targets"][0]["registry_sha256"] = json!("0".repeat(64));
    assert!(readback(&mut run, &public).is_err());
    assert_eq!(run["phase"], "awaiting_discovery");
    public.feed["targets"] = json!([]);
    readback(&mut run, &public).unwrap();
    assert!(run["publication"].is_null());
    assert_eq!(run["phase"], "awaiting_discovery");
}

#[test]
fn paper_pool_readback_handles_large_unrelated_payloads_and_enforces_its_own_bound() {
    struct Pool {
        row: Value,
        padding: usize,
        duplicate: bool,
    }
    impl crate::doi::Fetch for Pool {
        fn fetch(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
            assert_eq!(
                url,
                format!("{}/api/v1/formalization-requests", crate::github::APP)
            );
            assert_eq!(cap, 64 * 1024 * 1024);
            let mut result = br#"{"revision":27,"requests":[{"proof_payload":""#.to_vec();
            result.resize(result.len() + self.padding, b'x');
            result.extend_from_slice(br#""}],"paper_targets":["#);
            result.extend_from_slice(&serde_json::to_vec(&self.row)?);
            if self.duplicate {
                result.push(b',');
                result.extend_from_slice(&serde_json::to_vec(&self.row)?);
            }
            result.extend_from_slice(b"]}");
            Ok(result)
        }
    }
    let row = json!({"identity":"fixture/paper/result","source_blob_sha256":"a".repeat(64),
        "source_sha256":"b".repeat(64),"target_sha256":"c".repeat(64),
        "registry_revision":"d".repeat(40),"registry_sha256":"e".repeat(64),
        "harness_revision":"f".repeat(40),"environment":{"lean_toolchain":"fixture"},"state":"ready"});
    let mut pool = Pool {
        row: row.clone(),
        padding: 33 * 1024 * 1024,
        duplicate: false,
    };
    let receipt = public_target_api_readback(&row, &pool).unwrap();
    assert_eq!(receipt["identity"], row["identity"]);
    assert_eq!(receipt["registry_revision"], row["registry_revision"]);
    assert_eq!(receipt["snapshot_revision"], 27);
    pool.padding = 0;
    pool.duplicate = true;
    let error = public_target_api_readback(&row, &pool).unwrap_err();
    assert!(
        matches!(error,Error::Invalid(reason) if reason=="public API target absent/duplicated; await existing feed importer")
    );
    pool.duplicate = false;
    for field in [
        "source_blob_sha256",
        "source_sha256",
        "target_sha256",
        "registry_revision",
        "registry_sha256",
        "harness_revision",
        "environment",
        "state",
    ] {
        pool.row[field] = json!("different");
        let error = public_target_api_readback(&row, &pool).unwrap_err();
        assert!(
            matches!(error,Error::Invalid(reason) if reason==format!("public API {field} differs from validated publication"))
        );
        pool.row[field] = row[field].clone();
    }
    pool.row["identity"] = json!("unrelated");
    assert!(public_target_api_readback(&row, &pool).is_err());
    pool.row = row.clone();
    // A mock transport returning more than the requested bound must still fail.
    pool.padding = 64 * 1024 * 1024;
    let error = public_target_api_readback(&row, &pool).unwrap_err();
    assert!(
        matches!(error,Error::Invalid(reason) if reason=="public API paper pool exceeds readback limit")
    );
}

#[test]
#[ignore = "reads the live public site and formalization pool; no writes"]
fn paper_pool_readback_current_public_target() {
    let http = crate::github::Http::new().unwrap();
    let document: Value = serde_json::from_slice(
        &http
            .get(
                &format!("{}/{}", crate::github::SITE, crate::paper_targets::FEED),
                crate::paper_targets::feed::MAX_BYTES,
            )
            .unwrap(),
    )
    .unwrap();
    let feed = crate::paper_targets::feed::Feed::new(&document).unwrap();
    let identity="mathesis-papers/10.5281-zenodo.24660920-ortega-and-pena-ancavil-s-hard-square-question-a-bipartite-block-obstruction/paper-4106eb654605fcae841b5485";
    let row = feed
        .target(identity)
        .unwrap()
        .expect("original public Ortega target");
    let receipt = public_target_readback(&row, &http).unwrap();
    assert_eq!(receipt["identity"], identity);
    assert_eq!(receipt["registry_revision"], row["registry_revision"]);
}

#[test]
fn missing_owner_admission_and_closed_maintenance_remain_gates() {
    let mut run = run();
    run["phase"] = json!("awaiting_owner_admission");
    run["audit"] = json!({"disposition":"supported"});
    assert!(bundle(&run, None, b"{}").is_err());
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let execution = Execution {
        backend: "local-codex",
        workspace: "local",
        work: temp.path(),
        capacity: None,
        lanes: None,
    };
    assert_eq!(
        advance(&mut run, &mut store, None, &execution)
            .unwrap()
            .state,
        Phase::AwaitingOwnerAdmission
    );
    assert!(store.jobs().unwrap().is_empty());
}

#[test]
#[ignore = "requires caller-built native harness; executes core policy, no Lean or provider calls"]
fn native_validator_rejects_live_packet_tampering() {
    // The same preflight invoked by production is exercised against preserved
    // output of the optional one-process-at-a-time product rehearsal.
    let path =
        std::env::var_os("MATHESIS_PAPER_REHEARSAL_RUN").expect("completed run checkpoint path");
    let run = read(Path::new(&path)).unwrap();
    let input = json!({"registry":run["registry"],"target_id":run["identity"]["intake"]["target_id"],
        "proposal":run["proposal"],"audit":run["audit"],"source":run["source_bytes"]});
    let valid = preparation("paper-validate", input.clone()).unwrap();
    assert_eq!(valid["admitted"], false);
    let mut weaker = input.clone();
    weaker["proposal"]["target"]["lean"] =
        json!("import Mathlib\ndef wishpool_target_prop : Prop := True\n");
    assert!(preparation("paper-validate", weaker).is_err());
    let mut drift = input.clone();
    drift["source"] = json!("changed original manuscript");
    assert!(preparation("paper-validate", drift).is_err());
    let mut missing = input;
    missing["audit"]["clauses"][0]["nonvacuity"] = json!("");
    assert!(preparation("paper-validate", missing).is_err());
}

#[test]
#[ignore = "requires caller-built native proof harness and retained live provider checkpoint; no model/Lean calls"]
fn cli_resumes_live_outputs_through_native_preflight_without_reauthoring() {
    let path = PathBuf::from(
        std::env::var_os("MATHESIS_PAPER_REHEARSAL_RUN").expect("live run checkpoint"),
    );
    let original = read(&path).unwrap();
    let checkpoints = path.parent().unwrap().parent().unwrap();
    let temporary = tempfile::tempdir().unwrap();
    crate::collection::copy_tree(checkpoints, &temporary.path().join("checkpoints")).unwrap();
    let operations: Vec<_> = ["proposal", "audit"]
        .into_iter()
        .map(|stage| {
            let key = operation_key(&original, stage);
            let path = temporary
                .path()
                .join(format!("checkpoints/jobs/{key}.json"));
            (path.clone(), fs::read(path).unwrap())
        })
        .collect();
    crate::cli::execute(vec![
        "paper-pipeline".into(),
        "resume".into(),
        "--key".into(),
        s(&original["key"]).into(),
        "--workspace".into(),
        temporary.path().to_str().unwrap().into(),
        "--provider".into(),
        "local-codex".into(),
        "--rehearsal".into(),
    ])
    .unwrap();
    let current = read(
        &temporary
            .path()
            .join(format!("checkpoints/jobs/{}.json", s(&original["key"]))),
    )
    .unwrap();
    assert_eq!(current["phase"], "awaiting_owner_admission");
    assert_eq!(
        current["validation"]["state"],
        "awaiting_pinned_elaboration_and_owner_review"
    );
    for (path, bytes) in operations {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    let registry = read(&temporary.path().join("owner-maintenance/lean/targets.json")).unwrap();
    let id = s(&original["identity"]["intake"]["target_id"]);
    assert_eq!(registry["targets"][id]["state"], "preparing");
    assert!(registry["targets"][id]["review"]["evidence"].is_null());
    assert_eq!(current["proof_credit"], false);
}
