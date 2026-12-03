// Synthetic transport over existing publication fixtures; no real repair.
use super::*;

const FACTORY_PIN: &str = "a794a7c2bb9f4d45163a5a4ec7cde4d24cfafed9";
const PRODUCTION_PIN: &str = "5cdf555de3c77d55930693454002e3c42b0b3e77";
const INCIDENT_KEY: &str = "82f8e60db628e64bcf325401613d906da35ca229ae8202202eb0981776e9546b";
const REPAIR: &str = "selected_factory_publication_recovery";

fn requeued() -> (Git, Public, Value, Value, Value) {
    let (mut git, public, mut state) = fixture("published");
    state["key"] = json!(INCIDENT_KEY);
    state["last_published_template"] = json!(FACTORY_PIN);
    state["publication_base"] = state["published_commit"].clone();
    let config = json!({"template_commit":PRODUCTION_PIN,"toolchain_image":"fixture-renderer"});
    let renderer_inputs: serde_json::Map<String, Value> = [
        "requirements.txt",
        "package.json",
        "package-lock.json",
        "theme/film/requirements.txt",
        "theme/film/setup.sh",
        "tools/fetch-fonts.sh",
        "theme/typst/fonts.sha256",
        "tools/install-tectonic.sh",
    ]
    .into_iter()
    .map(|name| (name.to_owned(), json!("7".repeat(64))))
    .collect();
    let mut binding = json!({"schema":"mathesis.saved-source-publisher-stage.v1",
        "key":state["key"],"identity":state["identity"],"source_archive_sha256":state["source_archive_sha256"],
        "source_revision":"4".repeat(40),"stage_seal_sha256":"5".repeat(64),"stage_plan_sha256":"6".repeat(64),
        "template_commit":FACTORY_PIN,"template_manifest_sha256":sha(MANIFEST),
        "production_template_commit":PRODUCTION_PIN,"toolchain_image":config["toolchain_image"],
        "renderer_inputs":renderer_inputs});
    state["source_restore_recovery"] = json!({"schema":"mathesis.saved-source-restore-recovery.v1",
        "publisher_stage":binding,"original_evidence":"keep"});
    let mut selected = binding.clone();
    selected["source_revision"] = state["publication_base"].clone();
    binding["source_restore_recovery_sha256"] = json!(digest(&state["source_restore_recovery"]));
    let mut adaptation = state["source_template_adaptation"].clone();
    adaptation["key"] = state["key"].clone();
    adaptation["template_commit"] = json!(FACTORY_PIN);
    adaptation["publisher_stage"] = binding.clone();
    adaptation["retained_source_revision"] = json!("4".repeat(40));
    adaptation["retained_originals_scope"] = json!("original_git_source_at_import");
    adaptation["retained_originals"] = json!({});
    state["source_template_adaptation"] = adaptation.clone();
    state["build_receipt"]["source_template_adaptation"] = adaptation;
    state["build_receipt"]["publisher_stage"] = binding.clone();
    state["build_receipt"]["checkpoint"]["publisher_stage"] = binding;
    state["build_receipt"]["toolchain_image"] = config["toolchain_image"].clone();
    assert_eq!(
        checked_publication_template(&state).unwrap(),
        Some(FACTORY_PIN)
    );
    assert!(transition(
        "adapt_template",
        &mut state,
        json!({"template_commit":PRODUCTION_PIN})
    )
    .unwrap());
    state["phase"] = json!("needs_attention");
    state["blocked_stage"] = json!("source_restore");
    state["waiting_stage"] = json!("source_restore");
    state["last_error"] = json!({"reason":"consumed source restore requires the same original source and native environment",
        "observed_at":"2026-12-03T22:47:59.534026Z"});
    git.job = state.clone();
    (git, public, state, selected, config)
}

#[test]
fn mistaken_requeue_restores_only_original_intent_after_readback_and_one_cas() {
    let (mut git, public, mut state, selected, config) = requeued();
    let before = state.clone();
    assert!(published_requeue::commit_checked(
        &mut ledger(&mut git),
        &mut state,
        &selected,
        &config,
        &public
    )
    .unwrap());
    let mut expected = before.clone();
    expected["phase"] = json!("published");
    expected["publication_intent"] = before["publication_history"][1]["publication_intent"].clone();
    expected.as_object_mut().unwrap().remove("blocked_stage");
    expected.as_object_mut().unwrap().remove("waiting_stage");
    expected[REPAIR] = state[REPAIR].clone();
    assert_eq!(
        state, expected,
        "all source/provider/error/history/date/receipt/credit fields remain exact"
    );
    assert_eq!(git.job, expected);
    assert_eq!(
        git.writes, 1,
        "readback makes zero intermediate writes before repair CAS"
    );
    assert!(public.calls.get() >= 7);
    assert!(!git.reads.iter().any(|s| s == "current default branch"));
    assert!(!published_requeue::eligible(&state));
    let root = tempfile::tempdir().unwrap();
    let candidate = state.clone();
    assert!(published_requeue::commit_checked(
        &mut ledger(&mut git),
        &mut state,
        &selected,
        &config,
        &public
    )
    .is_err());
    assert_eq!(state, candidate);
    assert_eq!(git.writes, 1);
    assert!(!root.path().join("ready.json").exists());
}

#[test]
fn mistaken_requeue_rejects_changed_scope_history_and_any_prior_marker_without_writes() {
    for case in 0..14 {
        let (mut git, public, mut state, mut selected, mut config) = requeued();
        match case {
            0 => state["key"] = json!("f".repeat(64)),
            1 => state["phase"] = json!("sources_saved"),
            2 => state["last_error"]["reason"] = json!("other failure"),
            3 => state[REPAIR] = Value::Null,
            4 => state["publication_intent"] = Value::Null,
            5 => selected["template_commit"] = json!(PRODUCTION_PIN),
            6 => config["template_commit"] = json!(FACTORY_PIN),
            7 => {
                state["source_restore_recovery"]["publisher_stage"]["source_archive_sha256"] =
                    json!("f".repeat(64))
            }
            8 => {
                state["publication_history"][1]["build_receipt"]["source_inventory_sha256"] =
                    json!("f".repeat(64))
            }
            9 => state["publication_history"][1]["publication_intent"]["manifest"] = json!({}),
            10 => state["publication_history"]
                .as_array_mut()
                .unwrap()
                .push(json!({})),
            11 => selected["renderer_inputs"]["requirements.txt"] = json!("f".repeat(64)),
            12 => state["publication_base"] = json!("f".repeat(40)),
            _ => state["build_receipt"]["checkpoint"]["active_check"] = json!("still running"),
        }
        git.job = state.clone();
        let before = state.clone();
        assert!(
            published_requeue::commit_checked(
                &mut ledger(&mut git),
                &mut state,
                &selected,
                &config,
                &public
            )
            .is_err(),
            "case {case}"
        );
        assert_eq!(state, before, "case {case}");
        assert_eq!(git.job, before, "case {case}");
        assert_eq!(git.writes, 0, "case {case}");
        assert_eq!(public.calls.get(), 0, "case {case}");
    }
}

#[test]
fn mistaken_requeue_public_or_git_failure_and_cas_race_leave_original_evidence_untouched() {
    for case in 0..7 {
        let (mut git, mut public, mut state, selected, config) = requeued();
        match case {
            0 => {
                public.responses.remove(&format!("{SITE}/fixture/en/"));
            }
            1 => {
                public.responses.insert(
                    format!("{SITE}/fixture/mathesis-materials.json"),
                    packed(&json!({})),
                );
            }
            2 => git.historical_available = false,
            3 => git.truncated = true,
            4 => {
                git.publication
                    .entries
                    .remove("manuscript/original-source.archive");
            }
            5 => git.template = b"changed template bytes".to_vec(),
            _ => git.concurrent_update = true,
        }
        let before = state.clone();
        let result = published_requeue::commit_checked(
            &mut ledger(&mut git),
            &mut state,
            &selected,
            &config,
            &public,
        );
        assert!(!matches!(result, Ok(true)), "case {case}");
        assert_eq!(
            state, before,
            "case {case}: mutable caller stays original until CAS succeeds"
        );
        let mut expected_remote = before;
        if case == 6 {
            expected_remote["concurrent_operator"] = json!("preserve");
        }
        assert_eq!(git.job, expected_remote, "case {case}");
        assert_eq!(git.writes, 0, "case {case}: no intermediate readback write");
    }
}
