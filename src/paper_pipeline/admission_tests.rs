//! Shared last-slot schedules through the REAL Ledger and Api defaults,
//! including Git snapshot/blob reads, commit parents and non-force ref writes.
//! Only GitHub storage and paid-provider transport are fixtures. Capacity is
//! decided by the existing pinned SDK binary, never a copied test policy.
use super::*;
use crate::{curation, github::ledger_tests::Git, hosted};
use std::sync::{Arc, Mutex};

#[path = "transition_tests.rs"]
mod transition_tests;

#[derive(Default)]
struct Running {
    creates: Vec<(String, Vec<u8>, String)>,
    aliased: bool,
}
impl Provider for Running {
    fn facts(&mut self, _: &str, workspace: &str) -> Result<String> {
        Ok(if self.aliased {
            "same-sandbox".into()
        } else {
            format!("sandbox-{workspace}")
        })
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
        match (method, path) {
            ("POST", "/api/v1/agents") => {
                self.creates
                    .push((origin.into(), body.unwrap().to_vec(), key.unwrap().into()));
                Ok(Some(json!({"id":"fixture-lifecycle"})))
            }
            ("GET", "/api/v1/agent-lifecycle/fixture-lifecycle") => {
                Ok(Some(json!({"status":"pending"})))
            }
            _ => panic!("unexpected fixture provider {method} {path}"),
        }
    }
}

// Negative control: exactly the old split policy-enumeration/create sequence,
// retaining Q1's create-only behavior. All persistence still uses REAL Ledger.
struct Split<'a>(Ledger<'a>);
impl Checkpoints for Split<'_> {
    fn get(&mut self, key: &str) -> Result<Option<Value>> {
        self.0.get(key)
    }
    fn jobs(&mut self) -> Result<Vec<Value>> {
        self.0.jobs()
    }
    fn create(&mut self, state: &Value) -> Result<()> {
        self.0.create(state)
    }
    fn admit(&mut self, state: &Value, capacity: u64) -> Result<bool> {
        if admission(&self.0.jobs()?, capacity)? == 0 {
            return Ok(false);
        }
        self.0.create(state)?;
        Ok(true)
    }
    fn save(&mut self, state: &Value) -> Result<()> {
        self.0.save(state)
    }
    fn bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        self.0.get_bytes(path)
    }
    fn preserve(&mut self, state: &Value, path: &str, bytes: &[u8]) -> Result<()> {
        self.0
            .put(state, BTreeMap::from([(path.into(), bytes.into())]))
    }
}

fn initial(inflight: u64) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    for i in 0..inflight {
        let job = match i % 5 {
            0 => {
                json!({"schema":"mathesis.cma-content.v1","phase":"intent","request_serialized":"original opaque request"})
            }
            1 => {
                json!({"kind":OPERATION,"phase":"provisioning","lifecycle_id":"original-lifecycle"})
            }
            2 => {
                json!({"kind":OPERATION,"phase":"authoring","local_started":true,"local_receipt":{"opaque":[2,1]}})
            }
            3 => {
                json!({"schema":"mathesis.cma-content.v1","phase":"sources_ready","source_archive_sha256":"original archive"})
            }
            _ => {
                json!({"kind":curation::KIND,"phase":"awaiting_review","agent_id":"original-agent","cleanup_complete":false,"opaque":{"z":2,"a":1}})
            }
        };
        // Preserve original formatting/order as well as opaque values.
        files.insert(
            format!("jobs/old-{i:03}.json"),
            format!("\n{job}\n").into_bytes(),
        );
    }
    for (name, kind, phase) in [
        ("paper-run", KIND, "awaiting_preparation"),
        ("whole-run", whole::KIND, "awaiting_preparation"),
        ("history", "future-owner-job", "published"),
    ] {
        files.insert(
            format!("jobs/{name}.json"),
            packed(&json!({"kind":kind,"phase":phase,"opaque":[3,2,1]})),
        );
    }
    files.insert(
        "sources/original.bin".into(),
        b"Original immutable source\0\xff".to_vec(),
    );
    files
}
fn production_capacity() -> u64 {
    let config: Value = serde_json::from_str(include_str!("../../production.json")).unwrap();
    assert_eq!(config["authoring_concurrency"], 6);
    config["authoring_concurrency"].as_u64().unwrap()
}

fn scoped_job(key: &str, workspace: &str, phase: &str) -> Value {
    json!({"schema":"mathesis.cma-content.v1","key":key,"phase":phase,
        "cma_origin":provider::ORIGIN,"request":{"workspace_id":workspace},
        "request_serialized":"original opaque wire data","idempotency_key":"original-opaque-key"})
}

#[test]
fn isolated_workspace_admission_preserves_other_lane_and_unknown_reservations() {
    let capacity = production_capacity();
    for (known_workspace, unknown, admitted) in [
        ("external", capacity - 1, true),
        ("collection", capacity - 1, false),
        ("external", capacity, false),
    ] {
        let mut originals = initial(unknown);
        originals.insert(
            "jobs/known-original.json".into(),
            packed(&scoped_job("known-original", known_workspace, "authoring")),
        );
        let mut git = Git::new(&originals);
        let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
        let candidate = scoped_job("new-collection", "collection", "intent");
        assert_eq!(ledger.admit(&candidate, capacity).unwrap(), admitted);
        let after = git.objects.lock().unwrap().files();
        for (path, bytes) in &originals {
            assert_eq!(&after[path], bytes, "original reservation changed: {path}");
        }
        assert_eq!(after.contains_key("jobs/new-collection.json"), admitted);
    }
}

#[test]
fn same_workspace_material_and_source_jobs_share_capacity_across_origins() {
    let capacity = production_capacity();
    let mut originals = initial(0);
    for i in 0..capacity {
        let mut job = scoped_job(&format!("same-{i}"), "collection", "authoring");
        if i % 2 == 0 {
            job["kind"] = json!(OPERATION);
            job["execution_backend"] = json!("cma");
            job["cma_origin"] = json!(provider::LEGACY);
        }
        originals.insert(format!("jobs/same-{i}.json"), packed(&job));
    }
    let mut git = Git::new(&originals);
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    assert!(!ledger
        .admit(&scoped_job("candidate", "collection", "intent"), capacity)
        .unwrap());
    assert!(ledger
        .admit(&scoped_job("other-lane", "external", "intent"), capacity)
        .unwrap());
    let jobs = ledger.jobs().unwrap();
    let scope = AdmissionScope::new(provider::ORIGIN, "collection").unwrap();
    let status = admission_status(&jobs, capacity, &scope).unwrap();
    assert_eq!(status["slots"], 0);
    assert_eq!(status["in_flight"], capacity);
    assert_eq!(status["unscoped_reservations"], 0);
    assert_eq!(
        git.objects.lock().unwrap().files()["jobs/same-0.json"],
        originals["jobs/same-0.json"]
    );
}

#[test]
fn incomplete_or_conflicting_scopes_and_local_backends_keep_conservative_holds() {
    let mut jobs = Vec::new();
    for mutation in [
        "invalid-origin",
        "missing-workspace",
        "conflicting-workspace",
        "local",
        "future",
    ] {
        let mut job = scoped_job(mutation, "external", "intent");
        match mutation {
            "invalid-origin" => {
                job["cma_origin"] = json!("");
            }
            "missing-workspace" => {
                job["request"] = json!({});
            }
            "conflicting-workspace" => {
                job["execution_workspace"] = json!("collection");
            }
            "local" => {
                job["execution_backend"] = json!("local-codex");
            }
            _ => {
                job["execution_backend"] = json!("future-provider");
            }
        }
        jobs.push(job);
    }
    let original = jobs.clone();
    let scope = AdmissionScope::new(provider::ORIGIN, "collection").unwrap();
    let status = admission_status(&jobs, 5, &scope).unwrap();
    assert_eq!(status["slots"], 0);
    assert_eq!(status["unscoped_reservations"], 5);
    assert_eq!(jobs, original);
}

#[test]
fn legacy_provider_default_and_explicit_workspace_keep_unknown_outcomes_in_their_own_pool() {
    let mut original = scoped_job("legacy-unknown-create", "external", "intent");
    original.as_object_mut().unwrap().remove("cma_origin");
    let bytes = packed(&original);
    let scope = AdmissionScope::new(provider::ORIGIN, "collection").unwrap();
    assert_eq!(admission_scoped(&[original.clone()], 1, &scope).unwrap(), 1);
    let external = AdmissionScope::new(provider::ORIGIN, "external").unwrap();
    assert_eq!(
        admission_scoped(&[original.clone()], 1, &external).unwrap(),
        0
    );
    assert_eq!(provider::origin(&original), provider::LEGACY);
    assert_eq!(packed(&original), bytes);
}

#[test]
fn workspace_last_slot_race_keeps_the_conditional_git_fence() {
    let capacity = production_capacity();
    let mut originals = initial(capacity - 1);
    originals.insert(
        "jobs/other-lane.json".into(),
        packed(&scoped_job("other-lane", "external", "authoring")),
    );
    let mut b = Git::new(&originals);
    let mut a = b.peer();
    let first = scoped_job("first", "collection", "intent");
    b.at("PATCH", "/refs/heads/main", move || {
        assert!(Ledger::new(&mut a, "production-state")
            .unwrap()
            .admit(&first, capacity)
            .unwrap());
    });
    let mut ledger = Ledger::new(&mut b, "production-state").unwrap();
    let second = scoped_job("second", "collection", "intent");
    assert!(matches!(
        ledger.admit(&second, capacity),
        Err(Error::Conflict(_))
    ));
    assert!(!ledger.admit(&second, capacity).unwrap());
    let files = b.objects.lock().unwrap().files();
    assert!(files.contains_key("jobs/first.json"));
    assert!(!files.contains_key("jobs/second.json"));
    for (path, bytes) in originals {
        assert_eq!(files[&path], bytes);
    }
}

#[test]
fn configured_source_and_curation_lanes_reject_a_shared_physical_sandbox_before_create() {
    let config = json!({"execution_mode":"isolated"});
    let lanes = BTreeMap::from([
        ("collection".into(), "collection".into()),
        ("external".into(), "external".into()),
    ]);
    let mut git = Git::new(&initial(0));
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    let mut provider = Running {
        aliased: true,
        ..Default::default()
    };
    let mut run = run();
    assert!(ledger.get(s(&run["key"])).unwrap().is_none());
    ledger.save(&run).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let execution = Execution {
        backend: "cma",
        workspace: "collection",
        work: temp.path(),
        capacity: Some(production_capacity()),
        lanes: Some((&config, &lanes)),
    };
    let result = advance(&mut run, &mut ledger, Some(&mut provider), &execution).unwrap();
    assert_eq!(result.state, Phase::NeedsRepair);
    assert!(s(&run["last_error"]["message"]).contains("distinct sandboxes"));
    assert!(provider.creates.is_empty());
    let key = operation_key(&run, "proposal");
    assert_eq!(ledger.get(&key).unwrap().unwrap()["phase"], "intent");

    let records = [
        json!({"request":78,"source_digest":"a".repeat(64),"state":"preparing","request_kind":"formalization"}),
    ];
    curation::reconcile(
        &records,
        &mut ledger,
        &mut provider,
        "collection",
        production_capacity(),
        &"c".repeat(40),
        None,
        &crate::github::Http::new().unwrap(),
        Some((&config, &lanes)),
    )
    .unwrap();
    assert!(provider.creates.is_empty());
}

fn paper_stage(
    whole: bool,
    audit: bool,
    store: &mut dyn Checkpoints,
    provider: &mut dyn Provider,
    capacity: u64,
) -> Result<Option<Vec<u8>>> {
    let execution = Execution {
        backend: "cma",
        workspace: "collection",
        work: Path::new("unused-cma-fixture"),
        capacity: Some(capacity),
        lanes: None,
    };
    let mut provider = Some(provider);
    if whole {
        let plan = crate::whole_paper::tests::fixture();
        let proposal = packed(&serde_json::to_value(crate::whole_paper::tests::proposal(
            &plan,
        ))?);
        let stage = if audit {
            crate::whole_paper::Stage::Audit
        } else {
            crate::whole_paper::Stage::Proposal
        };
        stage_output_with(
            &crate::whole_paper::operation_key(&plan, stage),
            if audit {
                "whole-paper-audit"
            } else {
                "whole-paper-proposal"
            },
            &plan.resources["execution_policy"],
            &mut provider,
            store,
            &execution,
            |origin| {
                crate::whole_paper::operation(
                    &plan,
                    stage,
                    audit.then_some(proposal.as_slice()),
                    "cma",
                    "collection",
                    origin,
                )
            },
        )
    } else {
        let mut run = run();
        if audit {
            run["proposal"] = json!({"statement":"Synthetic original proposal"});
        }
        stage_output(
            &run,
            if audit { "audit" } else { "proposal" },
            "cma",
            "collection",
            &mut provider,
            store,
            execution.work,
            Some(capacity),
        )
    }
}

fn material(ledger: &mut Ledger<'_>, provider: &mut dyn Provider, capacity: u64) -> Result<bool> {
    let mut op = provider::intent(
        &json!({"schema":"mathesis.paper-production-envelope.v1","do_not_rereview":true,"publication_authorized":false,
            "identity":{"paper":{"id":"fixture-material","version":1,"repository":"mathesis-papers/fixture-material"},"template_commit":"a".repeat(40),"allow_request_registration":false}}),
        &"b".repeat(40),
        &"c".repeat(40),
        "collection",
        "collection",
        None,
        provider::ORIGIN,
    )?;
    if !ledger.admit(&op, capacity)? {
        return Ok(false);
    }
    hosted::reconcile_provider(
        provider,
        &mut op,
        &mut |s| ledger.save(s),
        &json!({"execution_mode":"isolated"}),
        &BTreeMap::from([
            ("collection".into(), "collection".into()),
            ("external".into(), "wks_external".into()),
        ]),
    )?;
    Ok(true)
}

#[test]
fn distinct_paper_keys_share_last_slot_at_real_ledger_boundary_and_old_split_fails() {
    for capacity in [2, production_capacity(), 9] {
        for whole in [false, true] {
            for audit in [false, true] {
                for old_split in [false, true] {
                    let originals = initial(capacity - 1);
                    let mut b = Git::new(&originals);
                    let mut a = b.peer();
                    let last = format!("jobs/old-{:03}.json", capacity - 2);
                    let shared = b.objects.clone();
                    // B has read its absent key and enumerated the five-job
                    // snapshot. A consumes the last slot before B finishes
                    // reading those immutable blobs. A is another ordinary
                    // paper stage with a distinct operation key.
                    b.at(
                        "GET",
                        &format!("/blobs/{}", blob_sha(&originals[&last])),
                        move || {
                            let mut provider = Running::default();
                            let mut ledger = Ledger::new(&mut a, "production-state").unwrap();
                            assert!(paper_stage(
                                !whole,
                                audit,
                                &mut ledger,
                                &mut provider,
                                capacity
                            )
                            .unwrap()
                            .is_none());
                            assert_eq!(provider.creates.len(), 1);
                        },
                    );
                    let mut provider = Running::default();
                    let mut ledger = Ledger::new(&mut b, "production-state").unwrap();
                    let result = if old_split {
                        paper_stage(whole, audit, &mut Split(ledger), &mut provider, capacity)
                    } else {
                        paper_stage(whole, audit, &mut ledger, &mut provider, capacity)
                    };
                    if old_split {
                        assert!(result.unwrap().is_none());
                        assert_eq!(
                            provider.creates.len(),
                            1,
                            "negative control must reproduce the extra paid start"
                        );
                    } else {
                        assert!(matches!(result, Err(Error::Conflict(_))), "{result:?}");
                        assert!(provider.creates.is_empty());
                    }
                    let objects = shared.lock().unwrap();
                    assert_eq!(objects.rejected_refs, usize::from(!old_split));
                    let files = objects.files();
                    for (path, bytes) in &originals {
                        assert_eq!(&files[path], bytes, "{path}");
                    }
                    let jobs = files
                        .iter()
                        .filter(|(p, _)| p.starts_with("jobs/"))
                        .map(|(_, b)| serde_json::from_slice(b).unwrap())
                        .collect::<Vec<_>>();
                    // Ask the actual SDK over the final authoritative snapshot.
                    assert_eq!(
                        admission(&jobs, capacity + 1).unwrap(),
                        u64::from(!old_split)
                    );
                }
            }
        }
    }
}

#[test]
fn competing_material_before_ref_write_prevents_paper_start() {
    let capacity = production_capacity();
    let originals = initial(capacity - 1);
    let mut b = Git::new(&originals);
    let mut a = b.peer();
    let shared = b.objects.clone();
    b.at("PATCH", "/refs/heads/main", move || {
        let mut provider = Running::default();
        assert!(material(
            &mut Ledger::new(&mut a, "production-state").unwrap(),
            &mut provider,
            capacity
        )
        .unwrap());
        assert_eq!(provider.creates.len(), 1);
    });
    let mut provider = Running::default();
    let mut ledger = Ledger::new(&mut b, "production-state").unwrap();
    assert!(matches!(
        paper_stage(false, false, &mut ledger, &mut provider, capacity),
        Err(Error::Conflict(_))
    ));
    assert!(provider.creates.is_empty());
    // A fresh ordinary retry observes full capacity and returns an honest wait.
    assert!(
        paper_stage(false, false, &mut ledger, &mut provider, capacity)
            .unwrap()
            .is_none()
    );
    assert!(provider.creates.is_empty());
    let files = shared.lock().unwrap().files();
    for (path, bytes) in originals {
        assert_eq!(files[&path], bytes);
    }
}

#[test]
fn identical_same_key_admissions_are_distinct_conditional_commits() {
    let mut b = Git::new(&initial(0));
    let mut a = b.peer();
    let key = operation_key(&run(), "proposal");
    let op = operation(&run(), "proposal", "cma", "collection", provider::ORIGIN).unwrap();
    let original = op.clone();
    b.at("PATCH", "/refs/heads/main", move || {
        // A commits the SAME intent at the SAME snapshot parent and stops
        // before any provider/checkpoint advance. A Git ref write to that
        // identical commit would otherwise count as a successful fast-forward.
        assert!(Ledger::new(&mut a, "production-state")
            .unwrap()
            .admit(&original, 2)
            .unwrap());
    });
    let mut provider = Running::default();
    let mut ledger = Ledger::new(&mut b, "production-state").unwrap();
    assert!(matches!(
        paper_stage(false, false, &mut ledger, &mut provider, 2),
        Err(Error::Conflict(_))
    ));
    assert!(provider.creates.is_empty());
    assert_eq!(ledger.get(&key).unwrap().unwrap(), op);
    assert_eq!(
        ledger
            .get_bytes(&format!("jobs/{key}.json"))
            .unwrap()
            .unwrap(),
        packed(&op)
    );
    for _ in 0..2 {
        assert!(paper_stage(false, false, &mut ledger, &mut provider, 2)
            .unwrap()
            .is_none());
    }
    assert_eq!(provider.creates.len(), 1);
    assert_eq!(provider.creates[0].1, provider::request_bytes(&op).unwrap());
}

#[test]
fn curation_uses_shared_admission_and_full_or_unknown_state_never_calls_provider() {
    let capacity = production_capacity();
    let mut originals = initial(capacity);
    let mut git = Git::new(&originals);
    let mut provider = Running::default();
    let records = [
        json!({"request":78,"source_digest":"a".repeat(64),"state":"preparing","request_kind":"formalization"}),
    ];
    curation::reconcile(
        &records,
        &mut Ledger::new(&mut git, "production-state").unwrap(),
        &mut provider,
        "collection",
        capacity,
        &"c".repeat(40),
        None,
        &crate::github::Http::new().unwrap(),
        None,
    )
    .unwrap();
    assert!(provider.creates.is_empty());
    assert_eq!(git.objects.lock().unwrap().files(), originals);

    originals.insert(
        "jobs/unknown.json".into(),
        b"{\"kind\":\"future-owner-job\",\"phase\":\"unrecognized\",\"opaque\":[1,2]}\n".to_vec(),
    );
    let mut git = Git::new(&originals);
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    assert!(paper_stage(true, false, &mut ledger, &mut provider, capacity).is_err());
    assert!(provider.creates.is_empty());
    assert_eq!(git.objects.lock().unwrap().files(), originals);
}

#[test]
fn curation_admission_conflicts_with_a_late_material_start() {
    let capacity = production_capacity();
    let originals = initial(capacity - 1);
    let mut b = Git::new(&originals);
    let mut a = b.peer();
    b.at("PATCH", "/refs/heads/main", move || {
        let mut provider = Running::default();
        assert!(material(
            &mut Ledger::new(&mut a, "production-state").unwrap(),
            &mut provider,
            capacity
        )
        .unwrap());
        assert_eq!(provider.creates.len(), 1);
    });
    let mut provider = Running::default();
    let records = [
        json!({"request":78,"source_digest":"a".repeat(64),"state":"preparing","request_kind":"formalization"}),
    ];
    let result = curation::reconcile(
        &records,
        &mut Ledger::new(&mut b, "production-state").unwrap(),
        &mut provider,
        "collection",
        capacity,
        &"c".repeat(40),
        None,
        &crate::github::Http::new().unwrap(),
        None,
    );
    assert!(matches!(result, Err(Error::Conflict(_))), "{result:?}");
    assert!(provider.creates.is_empty());
    for (path, bytes) in originals {
        assert_eq!(b.objects.lock().unwrap().files()[&path], bytes);
    }
}

#[test]
fn lost_admission_response_resumes_original_intent_and_repeat_does_not_launch_again() {
    let mut git = Git::new(&initial(0));
    git.lose_ref_response = true;
    let shared = git.objects.clone();
    let mut provider = Running::default();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    assert!(matches!(
        paper_stage(false, false, &mut ledger, &mut provider, 2),
        Err(Error::Uncertain(_))
    ));
    assert!(provider.creates.is_empty());
    let key = operation_key(&run(), "proposal");
    let original = ledger.get(&key).unwrap().unwrap();
    assert_eq!(original["phase"], "intent");
    for _ in 0..2 {
        assert!(paper_stage(false, false, &mut ledger, &mut provider, 2)
            .unwrap()
            .is_none());
    }
    assert_eq!(provider.creates.len(), 1);
    assert_eq!(
        provider.creates[0],
        (
            provider::origin(&original).into(),
            provider::request_bytes(&original).unwrap(),
            s(&original["idempotency_key"]).into()
        )
    );
    let saved: Value =
        serde_json::from_slice(&shared.lock().unwrap().files()[&format!("jobs/{key}.json")])
            .unwrap();
    for field in [
        "key",
        "identity",
        "request",
        "request_serialized",
        "idempotency_key",
        "cma_origin",
    ] {
        assert_eq!(saved[field], original[field]);
    }
}

#[test]
fn source_edition_reservation_uses_same_conditional_ref_parent_for_distinct_keys() {
    let mut losing = Git::new(&BTreeMap::new());
    let mut winning = losing.peer();
    let identity = json!({"work":"fixture","version":1,"source_archive_sha256":"a".repeat(64)});
    let winner = json!({"key":"b".repeat(64),"published_source":identity,"kind":whole::KIND});
    let loser = json!({"key":"c".repeat(64),"published_source":identity,"kind":whole::KIND});
    let winning_state = winner.clone();
    losing.at("PATCH", "/refs/heads/main", move || {
        let mut ledger = Ledger::new(&mut winning, "production-state").unwrap();
        assert!(ledger
            .reserve_source(&winning_state, &mut |original| Ok(original
                ["published_source"]
                == winning_state["published_source"]))
            .unwrap()
            .is_none());
    });
    let mut ledger = Ledger::new(&mut losing, "production-state").unwrap();
    assert!(matches!(
        ledger.reserve_source(&loser, &mut |original| Ok(
            original["published_source"] == identity
        )),
        Err(Error::Conflict(_))
    ));
    let retained = ledger
        .reserve_source(&loser, &mut |original| {
            Ok(original["published_source"] == identity)
        })
        .unwrap()
        .unwrap();
    assert_eq!(retained, winner);
    assert!(ledger.get(s(&loser["key"])).unwrap().is_none());
}
