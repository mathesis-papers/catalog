use super::*;

const KEY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn selected(phase: &str) -> (Value, Value, Value) {
    (
        json!({"selected_key":KEY,"admission_mode":"saved_only",
            "state":"waiting_for_original_job","phases":{phase:1},"source_restores":[]}),
        json!({"schema":"mathesis.cma-content.v1","key":KEY,"phase":phase,
            "last_published_template":"b".repeat(40),"published_commit":"c".repeat(40),
            "expected_manifest":{"site_url":"https://papers.trureturing.org/fixture/"},
            "idempotency_key":"original-key","credit":{"untouched":true}}),
        json!({"template_commit":"b".repeat(40)}),
    )
}

#[test]
fn held_selected_recovery_preserves_fresh_bounded_reason_and_fails_after_export() {
    let (mut result, mut original, config) = selected("needs_attention");
    original["blocked_stage"] = json!("source_restore");
    original["waiting_stage"] = json!("source_restore");
    original["last_error"] = json!({"reason":"older original failure"});
    // Actual legacy shape: older products and receipts do not settle this recovery.
    original["published_at"] = json!("2026-11-26T00:00:00Z");
    original["products"] = json!({"story":"published","slides":"published","video":"published"});
    original["build_receipt"] = json!({"passed":true,"original":"preserve"});
    let reason = format!(
        "paper advanced outside exact publisher book deployment {}",
        "文".repeat(1500)
    );
    result["source_restores"] =
        json!([{"key":KEY,"state":"deferred","recovery":"host_preflight","reason":reason}]);
    let before = original.clone();
    let outcome = project(KEY, &result, &original, &config).unwrap();
    assert_eq!(outcome["outcome"], "held");
    assert_eq!(s(&outcome["reason"]).chars().count(), 1000);
    assert!(s(&outcome["reason"]).starts_with("paper advanced outside"));
    let workspace = tempfile::tempdir().unwrap();
    let error = finish(workspace.path(), &outcome).unwrap_err().to_string();
    assert!(error.contains("remains held: paper advanced outside"));
    assert_eq!(
        read(
            &workspace
                .path()
                .join("reconciliation/qa-receipt/selected-reconcile.json")
        )
        .unwrap(),
        outcome
    );
    assert!(packed(&outcome).len() < 8192);
    assert_eq!(original, before);
    assert!(!workspace.path().join("ready.json").exists());
}

#[test]
fn ready_selected_recovery_reports_host_qa_pending_without_rewriting_frozen_failure() {
    let (mut result, mut original, config) = selected("sources_saved");
    result["state"] = json!("ready_for_host_qa");
    original["waiting_stage"] = json!("source_restore");
    original["last_error"] = json!({"reason":"preserved frozen failure"});
    let before = original.clone();
    let outcome = project(KEY, &result, &original, &config).unwrap();
    assert_eq!(outcome["outcome"], "ready_for_host_qa");
    assert!(s(&outcome["reason"]).contains("publication is still pending"));
    let workspace = tempfile::tempdir().unwrap();
    finish(workspace.path(), &outcome).unwrap();
    assert_eq!(original, before);
    assert!(!workspace.path().join("ready.json").exists());
}

#[test]
fn already_published_requires_fresh_matching_readback_and_retains_frozen_wait() {
    let (mut result, mut original, config) = selected("published");
    original["waiting_stage"] = json!("source_restore");
    original["last_error"] = json!({"reason":"older frozen restore failure"});
    assert_eq!(
        project(KEY, &result, &original, &config).unwrap()["outcome"],
        "held"
    );
    let observation = json!({"key":KEY,"outcome":"passed","reason":"",
        "published_commit":original["published_commit"],"checked_template_commit":config["template_commit"],
        "manifest_sha256":digest(&original["expected_manifest"])});
    result["selected_publication_readback"] = observation.clone();
    let before = original.clone();
    let outcome = project(KEY, &result, &original, &config).unwrap();
    assert_eq!(outcome["outcome"], "already_published");
    assert!(s(&outcome["reason"]).contains("no new build or publication receipt"));
    finish(tempfile::tempdir().unwrap().path(), &outcome).unwrap();
    let mut held = original.clone();
    held["last_published_template"] = json!("d".repeat(40));
    assert_eq!(
        project(KEY, &result, &held, &config).unwrap()["outcome"],
        "held"
    );
    for (field, value) in [
        ("key", json!("d".repeat(64))),
        ("published_commit", json!("d".repeat(40))),
        ("checked_template_commit", Value::Null),
        ("manifest_sha256", json!("d".repeat(64))),
    ] {
        result["selected_publication_readback"] = observation.clone();
        result["selected_publication_readback"][field] = value;
        assert_eq!(
            project(KEY, &result, &original, &config).unwrap()["outcome"],
            "held"
        );
    }
    for status in ["pending", "failed"] {
        result["selected_publication_readback"] = observation.clone();
        result["selected_publication_readback"]["outcome"] = json!(status);
        result["selected_publication_readback"]["reason"] =
            json!("fresh public readback did not pass");
        let outcome = project(KEY, &result, &original, &config).unwrap();
        assert_eq!(outcome["outcome"], "held");
        assert_eq!(outcome["reason"], "fresh public readback did not pass");
    }
    assert_eq!(original, before);
}

#[test]
fn pending_original_jobs_and_conflicting_ready_results_are_not_completed() {
    for phase in ["authoring", "publication_pending", "sources_saved"] {
        let (result, original, config) = selected(phase);
        assert_eq!(
            project(KEY, &result, &original, &config).unwrap()["outcome"],
            "held"
        );
    }
    let (mut result, original, config) = selected("sources_saved");
    result["state"] = json!("ready_for_host_qa");
    result["source_restores"] =
        json!([{"key":KEY,"state":"deferred","reason":"original recovery is not ready"}]);
    let outcome = project(KEY, &result, &original, &config).unwrap();
    let workspace = tempfile::tempdir().unwrap();
    assert!(finish(workspace.path(), &outcome).is_err());
    let path = workspace
        .path()
        .join("reconciliation/qa-receipt/selected-reconcile.json");
    let before = fs::read(&path).unwrap();
    assert!(finish(workspace.path(), &outcome).is_err());
    assert_eq!(fs::read(path).unwrap(), before);
    assert!(!workspace.path().join("ready.json").exists());
}

#[test]
fn selected_outcome_rejects_wrong_identity_or_phase_without_creating_receipts() {
    let (result, original, config) = selected("published");
    for (field, value) in [
        ("selected_key", json!("d".repeat(64))),
        ("admission_mode", json!("new_and_saved")),
        ("phases", json!({"needs_attention":1})),
        ("phases", json!({"published":2})),
    ] {
        let mut bad = result.clone();
        bad[field] = value;
        assert!(project(KEY, &bad, &original, &config).is_err());
    }
    let mut wrong = original.clone();
    wrong["key"] = json!("e".repeat(64));
    assert!(project(KEY, &result, &wrong, &config).is_err());
    assert!(project("unsafe-key", &result, &original, &config).is_err());
    assert!(original.get("attempts").is_none());
    assert!(original.get("contribution").is_none());
}
