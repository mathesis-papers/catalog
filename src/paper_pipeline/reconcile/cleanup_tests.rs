//! Original-operation cleanup at the ordinary caller/Ledger boundary. These
//! fixtures make no public/provider calls and confer no mathematical admission.
use super::*;
use std::{cell::Cell, collections::VecDeque};

struct Cleanup {
    key: String,
    statuses: VecDeque<&'static str>,
    stops: usize,
    deletes: usize,
    reads: usize,
    fail_read: bool,
}
impl Cleanup {
    fn new(op: &Value, statuses: &[&'static str]) -> Self {
        Self {
            key: s(&op["key"]).into(),
            statuses: statuses.iter().copied().collect(),
            stops: 0,
            deletes: 0,
            reads: 0,
            fail_read: false,
        }
    }
}
impl Provider for Cleanup {
    fn new_operation_origin(&self) -> &str {
        panic!("saved cleanup must never construct a replacement intent")
    }
    fn facts(&mut self, _: &str, _: &str) -> Result<String> {
        panic!("saved cleanup must never probe fresh authoring capability")
    }
    fn file(&mut self, _: &Value, _: &str) -> Result<Vec<u8>> {
        panic!("original output is already saved")
    }
    fn call(
        &mut self,
        origin: &str,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        key: Option<&str>,
        missing: bool,
    ) -> Result<Option<Value>> {
        assert_eq!(origin, provider::LEGACY, "retain the original auth path");
        match (method, path) {
            ("GET", "/api/v1/agents/original-agent") => {
                assert!(body.is_none() && key.is_none() && missing);
                self.reads += 1;
                if std::mem::take(&mut self.fail_read) {
                    return Err(Error::Retryable("controlled cleanup read failure".into()));
                }
                Ok(Some(json!({"status":self.statuses.pop_front().unwrap()})))
            }
            ("POST", "/api/v1/agents/original-agent/stop") => {
                assert_eq!(body, Some(b"{}".as_slice()));
                assert_eq!(
                    key,
                    Some(format!("mathesis:paper-materials:stop:{}", self.key).as_str())
                );
                assert!(!missing);
                self.stops += 1;
                Ok(Some(json!({"status":"pending"})))
            }
            ("DELETE", "/api/v1/agents/original-agent") => {
                assert!(body.is_none() && missing);
                assert_eq!(
                    key,
                    Some(format!("mathesis:paper-materials:delete:{}", self.key).as_str())
                );
                self.deletes += 1;
                Ok(Some(json!({"id":"original-delete-receipt"})))
            }
            _ => panic!("no author/model/provider creation or replacement: {method} {path}"),
        }
    }
}

struct Public {
    row: Value,
    reads: Cell<usize>,
}
impl Public {
    fn new() -> Self {
        Self {
            row: json!({"identity":"fixture/paper/exact","state":"ready",
                "source_blob_sha256":"a".repeat(64),"target_sha256":"b".repeat(64),
                "environment":{"fixture":true},
                "admission":{"owner_admission":{"original":"owner-receipt"}},
                "elaboration":{"original":"pinned-elaboration-receipt"}}),
            reads: Cell::new(0),
        }
    }
    fn feed(&self) -> Value {
        json!({"schema":"mathesis.paper-targets-index.v1","targets":[self.row]})
    }
}
impl Fetch for Public {
    fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
        self.reads.set(self.reads.get() + 1);
        if url == format!("{}/{}", crate::github::SITE, crate::paper_targets::FEED) {
            Ok(packed(&self.feed()))
        } else {
            assert_eq!(
                url,
                format!("{}/api/v1/formalization-requests", crate::github::APP)
            );
            Ok(packed(&json!({"revision":1,"paper_targets":[self.row]})))
        }
    }
}

fn saved(whole: bool, phase: &str, stage: &str) -> (Facts, Value, Value, Vec<u8>) {
    let facts = Facts::new();
    let mut run = if whole {
        facts.plan.clone()
    } else {
        let resources = resources();
        json!({"key":"c".repeat(64),"kind":KIND,"schema":KIND,
            "identity":{"intake":{"repository":"fixture/paper","target_id":"exact",
                "source":{"sha256":"a".repeat(64)}}},
            "registry":{"environment":{"fixture":true}},
            "proposal":{"target":{"target_digest":"b".repeat(64)}},
            "source_bytes":"Original synthetic source; no mathematical acceptance.",
            "resources_sha256":sha(&packed(&resources)),"resources":resources})
    };
    if !whole {
        run["key"] = json!(sha(&packed(&run["identity"])));
    }
    run["phase"] = json!(phase);
    run["published_source"] = source_identity(&facts.candidate).unwrap();
    run["execution_backend"] = json!("cma");
    run["execution_workspace"] = json!("collection");
    let mut op = if whole {
        let plan = serde_json::from_value(run["plan"].clone()).unwrap();
        let proposal = packed(&serde_json::to_value(whole_paper::tests::proposal(&plan)).unwrap());
        whole_paper::operation(
            &plan,
            if stage == "proposal" {
                whole_paper::Stage::Proposal
            } else {
                whole_paper::Stage::Audit
            },
            (stage == "audit").then_some(proposal.as_slice()),
            "cma",
            "collection",
            provider::LEGACY,
        )
        .unwrap()
    } else {
        operation(&run, stage, "cma", "collection", provider::LEGACY).unwrap()
    };
    // Deliberately noncanonical original wire must survive unchanged.
    op["request_serialized"] = json!(format!(
        "\n{}\n",
        serde_json::to_string_pretty(&op["request"]).unwrap()
    ));
    provider::request_bytes(&op).unwrap();
    op["phase"] = json!("awaiting_review");
    op["agent_id"] = json!("original-agent");
    op["lifecycle_id"] = json!("original-lifecycle");
    op["sandbox"] = json!("original-sandbox");
    op["worktree_path"] = json!("/original/worktree");
    op["opaque_original_receipt"] = json!({"original":"receipt","credit":"original-author"});
    op["local_receipt"] = json!({"original":"retained-receipt"});
    let output = b"Original saved output bytes, including whitespace.\n\n".to_vec();
    op["output_saved"] = json!(true);
    op["output_sha256"] = json!(sha(&output));
    op["output_digest"] = op["output_sha256"].clone();
    (facts, run, op, output)
}

fn seed(git: &mut Git, run: &Value, op: &Value, output: &[u8]) {
    let mut ledger = Ledger::new(git, "production-state").unwrap();
    ledger.create(run).unwrap();
    ledger.create(op).unwrap();
    ledger
        .preserve(op, &output_path(op, s(&op["identity"]["stage"])), output)
        .unwrap();
}

fn ordinary(
    git: &mut Git,
    provider: Option<&mut dyn Provider>,
    facts: &mut Facts,
    public: &Public,
) -> Value {
    let temp = tempfile::tempdir().unwrap();
    let mut config = config();
    config["whole_paper"]["new_admissions"] = json!(false);
    // Recovery/owner observation needs neither fresh capacity config nor the
    // original producer workspace/source checkout to retry saved cleanup.
    config["authoring_concurrency"] = Value::Null;
    reconcile(
        git,
        provider,
        facts,
        &config,
        &Controls {
            apply: true,
            work: temp.path(),
            workspace: "",
            feed: &public.feed(),
        },
        public,
    )
    .unwrap()
}

fn retained(git: &mut Git, original: &Value, output: &[u8]) -> Value {
    let current = records(git)
        .into_iter()
        .find(|r| r["key"] == original["key"])
        .unwrap();
    let without_cleanup = |op: &Value| {
        Value::Object(
            object(op)
                .unwrap()
                .iter()
                .filter(|(k, _)| !k.starts_with("cleanup_"))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        )
    };
    assert_eq!(without_cleanup(&current), without_cleanup(original),
        "only the existing cleanup lifecycle may change; keep exact origin/identity/wire/output/receipts");
    assert_eq!(
        provider::request_bytes(&current).unwrap(),
        provider::request_bytes(original).unwrap()
    );
    assert_eq!(
        git.files[&output_path(original, s(&original["identity"]["stage"]))],
        output
    );
    current
}

fn report<'a>(result: &'a Value, key: &Value) -> &'a Value {
    arr(&result["originals"])
        .iter()
        .find(|r| &r["key"] == key)
        .unwrap()
}

#[test]
fn every_prepared_or_terminal_shortcut_retries_original_cleanup_and_releases_shared_capacity() {
    for (whole, phases) in [
        (
            true,
            vec!["candidate_intake_complete", "requires_source_revision"],
        ),
        (
            false,
            vec![
                "awaiting_owner_admission",
                "awaiting_elaboration",
                "awaiting_discovery",
                "published",
                "requires_source_revision",
            ],
        ),
    ] {
        for phase in phases {
            for stage in ["proposal", "audit"] {
                for stop_pending in [true, false] {
                    let (mut facts, run, op, output) = saved(whole, phase, stage);
                    let mut git = Git::default();
                    seed(&mut git, &run, &op, &output);
                    let public = Public::new();
                    let mut cleanup = Cleanup::new(
                        &op,
                        if stop_pending {
                            &["running", "stopping", "stopped", "deleted"]
                        } else {
                            &["stopped", "deleting", "deleted"]
                        },
                    );
                    let first = ordinary(&mut git, Some(&mut cleanup), &mut facts, &public);
                    assert_eq!(
                        report(&first, &run["key"])["status"],
                        "actionable_wait",
                        "{whole}/{phase}/{stage}"
                    );
                    assert!(s(&report(&first, &run["key"])["gap"]).contains("cleanup pending"));
                    let pending = retained(&mut git, &op, &output);
                    assert_ne!(pending["cleanup_complete"], true);
                    assert_eq!(admission(&records(&mut git), 1).unwrap(), 0);
                    let second = ordinary(&mut git, Some(&mut cleanup), &mut facts, &public);
                    assert_eq!(report(&second, &run["key"])["status"], "resumed_original");
                    let complete = retained(&mut git, &op, &output);
                    assert_eq!(complete["cleanup_complete"], true);
                    assert_eq!(complete["cleanup_receipt_id"], "original-delete-receipt");
                    for field in [
                        "cleanup_stop_key",
                        "cleanup_idempotency_key",
                        "cleanup_receipt_id",
                    ] {
                        if !pending[field].is_null() {
                            assert_eq!(complete[field], pending[field]);
                        }
                    }
                    assert_eq!(admission(&records(&mut git), 1).unwrap(), 1);
                    assert_eq!(
                        (cleanup.stops, cleanup.deletes),
                        (usize::from(stop_pending), 1)
                    );
                    let reads = cleanup.reads;
                    ordinary(&mut git, Some(&mut cleanup), &mut facts, &public);
                    assert_eq!(cleanup.reads, reads, "completed cleanup never repeats");
                    assert!(cleanup.statuses.is_empty());
                    assert_eq!(records(&mut git).len(), 2, "no replacement intent");
                    assert_eq!(facts.plans, 0);
                    assert!(
                        facts.resumed.is_empty(),
                        "no source/planner capability needed"
                    );
                    if !whole && phase.starts_with("awaiting_") {
                        let child = records(&mut git)
                            .into_iter()
                            .find(|r| r["kind"] == KIND)
                            .unwrap();
                        assert!(child["whole_paper"].is_null(), "standalone child");
                        assert_eq!(
                            child["phase"], "published",
                            "owner observation proceeds while cleanup is pending"
                        );
                        assert_eq!(child["publication"]["admission"], public.row["admission"]);
                        assert_eq!(public.reads.get(), 2, "actual controlled feed/API readback");
                    }
                }
            }
        }
    }
}

#[test]
fn missing_adapter_or_cleanup_error_is_honest_wait_and_still_observes_owner_publication() {
    for missing in [true, false] {
        let (mut facts, run, op, output) = saved(false, "awaiting_owner_admission", "audit");
        let mut git = Git::default();
        seed(&mut git, &run, &op, &output);
        let public = Public::new();
        let mut cleanup = Cleanup::new(&op, &["stopped", "deleted"]);
        cleanup.fail_read = !missing;
        let first = ordinary(
            &mut git,
            if missing { None } else { Some(&mut cleanup) },
            &mut facts,
            &public,
        );
        assert_eq!(report(&first, &run["key"])["status"], "actionable_wait");
        assert!(s(&report(&first, &run["key"])["gap"]).contains(if missing {
            "adapter/configuration unavailable"
        } else {
            "cleanup pending"
        }));
        let pending = retained(&mut git, &op, &output);
        if missing {
            assert_eq!(pending, op, "absence never fabricates cleanup evidence");
        } else {
            assert!(
                s(&pending["cleanup_error"]["message"]).contains("controlled cleanup read failure")
            );
        }
        assert_eq!(admission(&records(&mut git), 1).unwrap(), 0);
        let child = records(&mut git)
            .into_iter()
            .find(|r| r["kind"] == KIND)
            .unwrap();
        assert_eq!(child["phase"], "published");
        assert_eq!(
            child["publication"]["elaboration"],
            public.row["elaboration"]
        );
        assert_eq!(public.reads.get(), 2);
        let second = ordinary(&mut git, Some(&mut cleanup), &mut facts, &public);
        assert_eq!(report(&second, &run["key"])["status"], "resumed_original");
        assert_eq!(retained(&mut git, &op, &output)["cleanup_complete"], true);
        assert_eq!(admission(&records(&mut git), 1).unwrap(), 1);
        assert_eq!(records(&mut git).len(), 2);
        assert_eq!(facts.plans, 0);
        assert!(facts.resumed.is_empty());
    }
}
