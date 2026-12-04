//! Apply narrower operator conditions before the existing SDK resume_build gate.
use super::*;

pub(super) fn select(
    config: &Value,
    state: &Value,
    current_version: bool,
    has_factory_stage: bool,
) -> Result<Value> {
    let mut recovery = config["saved_build_recovery"]
        .get(s(&state["key"]))
        .cloned()
        .unwrap_or(Value::Null);
    let Some(required) = recovery
        .as_object_mut()
        .and_then(|fields| fields.remove("required_checkpoint"))
    else {
        return Ok(recovery);
    };
    // The SDK owns the one-use history and phase checks. An already consumed
    // grant must remain inert even after a later host failure changed the receipt.
    if state["phase"] != "needs_attention"
        || arr(&state["build_recovery_history"])
            .iter()
            .any(|entry| entry["id"] == recovery["id"])
    {
        return Ok(Value::Null);
    }
    ensure(
        current_version && has_factory_stage,
        "checkpoint-bound build recovery requires the current work version and checked factory stage",
    )?;
    let restored = &state["source_restore_recovery"];
    let binding = &restored["publisher_stage"];
    ensure(
        object(&required)?.len() == 3
            && state["blocked_stage"] == "host_build_or_publication"
            && state["last_failure"]["stage"] == "paper check"
            && required["last_failure_sha256"] == compact_digest(&state["last_failure"])
            && restored["schema"] == "mathesis.saved-source-restore-recovery.v1"
            && required["source_restore_recovery_sha256"] == compact_digest(restored)
            && binding["key"] == state["key"]
            && binding["identity"] == state["identity"]
            && binding["source_archive_sha256"] == state["source_archive_sha256"]
            && recovery["source_archive_sha256"] == state["source_archive_sha256"]
            && recovery["toolchain_image"] == config["toolchain_image"]
            && binding["toolchain_image"] == config["toolchain_image"]
            && required["production_template_commit"] == config["template_commit"]
            && binding["production_template_commit"] == config["template_commit"],
        "saved build recovery requires the exact failed paper check and original admitted source restoration",
    )?;
    Ok(recovery)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> (Value, Value) {
        let state = json!({"key":"a".repeat(64),"identity":{"paper":{"id":"example","version":2}},"phase":"needs_attention","blocked_stage":"host_build_or_publication","source_archive_sha256":"b".repeat(64),"last_failure":{"stage":"paper check","reason":"original failure"},"source_restore_recovery":{"schema":"mathesis.saved-source-restore-recovery.v1","publisher_stage":{"key":"a".repeat(64),"identity":{"paper":{"id":"example","version":2}},"source_archive_sha256":"b".repeat(64),"toolchain_image":"original-image","production_template_commit":"c".repeat(40)}}});
        let config = json!({"toolchain_image":"original-image","template_commit":"c".repeat(40),"saved_build_recovery":{"a".repeat(64):{"id":"fresh-host-check","source_archive_sha256":"b".repeat(64),"toolchain_image":"original-image","required_checkpoint":{"last_failure_sha256":compact_digest(&state["last_failure"]),"source_restore_recovery_sha256":compact_digest(&state["source_restore_recovery"]),"production_template_commit":"c".repeat(40)}}}});
        (config, state)
    }

    #[test]
    fn checked_checkpoint_selects_only_existing_sdk_fields_and_preserves_legacy_selection() {
        let (mut config, state) = example();
        let expected = json!({"id":"fresh-host-check","source_archive_sha256":"b".repeat(64),"toolchain_image":"original-image"});
        assert_eq!(select(&config, &state, true, true).unwrap(), expected);
        for (current_version, has_factory_stage) in [(false, true), (true, false), (false, false)] {
            assert!(select(&config, &state, current_version, has_factory_stage).is_err());
        }
        config["saved_build_recovery"][s(&state["key"])] = expected.clone();
        assert_eq!(select(&config, &state, false, false).unwrap(), expected);
    }

    #[test]
    fn altered_failure_archive_source_admission_or_environment_never_selects_a_grant() {
        let (config, state) = example();
        for (field, replacement) in [
            (
                "last_failure",
                json!({"stage":"paper check","reason":"new failure"}),
            ),
            ("source_archive_sha256", json!("f".repeat(64))),
            ("source_restore_recovery", Value::Null),
            ("identity", json!({"paper":{"id":"other"}})),
            ("blocked_stage", json!("source_restore")),
        ] {
            let mut changed = state.clone();
            changed[field] = replacement;
            let before = changed.clone();
            assert!(select(&config, &changed, true, true).is_err(), "{field}");
            assert_eq!(changed, before);
        }
        for field in ["toolchain_image", "template_commit"] {
            let mut changed = config.clone();
            changed[field] = json!("unapproved");
            assert!(select(&changed, &state, true, true).is_err(), "{field}");
        }
        let mut wrong_key = state;
        wrong_key["key"] = json!("f".repeat(64));
        assert_eq!(
            select(&config, &wrong_key, true, true).unwrap(),
            Value::Null
        );
    }

    #[test]
    fn consumed_grant_and_other_phases_are_inert_without_rewriting_history() {
        let (config, mut state) = example();
        state["phase"] = json!("sources_saved");
        assert_eq!(select(&config, &state, true, true).unwrap(), Value::Null);
        state["phase"] = json!("needs_attention");
        state["build_recovery_history"] = json!([{"id":"fresh-host-check"}]);
        state["last_failure"] = json!({"stage":"host_qa","reason":"another failure"});
        let before = state.clone();
        assert_eq!(select(&config, &state, true, true).unwrap(), Value::Null);
        assert_eq!(state, before);
    }
}
