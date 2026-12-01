use super::*;

struct FirstTask {
    delivery: &'static str,
    calls: Vec<String>,
}
impl Provider for FirstTask {
    fn call(
        &mut self,
        _: &str,
        method: &str,
        path: &str,
        _: Option<&[u8]>,
        _: Option<&str>,
        _: bool,
    ) -> Result<Option<Value>> {
        assert_eq!(method, "GET", "recovery must never resend an admitted task");
        assert_eq!(path, "/api/v1/agents/original-agent");
        self.calls.push(path.into());
        Ok(Some(json!({
            "sandbox":{"id":"original-sandbox"},
            "status":"working",
            "worktree":{"path":"/home/original/worktree"},
            "first_message":{"state":self.delivery,"turn_sequence":10}
        })))
    }
}

#[test]
fn original_first_task_recovery_requires_attention_without_freeing_its_slot() {
    for delivery in ["recovery_required", "write_confirmed"] {
        let mut state = legacy_state();
        state["phase"] = json!("authoring");
        state["sandbox"] = json!("original-sandbox");
        state["agent_id"] = json!("original-agent");
        state["lifecycle_id"] = json!("original-lifecycle");
        state["worktree_path"] = json!("/home/original/worktree");
        let original_request = provider::request_bytes(&state).unwrap();
        let mut first_task = FirstTask {
            delivery,
            calls: vec![],
        };
        let mut saved = Vec::new();
        let result = provider::reconcile(
            &mut first_task,
            &mut state,
            &mut |value| {
                saved.push(value.clone());
                Ok(())
            },
            None,
        );
        assert_eq!(first_task.calls.len(), 1);
        assert_eq!(provider::request_bytes(&state).unwrap(), original_request);
        assert_eq!(state["agent_id"], "original-agent");
        assert_eq!(state["lifecycle_id"], "original-lifecycle");
        assert_eq!(state["idempotency_key"], "original-opaque-key");
        assert!(state["cleanup_complete"].is_null());
        assert!(state["source_archive_sha256"].is_null());
        assert_eq!(admission(&[state.clone()], 1).unwrap(), 0);
        if delivery == "recovery_required" {
            assert!(matches!(result, Err(Error::Uncertain(_))));
            assert_eq!(state["phase"], "authoring");
            assert_eq!(state["blocked_reason"], "provider_recovery_required");
            assert_eq!(state["provider_attention"]["turn_sequence"], 10);
            assert_eq!(saved.last(), Some(&state));
            assert!(matches!(
                provider::reconcile(&mut first_task, &mut state, &mut |_| Ok(()), None),
                Err(Error::Uncertain(_))
            ));
            assert_eq!(first_task.calls.len(), 2);
            first_task.delivery = "completed";
            provider::reconcile(&mut first_task, &mut state, &mut |_| Ok(()), None).unwrap();
            assert_eq!(state["phase"], "sources_ready");
            assert!(state["blocked_reason"].is_null());
            assert_eq!(provider::request_bytes(&state).unwrap(), original_request);
            assert_eq!(state["agent_id"], "original-agent");
        } else {
            result.unwrap();
            assert_eq!(state["phase"], "authoring");
            assert!(state["blocked_reason"].is_null());
        }
    }
}
