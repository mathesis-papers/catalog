//! Controlled ordinary-stage overlap against the production Ledger adapter.
//! Only Git storage and the Codex executable are fixtures; no remote/provider
//! request, mathematical admission or Lean execution occurs.
use super::*;
use crate::github::State;
use std::sync::{mpsc, Arc, Mutex};

#[derive(Default)]
struct Repository {
    files: BTreeMap<String, Vec<u8>>,
    blobs: BTreeMap<String, Vec<u8>>,
    commits: Vec<Value>,
}
#[derive(Clone, Default)]
struct Git(Arc<Mutex<Repository>>);
impl Api for Git {
    fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
        panic!("fixture must never make an external API request")
    }
    fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
        assert_eq!(name, "production-state");
        Ok(Some(json!({"private":true})))
    }
    fn state(&mut self, name: &str) -> Result<State> {
        assert_eq!(name, "production-state");
        let repo = self.0.lock().unwrap();
        Ok(State {
            branch: "main".into(),
            parent: format!("{:040x}", repo.commits.len()),
            tree: "a".repeat(40),
            entries: repo
                .files
                .iter()
                .map(|(path, bytes)| {
                    (
                        path.clone(),
                        json!({"path":path,"sha":blob_sha(bytes),"mode":"100644","type":"blob"}),
                    )
                })
                .collect(),
        })
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        Ok(self.0.lock().unwrap().blobs[s(&entry["sha"])].clone())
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
        let mut repo = self.0.lock().unwrap();
        let before = format!("{:040x}", repo.commits.len());
        ensure(
            state.unwrap().parent == before,
            "fixture non-force ref conflict",
        )?;
        for (path, bytes) in files {
            assert!(managed(path));
            repo.files.insert(path.clone(), bytes.clone());
            repo.blobs.insert(blob_sha(bytes), bytes.clone());
            if path.starts_with("jobs/") {
                repo.commits.push(serde_json::from_slice(bytes)?);
            }
        }
        Ok(json!({"before":before,"after":format!("{:040x}",repo.commits.len())}))
    }
}

// These hooks only schedule ordinary Checkpoints calls. Every storage read,
// create, save and artifact preservation delegates to the real Ledger.
struct Scheduled<'a> {
    ledger: Ledger<'a>,
    before_admit: Option<Box<dyn FnOnce() + 'a>>,
    after_started: Option<Box<dyn FnOnce(&Value) + 'a>>,
}
impl Checkpoints for Scheduled<'_> {
    fn get(&mut self, key: &str) -> Result<Option<Value>> {
        self.ledger.get(key)
    }
    fn jobs(&mut self) -> Result<Vec<Value>> {
        self.ledger.jobs()
    }
    fn create(&mut self, state: &Value) -> Result<()> {
        self.ledger.create(state)
    }
    fn admit(&mut self, state: &Value, capacity: u64) -> Result<bool> {
        if let Some(hook) = self.before_admit.take() {
            hook();
        }
        self.ledger.admit(state, capacity)
    }
    fn save(&mut self, state: &Value) -> Result<()> {
        self.ledger.save(state)?;
        if state["local_pid"].is_u64() {
            if let Some(hook) = self.after_started.take() {
                hook(state);
            }
        }
        Ok(())
    }
    fn bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        self.ledger.get_bytes(path)
    }
    fn preserve(&mut self, state: &Value, path: &str, bytes: &[u8]) -> Result<()> {
        self.ledger
            .put(state, BTreeMap::from([(path.into(), bytes.to_vec())]))
    }
}

fn target_run(audit: bool) -> Value {
    let mut run = run();
    if audit {
        run["proposal"] = json!({"statement":"Original fixture statement","opaque":[2,1]});
    }
    run
}
pub(crate) fn original_intent(whole: bool, audit: bool) -> Value {
    let mut op = if whole {
        let plan = crate::whole_paper::tests::fixture();
        let proposal =
            packed(&serde_json::to_value(crate::whole_paper::tests::proposal(&plan)).unwrap());
        crate::whole_paper::operation(
            &plan,
            if audit {
                crate::whole_paper::Stage::Audit
            } else {
                crate::whole_paper::Stage::Proposal
            },
            audit.then_some(proposal.as_slice()),
            "local-codex",
            "local",
            provider::LEGACY,
        )
        .unwrap()
    } else {
        operation(
            &target_run(audit),
            if audit { "audit" } else { "proposal" },
            "local-codex",
            "local",
            provider::LEGACY,
        )
        .unwrap()
    };
    // Original wire whitespace, origin and opaque fields must survive overlap.
    op["request_serialized"] = json!(format!(
        "\n{}\n",
        serde_json::to_string_pretty(&op["request"]).unwrap()
    ));
    op["opaque_original_receipt"] = json!({"provider":["original",{"z":2,"a":1}]});
    op["local_receipt"] = json!({"opaque":"original receipt retained verbatim"});
    op
}
pub(crate) fn ordinary_stage(
    whole: bool,
    audit: bool,
    store: &mut dyn Checkpoints,
    work: &Path,
    capacity: Option<u64>,
) -> Result<Option<Vec<u8>>> {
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
            &mut None,
            store,
            &Execution {
                backend: "local-codex",
                workspace: "local",
                work,
                capacity,
                lanes: None,
            },
            |origin| {
                crate::whole_paper::operation(
                    &plan,
                    stage,
                    audit.then_some(proposal.as_slice()),
                    "local-codex",
                    "local",
                    origin,
                )
            },
        )
    } else {
        stage_output(
            &target_run(audit),
            if audit { "audit" } else { "proposal" },
            "local-codex",
            "local",
            &mut None,
            store,
            work,
            capacity,
        )
    }
}

pub(crate) const OUTPUT: &[u8] = b"Original opaque output bytes.\n";
pub(crate) const EVENTS: &[u8] = b"{\"type\":\"thread.started\",\"thread_id\":\"original-thread\",\"opaque\":{\"z\":2,\"a\":1}}\n{\"type\":\"turn.completed\"}\n";
pub(crate) const ERRORS: &[u8] = b"Original opaque stderr.\n";

fn exercise(work: &Path) {
    for whole in [false, true] {
        for audit in [false, true] {
            let case = work.join(format!("{whole}-{audit}"));
            let original = original_intent(whole, audit);
            let key = s(&original["key"]).to_owned();
            let directory = case.join(&key);
            fs::create_dir_all(&directory).unwrap();
            assert!(Command::new("mkfifo")
                .arg(directory.join("ready"))
                .status()
                .unwrap()
                .success());
            let git = Git::default();
            let mut a = git.clone();
            let mut b = git.clone();
            let (go, wait_go) = mpsc::channel();
            let (started, wait_started) = mpsc::channel();
            let (release, wait_release) = mpsc::channel();
            let b_case = case.clone();
            let b_original = original.clone();
            let producer = std::thread::spawn(move || {
                wait_go.recv_timeout(Duration::from_secs(20)).unwrap();
                let mut ledger = Ledger::new(&mut b, "production-state").unwrap();
                assert!(ledger.get(s(&b_original["key"])).unwrap().is_none());
                ledger.create(&b_original).unwrap();
                let mut store = Scheduled {
                    ledger,
                    before_admit: None,
                    after_started: Some(Box::new(move |state| {
                        // The fake child has written the first output/events,
                        // but B has not yet persisted them as durable artifacts.
                        assert_eq!(
                            fs::read(b_case.join(s(&state["key"])).join("ready")).unwrap(),
                            b"ready\n"
                        );
                        started.send(state.clone()).unwrap();
                        wait_release.recv_timeout(Duration::from_secs(20)).unwrap();
                    })),
                };
                ordinary_stage(whole, audit, &mut store, &case, Some(6))
            });
            let mut snapshot = None;
            let mut store = Scheduled {
                ledger: Ledger::new(&mut a, "production-state").unwrap(),
                before_admit: Some(Box::new(|| {
                    go.send(()).unwrap();
                    snapshot = Some(wait_started.recv_timeout(Duration::from_secs(20)).unwrap());
                })),
                after_started: None,
            };
            // A reads absent. Only then may B create and launch, before A's
            // conditional admission snapshot with five spare slots.
            let result = ordinary_stage(
                whole,
                audit,
                &mut store,
                directory.parent().unwrap(),
                Some(6),
            );
            drop(store);
            let snapshot = snapshot.unwrap();
            let path = format!("jobs/{key}.json");
            let after_a = git.0.lock().unwrap().files[&path].clone();
            let local_after_a = ["response.json", "events.jsonl", "stderr.log", "launches"]
                .map(|name| fs::read(directory.join(name)).unwrap());
            // Always release/join B before assertions, including on regression.
            release.send(()).unwrap();
            let producer_result = producer.join().unwrap();
            assert_eq!(local_after_a[3], b"launch\n", "at most one provider launch");
            assert!(
                matches!(result, Err(Error::Invalid(ref message)) if message == "production checkpoint advanced under another operator"),
                "{result:?}"
            );
            assert_eq!(producer_result.unwrap().unwrap(), OUTPUT);
            assert_eq!(after_a, packed(&snapshot));
            assert_eq!(
                local_after_a,
                [
                    OUTPUT.to_vec(),
                    EVENTS.to_vec(),
                    ERRORS.to_vec(),
                    b"launch\n".to_vec()
                ]
            );
            assert_eq!(snapshot["local_started"], true);
            assert!(snapshot["local_pid"].as_u64().unwrap() > 0);
            assert_eq!(snapshot["phase"], "authoring");
            for field in [
                "request",
                "request_serialized",
                "identity",
                "key",
                "idempotency_key",
                "cma_origin",
                "opaque_original_receipt",
                "local_receipt",
            ] {
                assert_eq!(snapshot[field], original[field], "{field}");
            }
            let repository = git.0.lock().unwrap();
            assert_eq!(
                repository
                    .commits
                    .iter()
                    .filter(|op| op["phase"] == "intent")
                    .count(),
                1
            );
            let finished: Value = serde_json::from_slice(&repository.files[&path]).unwrap();
            for (field, value) in snapshot.as_object().unwrap() {
                if field != "phase" {
                    assert_eq!(&finished[field], value, "{field}");
                }
            }
            assert_eq!(
                repository.files[&output_path(
                    &finished,
                    if whole {
                        if audit {
                            "whole-paper-audit"
                        } else {
                            "whole-paper-proposal"
                        }
                    } else if audit {
                        "audit"
                    } else {
                        "proposal"
                    }
                )],
                OUTPUT
            );
            drop(repository);
            let mut recovery_api = git.clone();
            let mut recovery = Ledger::new(&mut recovery_api, "production-state").unwrap();
            for _ in 0..2 {
                assert_eq!(
                    ordinary_stage(
                        whole,
                        audit,
                        &mut recovery,
                        directory.parent().unwrap(),
                        Some(6)
                    )
                    .unwrap()
                    .unwrap(),
                    OUTPUT
                );
            }
            assert_eq!(git.0.lock().unwrap().files[&path], packed(&finished));
            assert_eq!(fs::read(directory.join("launches")).unwrap(), b"launch\n");
            assert_eq!(fs::read(directory.join("events.jsonl")).unwrap(), EVENTS);

            // The same ordinary path still creates, launches and recovers a
            // fresh operation when no competing invocation exists.
            let clean = work.join(format!("clean-{whole}-{audit}"));
            let mut api = Git::default();
            let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
            assert_eq!(
                ordinary_stage(whole, audit, &mut ledger, &clean, Some(6))
                    .unwrap()
                    .unwrap(),
                OUTPUT
            );
            assert_eq!(
                ordinary_stage(whole, audit, &mut ledger, &clean, Some(6))
                    .unwrap()
                    .unwrap(),
                OUTPUT
            );
            assert_eq!(
                fs::read(clean.join(&key).join("launches")).unwrap(),
                b"launch\n"
            );
            let saved = ledger.get(&key).unwrap().unwrap();
            assert_eq!(saved["local_receipt"]["thread_id"], "original-thread");
            assert_eq!(saved["local_receipt"]["events_sha256"], sha(EVENTS));
        }
    }
}

#[test]
fn ordinary_stage_capacity_scan_cannot_replace_started_intent() {
    const CHILD: &str = "MATHESIS_INTENT_INTERLEAVING_FIXTURE";
    if let Some(work) = std::env::var_os(CHILD) {
        exercise(Path::new(&work));
        return;
    }
    // PATH is changed only in a filtered test subprocess, so concurrent tests
    // cannot observe the fake executable and no real Codex can be launched.
    let temporary = tempfile::tempdir().unwrap();
    let bin = temporary.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let codex = bin.join("codex");
    fs::write(&codex, r#"#!/bin/sh
set -eu
while [ "$1" != '--output-last-message' ]; do shift; done
shift
output=$1
if [ -f launches ]; then
  printf 'replacement\n' > "$output"
  printf 'replacement events\n'
else
  printf 'Original opaque output bytes.\n' > "$output"
  printf '%s\n' '{"type":"thread.started","thread_id":"original-thread","opaque":{"z":2,"a":1}}' '{"type":"turn.completed"}'
fi
printf 'Original opaque stderr.\n' >&2
printf 'launch\n' >> launches
if [ -p ready ] && [ "$(wc -l < launches | tr -d ' ')" = 1 ]; then
  printf 'ready\n' > ready
fi
cat >/dev/null
"#).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "paper_pipeline::tests::intent_tests::ordinary_stage_capacity_scan_cannot_replace_started_intent", "--nocapture"])
        .env(CHILD, temporary.path().join("work"))
        .env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap()))
        .output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
