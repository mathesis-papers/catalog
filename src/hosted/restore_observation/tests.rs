use super::*;
use crate::github::State;

struct Memory {
    state: Value,
    saves: usize,
    conflict: bool,
    uncertain: bool,
    reads: usize,
    advance_on_second_read: bool,
}
impl Api for Memory {
    fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
        panic!("observation cannot invoke a model, repository settings or another remote operation")
    }
    fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
        assert_eq!(name, "production-state");
        Ok(Some(json!({"private":true})))
    }
    fn state(&mut self, name: &str) -> Result<State> {
        assert_eq!(name, "production-state");
        self.reads += 1;
        if self.advance_on_second_read && self.reads == 2 {
            self.state["concurrent_owner_receipt"] = json!("must not be overwritten");
        }
        let path = format!("jobs/{}.json", s(&self.state["key"]));
        Ok(State {
            branch: "main".into(),
            parent: "a".repeat(40),
            tree: "b".repeat(40),
            entries: BTreeMap::from([(
                path.clone(),
                json!({"path":path,"type":"blob","mode":"100644","sha":blob_sha(&packed(&self.state))}),
            )]),
        })
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        let bytes = packed(&self.state);
        ensure(
            entry["sha"] == blob_sha(&bytes),
            "observation fixture source fence",
        )?;
        Ok(bytes)
    }
    fn sync(
        &mut self,
        name: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        _: &str,
        _: Option<State>,
        _: &BTreeMap<String, String>,
    ) -> Result<Value> {
        assert_eq!(name, "production-state");
        self.saves += 1;
        assert_eq!(files.len(), 1);
        let (path, bytes) = files.iter().next().unwrap();
        assert!(managed(path) && path == &format!("jobs/{}.json", s(&self.state["key"])));
        if self.conflict {
            return Err(Error::Conflict("captured observation CAS failure".into()));
        }
        if self.uncertain {
            return Err(Error::Uncertain(
                "captured observation response loss".into(),
            ));
        }
        self.state = serde_json::from_slice(bytes)?;
        Ok(json!({"changed_paths":1}))
    }
}
fn original() -> Value {
    json!({"schema":"mathesis.cma-content.v1","key":"a".repeat(64),"phase":"needs_attention",
        "blocked_stage":"source_restore","waiting_stage":"source_restore",
        "last_error":{"reason":"Historical exact-source failure","observed_at":"2026-12-01T00:00:00Z"},
        "identity":{"paper":{"id":"original","version":1,"repository":"mathesis-papers/original"}},
        "source_archive_sha256":"b".repeat(64),"request":{"original_wire":"unchanged"},
        "agent_id":"original-task","build_recovery_history":[{"id":"old-one-use"}],
        "original_unknown":{"receipt":"retained"}})
}
fn memory() -> Memory {
    Memory {
        state: original(),
        saves: 0,
        conflict: false,
        uncertain: false,
        reads: 0,
        advance_on_second_read: false,
    }
}

#[test]
fn original_job_only_gains_one_bounded_deferred_slot_and_repeated_failure_makes_no_write() {
    let temp = tempfile::tempdir().unwrap();
    atomic(&temp.path().join("seal.json"), b"raw seal bytes").unwrap();
    atomic(&temp.path().join("plan.json"), b"raw plan bytes").unwrap();
    let mut api = memory();
    let mut state = original();
    let error = Error::Dependency("Source preflight is deferred".into());
    let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
    assert_eq!(ledger.get(s(&state["key"])).unwrap().unwrap(), state);
    assert!(deferred(&mut ledger, &mut state, temp.path(), &error).unwrap());
    let observed = state[FIELD].clone();
    let mut only_original = state.clone();
    only_original.as_object_mut().unwrap().remove(FIELD);
    assert_eq!(only_original, original());
    assert_eq!(observed["outcome"], "deferred");
    assert_eq!(observed["error"]["class"], "dependency");
    assert_eq!(
        observed["stage_context"]["seal"]["sha256"],
        sha(b"raw seal bytes")
    );
    assert!(!deferred(&mut ledger, &mut state, temp.path(), &error).unwrap());
    assert_eq!(
        state[FIELD], observed,
        "same observation retains its first timestamp"
    );
    drop(ledger);
    assert_eq!(api.saves, 1);
    assert_eq!(api.state, state);
}

#[test]
fn changed_stage_or_error_updates_one_slot_and_missing_context_has_no_invented_identity() {
    let temp = tempfile::tempdir().unwrap();
    let mut api = memory();
    let mut state = original();
    let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
    ledger.get(s(&state["key"])).unwrap();
    let long = "x".repeat(4000);
    assert!(deferred(&mut ledger, &mut state, temp.path(), &Error::Invalid(long)).unwrap());
    assert_eq!(
        state[FIELD]["error"]["reason"].as_str().unwrap().len(),
        1000
    );
    assert_eq!(
        state[FIELD]["stage_context"]["seal"],
        json!({"state":"unavailable","sha256":null})
    );
    atomic(&temp.path().join("seal.json"), b"another raw stage").unwrap();
    assert!(deferred(
        &mut ledger,
        &mut state,
        temp.path(),
        &Error::Invalid("new explicit reason".into())
    )
    .unwrap());
    assert_eq!(state[FIELD]["error"]["reason"], "new explicit reason");
    assert_eq!(
        state[FIELD]["stage_context"]["seal"]["sha256"],
        sha(b"another raw stage")
    );
    assert!(!state[FIELD].is_array());
    assert!(state.get("source_restore_recovery").is_none());
    drop(ledger);
    assert_eq!(api.saves, 2);
}

#[test]
fn observation_cas_failure_and_uncertain_write_leave_held_original_and_grant_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    for uncertain in [false, true] {
        let mut api = memory();
        api.conflict = !uncertain;
        api.uncertain = uncertain;
        let mut state = original();
        let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
        ledger.get(s(&state["key"])).unwrap();
        assert!(deferred(
            &mut ledger,
            &mut state,
            temp.path(),
            &Error::Retryable("preflight read".into())
        )
        .is_err());
        assert_eq!(state, original());
        drop(ledger);
        assert_eq!(api.saves, 1, "never retry a failed observation write");
        assert_eq!(api.state, original());
    }
    let mut api = memory();
    api.advance_on_second_read = true;
    let mut state = original();
    let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
    ledger.get(s(&state["key"])).unwrap();
    // A stale read is fenced before Api::sync; observing cannot adopt a newer
    // checkpoint's write authority from an unrelated scan.
    assert!(deferred(
        &mut ledger,
        &mut state,
        temp.path(),
        &Error::Invalid("new preflight reason".into())
    )
    .is_err());
    assert_eq!(state, original());
    drop(ledger);
    assert_eq!(
        api.saves, 0,
        "real Ledger rejects the stale original before Api::sync"
    );
    assert_eq!(
        api.state["concurrent_owner_receipt"],
        "must not be overwritten"
    );
}

#[test]
fn pure_sdk_availability_preserves_the_observation_and_every_original_field() {
    let mut state = original();
    state[FIELD] = observation(
        Path::new("/absent-source-observation-context"),
        &Error::Conflict("Original scope remains held".into()),
    );
    let before = state.clone();
    stage_adaptation::available_restore(&state).unwrap();
    assert_eq!(state, before);
}

#[test]
fn caller_preflight_boundary_records_read_errors_but_commit_cas_has_no_observation_fallback() {
    let temp = tempfile::tempdir().unwrap();
    for failed_preflight in [false, true] {
        let mut api = memory();
        let mut state = original();
        let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
        ledger.get(s(&state["key"])).unwrap();
        let prepared = preflight(
            &mut ledger,
            &mut state,
            temp.path(),
            if failed_preflight {
                Err(Error::Invalid("current source preflight failed".into()))
            } else {
                Ok(())
            },
        )
        .unwrap();
        let outcome = prepared.and_then(|()| {
            // The caller's commit phase uses the real original-key CAS after a
            // concurrent checkpoint advance, outside the observation boundary.
            let mut advanced = state.clone();
            advanced["another_owner"] = json!("concurrent original receipt");
            ledger.api.sync(
                "production-state",
                &BTreeMap::from([(format!("jobs/{}.json", s(&state["key"])), packed(&advanced))]),
                &|_| true,
                "Concurrent owner transition",
                None,
                &BTreeMap::new(),
            )?;
            let mut admitted = state.clone();
            admitted["phase"] = json!("sources_saved");
            ledger.save(&admitted)
        });
        assert!(outcome.is_err());
        if failed_preflight {
            assert!(state[FIELD].is_object());
        } else {
            assert_eq!(state, original());
        }
        drop(ledger);
        assert_eq!(
            api.saves, 1,
            "one preflight observation OR concurrent owner write; no commit-error fallback save"
        );
        if !failed_preflight {
            assert_eq!(api.state["another_owner"], "concurrent original receipt");
            assert!(api.state.get(FIELD).is_none());
            assert!(api.state.get("source_restore_recovery").is_none());
        }
    }
}
