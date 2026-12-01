//! Shared last-slot schedules through the REAL Ledger and Api defaults,
//! including Git snapshot/blob reads, commit parents and non-force ref writes.
//! Only GitHub storage and paid-provider transport are fixtures. Capacity is
//! decided by the existing pinned SDK binary, never a copied test policy.
use super::*;
use crate::{curation, github::ORG, hosted};
use std::sync::{Arc, Mutex};

#[path = "transition_tests.rs"]
mod transition_tests;

#[derive(Default)]
struct Objects {
    head: String,
    blobs: BTreeMap<String, Vec<u8>>,
    trees: BTreeMap<String, BTreeMap<String, Value>>,
    commits: BTreeMap<String, Value>,
    rejected_refs: usize,
}
impl Objects {
    fn tree(&mut self, entries: BTreeMap<String, Value>) -> String {
        let id = blob_sha(&packed(&serde_json::to_value(&entries).unwrap()));
        self.trees.insert(id.clone(), entries);
        id
    }
    fn commit(&mut self, commit: Value) -> String {
        let id = blob_sha(&packed(&commit));
        self.commits.insert(id.clone(), commit);
        id
    }
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let tree = s(&self.commits[&self.head]["tree"]["sha"]);
        self.trees[tree]
            .iter()
            .map(|(path, row)| (path.clone(), self.blobs[s(&row["sha"])].clone()))
            .collect()
    }
}

type Hook = (String, String, Box<dyn FnOnce()>);
struct Git {
    objects: Arc<Mutex<Objects>>,
    hook: Option<Hook>,
    lose_ref_response: bool,
    // Negative control for ordinary saves before transition discrimination.
    // Restore the fixed message, not a colliding entropy source.
    legacy_save_message: bool,
}
impl Git {
    fn new(files: &BTreeMap<String, Vec<u8>>) -> Self {
        let mut objects = Objects::default();
        let mut entries = BTreeMap::new();
        for (path, bytes) in files {
            let id = blob_sha(bytes);
            objects.blobs.insert(id.clone(), bytes.clone());
            entries.insert(
                path.clone(),
                json!({"path":path,"type":"blob","mode":"100644","sha":id}),
            );
        }
        let tree = objects.tree(entries);
        objects.head = objects.commit(json!({"tree":{"sha":tree},"parents":[]}));
        Self {
            objects: Arc::new(Mutex::new(objects)),
            hook: None,
            lose_ref_response: false,
            legacy_save_message: false,
        }
    }
    fn peer(&self) -> Self {
        Self {
            objects: self.objects.clone(),
            hook: None,
            lose_ref_response: false,
            legacy_save_message: self.legacy_save_message,
        }
    }
    fn at(&mut self, method: &str, suffix: &str, hook: impl FnOnce() + 'static) {
        self.hook = Some((
            method.into(),
            format!("{}{suffix}", prefix()),
            Box::new(hook),
        ));
    }
}
fn prefix() -> String {
    format!("/repos/{ORG}/production-state/git")
}
impl Api for Git {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        _: bool,
    ) -> Result<Option<Value>> {
        // Invoke outside the mutex. Another ordinary Ledger invocation runs to
        // completion while this one still holds its own original Git snapshot.
        if self
            .hook
            .as_ref()
            .is_some_and(|(m, p, _)| method == m && path == p)
        {
            self.hook.take().unwrap().2();
        }
        if method == "GET" && path == format!("/repos/{ORG}/production-state") {
            return Ok(Some(json!({"private":true,"default_branch":"main"})));
        }
        let prefix = prefix();
        let suffix = path.strip_prefix(&prefix).expect("fixed ledger API");
        let mut objects = self.objects.lock().unwrap();
        let body = body.unwrap_or(&Value::Null);
        let result = match (method, suffix) {
            ("GET", "/ref/heads/main") => json!({"object":{"sha":objects.head}}),
            ("GET", p) if p.starts_with("/commits/") => objects.commits[&p[9..]].clone(),
            ("GET", p) if p.starts_with("/trees/") => {
                let id = p[7..].strip_suffix("?recursive=1").unwrap();
                json!({"truncated":false,"tree":objects.trees[id].values().collect::<Vec<_>>()})
            }
            ("GET", p) if p.starts_with("/blobs/") => {
                json!({"encoding":"base64","content":b64(&objects.blobs[&p[7..]])})
            }
            ("POST", "/blobs") => {
                assert_eq!(body["encoding"], "base64");
                let bytes = unb64(s(&body["content"]))?;
                let id = blob_sha(&bytes);
                objects.blobs.insert(id.clone(), bytes);
                json!({"sha":id})
            }
            ("POST", "/trees") => {
                let mut tree = objects.trees[s(&body["base_tree"])].clone();
                for row in arr(&body["tree"]) {
                    if row["sha"].is_null() {
                        tree.remove(s(&row["path"]));
                    } else {
                        tree.insert(s(&row["path"]).into(), row.clone());
                    }
                }
                json!({"sha":objects.tree(tree)})
            }
            ("POST", "/commits") => {
                // GitHub supplies timestamps at second precision. Holding
                // author/committer/time fixed makes identical Git inputs
                // deterministically coalesce, as in the ordinary race.
                let message = if self.legacy_save_message {
                    json!("Checkpoint exact-version material production")
                } else {
                    body["message"].clone()
                };
                let signature = json!({"name":"Fixture publisher","email":"fixture@example.invalid","date":"2026-12-01T00:00:00Z"});
                let commit = json!({"tree":{"sha":body["tree"]},"parents":body["parents"],"message":message,"author":signature,"committer":signature});
                json!({"sha":objects.commit(commit)})
            }
            ("PATCH", "/refs/heads/main") => {
                assert_eq!(body["force"], false);
                let target = s(&body["sha"]);
                // Model Git's fast-forward rule, not a stronger invented CAS.
                let mut ancestor = target.to_owned();
                while ancestor != objects.head {
                    let Some(parent) = objects.commits[&ancestor]["parents"][0].as_str() else {
                        objects.rejected_refs += 1;
                        return Err(Error::Conflict("fixture non-fast-forward ref".into()));
                    };
                    ancestor = parent.to_owned();
                }
                objects.head = target.into();
                if self.lose_ref_response {
                    self.lose_ref_response = false;
                    return Err(Error::Uncertain("fixture lost ledger ref response".into()));
                }
                json!({"object":{"sha":target}})
            }
            _ => panic!("unexpected fixture API {method} {path}"),
        };
        Ok(Some(result))
    }
}

#[derive(Default)]
struct Running {
    creates: Vec<(String, Vec<u8>, String)>,
}
impl Provider for Running {
    fn facts(&mut self, _: &str, workspace: &str) -> Result<String> {
        Ok(format!("sandbox-{workspace}"))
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
        "wks_collection",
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
            ("collection".into(), "wks_collection".into()),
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
