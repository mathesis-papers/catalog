//! Saved-intent overlap through REAL Ledger and the default Api Git methods.
//! The Git fixture fixes commit signatures/timestamps; the negative control
//! restores the old save message, without replacing or colliding randomness.
use super::*;
use crate::paper_pipeline::tests::intent_tests::{
    ordinary_stage, original_intent, ERRORS, EVENTS, OUTPUT,
};
use std::sync::mpsc;

type Pause<'a> = Box<dyn FnOnce(&Value) + 'a>;
struct Scheduled<'a> {
    ledger: Ledger<'a>,
    launch: Option<Pause<'a>>,
    output: Option<Pause<'a>>,
}
impl Checkpoints for Scheduled<'_> {
    fn get(&mut self, key: &str) -> Result<Option<Value>> {
        self.ledger.get(key)
    }
    fn jobs(&mut self) -> Result<Vec<Value>> {
        self.ledger.jobs()
    }
    fn create(&mut self, _: &Value) -> Result<()> {
        panic!("saved-intent resume must not create a replacement")
    }
    fn admit(&mut self, _: &Value, _: u64) -> Result<bool> {
        panic!("saved-intent resume must bypass fresh admission")
    }
    fn save(&mut self, state: &Value) -> Result<()> {
        let result = self.ledger.save(state);
        if state["local_started"] == true && state["local_pid"].is_null() {
            if let Some(pause) = self.launch.take() {
                // Also pause on a conflict: let the winner produce its original
                // evidence before the loser returns from the launch boundary.
                pause(state);
            }
        }
        result
    }
    fn bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        self.ledger.get_bytes(path)
    }
    fn preserve(&mut self, state: &Value, path: &str, bytes: &[u8]) -> Result<()> {
        self.ledger
            .put(state, BTreeMap::from([(path.into(), bytes.into())]))?;
        if state["output_saved"] == true {
            if let Some(pause) = self.output.take() {
                // stage_output_with calls local_receipt immediately afterward.
                // No event/stderr artifact has yet been copied to the ledger.
                pause(state);
            }
        }
        Ok(())
    }
}

fn saved_resume_race(work: &Path, whole: bool, audit: bool, legacy: bool) {
    let mut original = original_intent(whole, audit);
    original.as_object_mut().unwrap().remove("local_receipt");
    let key = s(&original["key"]).to_owned();
    let checkpoint = format!("jobs/{key}.json");
    let raw = format!("\n{}\n", serde_json::to_string_pretty(&original).unwrap()).into_bytes();
    let mut originals = initial(0);
    originals.insert(checkpoint.clone(), raw.clone());
    // Include opaque uncertain/unknown state without invoking admission policy.
    originals.insert("jobs/uncertain.json".into(), b"\n{\"kind\":\"future-owner-job\",\"phase\":\"unknown\",\"request_serialized\":\"opaque original bytes\"}\n".to_vec());
    let mut loser_git = Git::new(&originals);
    loser_git.legacy_save_message = legacy;
    let objects = loser_git.objects.clone();
    let winner_objects = objects.clone();
    let authoring = Arc::new(Mutex::new(None));
    let winner_authoring = authoring.clone();
    let winner_work = work.to_owned();
    let (start, wait_start) = mpsc::channel();
    let (owned, wait_owned) = mpsc::channel();
    let (advance, wait_advance) = mpsc::channel();
    let (ready, wait_ready) = mpsc::channel();
    let (release, wait_release) = mpsc::channel();
    let winner = std::thread::spawn(move || {
        wait_start.recv_timeout(Duration::from_secs(20)).unwrap();
        let mut git = Git {
            objects: winner_objects,
            hook: None,
            lose_ref_response: false,
            legacy_save_message: legacy,
        };
        let mut store = Scheduled {
            ledger: Ledger::new(&mut git, "production-state").unwrap(),
            launch: Some(Box::new(move |state| {
                owned.send(state.clone()).unwrap();
                wait_advance.recv_timeout(Duration::from_secs(20)).unwrap();
            })),
            output: Some(Box::new(move |state| {
                ready.send(state.clone()).unwrap();
                wait_release.recv_timeout(Duration::from_secs(20)).unwrap();
            })),
        };
        ordinary_stage(whole, audit, &mut store, &winner_work, Some(6))
    });
    loser_git.at("PATCH", "/refs/heads/main", move || {
        // B already read the saved intent, built its authoring checkpoint/tree
        // and commit at the original parent. A now reads the SAME saved intent
        // and commits the identical checkpoint before B's ref update.
        start.send(()).unwrap();
        let state = wait_owned.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(state["local_pid"].is_null());
        assert_eq!(state["phase"], "authoring");
        *winner_authoring.lock().unwrap() = Some(state);
    });
    let mut snapshot = None;
    let mut loser = Scheduled {
        ledger: Ledger::new(&mut loser_git, "production-state").unwrap(),
        launch: Some(Box::new(|state| {
            assert_eq!(Some(state), authoring.lock().unwrap().as_ref());
            advance.send(()).unwrap();
            // Hold the loser after its ownership save, until the winner
            // has produced the original events and reached the output
            // preservation boundary. Keep the winner paused until the loser
            // returns, so no receipt logs can be copied before the old
            // behavior's destructive access has actually occurred.
            snapshot = Some(wait_ready.recv_timeout(Duration::from_secs(20)).unwrap());
            let files = objects.lock().unwrap().files();
            assert!(!files.contains_key(&format!("paper-sources/{key}/events.jsonl")));
            assert!(!files.contains_key(&format!("paper-sources/{key}/stderr.log")));
        })),
        output: None,
    };
    let lost = ordinary_stage(whole, audit, &mut loser, work, Some(6));
    drop(loser);
    let directory = work.join(&key);
    let local = ["response.json", "events.jsonl", "stderr.log", "prompts"]
        .map(|name| fs::read(directory.join(name)));
    // Release and join before assertions, including a failing negative control.
    release.send(()).unwrap();
    let won = winner.join().unwrap();
    let snapshot = snapshot.unwrap();
    let local = local.map(std::result::Result::unwrap);
    if legacy {
        assert!(
            matches!(lost, Err(Error::Invalid(ref e)) if e == "production checkpoint advanced under another operator"),
            "{lost:?}"
        );
    } else {
        assert!(matches!(lost, Err(Error::Conflict(_))), "{lost:?}");
    }
    assert_eq!(local[0], OUTPUT);
    assert_eq!(local[3], b"prompt\n", "only the winner receives a prompt");
    assert_eq!(snapshot["phase"], "awaiting_review");
    assert!(snapshot["local_pid"].as_u64().unwrap() > 0);
    for field in [
        "key",
        "identity",
        "request",
        "request_serialized",
        "idempotency_key",
        "cma_origin",
        "opaque_original_receipt",
    ] {
        assert_eq!(snapshot[field], original[field], "original {field}");
    }
    let stage = if whole {
        if audit {
            "whole-paper-audit"
        } else {
            "whole-paper-proposal"
        }
    } else if audit {
        "audit"
    } else {
        "proposal"
    };
    let files = objects.lock().unwrap().files();
    assert_eq!(objects.lock().unwrap().rejected_refs, usize::from(!legacy));
    assert_eq!(files[&output_path(&snapshot, stage)], OUTPUT);
    for (path, bytes) in &originals {
        if path != &checkpoint {
            assert_eq!(&files[path], bytes, "untouched {path}");
        }
    }
    assert_eq!(objects.lock().unwrap().blobs[&blob_sha(&raw)], raw);
    let mut recovery_git = loser_git.peer();
    let mut recovery = Ledger::new(&mut recovery_git, "production-state").unwrap();
    if legacy {
        assert!(
            local[1].is_empty(),
            "old equal-commit success truncates events"
        );
        assert!(
            local[2].is_empty(),
            "old equal-commit success truncates stderr"
        );
        assert!(
            matches!(won, Err(Error::Invalid(ref e)) if e == "local producer lacks an original completed thread receipt"),
            "{won:?}"
        );
        assert!(ordinary_stage(whole, audit, &mut recovery, work, Some(6)).is_err());
        assert!(!files.contains_key(&format!("paper-sources/{key}/events.jsonl")));
        assert!(!files.contains_key(&format!("paper-sources/{key}/stderr.log")));
    } else {
        assert_eq!(local[1], EVENTS, "loser must not truncate original events");
        assert_eq!(local[2], ERRORS, "loser must not truncate original stderr");
        assert_eq!(won.unwrap().unwrap(), OUTPUT);
        assert_eq!(files[&format!("paper-sources/{key}/events.jsonl")], EVENTS);
        assert_eq!(files[&format!("paper-sources/{key}/stderr.log")], ERRORS);
        let saved: Value = serde_json::from_slice(&files[&checkpoint]).unwrap();
        assert_eq!(saved["local_receipt"]["thread_id"], "original-thread");
        assert_eq!(saved["local_receipt"]["events_sha256"], sha(EVENTS));
        assert_eq!(saved["local_receipt"]["stderr_sha256"], sha(ERRORS));
        for _ in 0..2 {
            assert_eq!(
                ordinary_stage(whole, audit, &mut recovery, work, Some(6))
                    .unwrap()
                    .unwrap(),
                OUTPUT
            );
        }
        let head = objects.lock().unwrap().head.clone();
        recovery
            .put(
                &saved,
                BTreeMap::from([(format!("paper-sources/{key}/events.jsonl"), EVENTS.to_vec())]),
            )
            .unwrap();
        assert_eq!(
            objects.lock().unwrap().head,
            head,
            "identical save is a no-op"
        );
        assert_eq!(objects.lock().unwrap().files(), files);
    }
    assert_eq!(fs::read(directory.join("prompts")).unwrap(), b"prompt\n");
}

#[test]
fn saved_local_intent_resume_owns_launch_before_logs_and_old_equal_commit_truncates() {
    const CHILD: &str = "MATHESIS_SAVED_RESUME_INTERLEAVING_FIXTURE";
    if let Some(work) = std::env::var_os(CHILD) {
        for whole in [false, true] {
            for audit in [false, true] {
                for legacy in [false, true] {
                    saved_resume_race(
                        &Path::new(&work).join(format!("{whole}-{audit}-{legacy}")),
                        whole,
                        audit,
                        legacy,
                    );
                }
            }
        }
        return;
    }
    // Isolate PATH in one filtered test process. This executable only echoes
    // fixture bytes AFTER stdin closes; no model/provider request is possible.
    let temporary = tempfile::tempdir().unwrap();
    let bin = temporary.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let codex = bin.join("codex");
    fs::write(&codex, r#"#!/bin/sh
set -eu
while [ "$1" != '--output-last-message' ]; do shift; done
shift
output=$1
cat >/dev/null
if [ -f prompts ]; then
  exit 1
fi
printf 'prompt\n' >> prompts
printf 'Original opaque output bytes.\n' > "$output"
printf '%s\n' '{"type":"thread.started","thread_id":"original-thread","opaque":{"z":2,"a":1}}' '{"type":"turn.completed"}'
printf 'Original opaque stderr.\n' >&2
"#).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "paper_pipeline::tests::admission_tests::transition_tests::saved_local_intent_resume_owns_launch_before_logs_and_old_equal_commit_truncates", "--nocapture"])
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
