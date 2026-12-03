//! Compare the actual factory selection and repair one measured false requeue.
use super::*;

const FACTORY: &str = "a794a7c2bb9f4d45163a5a4ec7cde4d24cfafed9";
const PRODUCTION: &str = "5cdf555de3c77d55930693454002e3c42b0b3e77";
const ERROR: &str =
    "consumed source restore requires the same original source and native environment";
const FIELD: &str = "selected_factory_publication_recovery";
const JOBS: [&str; 2] = [
    "82f8e60db628e64bcf325401613d906da35ca229ae8202202eb0981776e9546b",
    "8606f1e774ffe7321ca426523c2575116efe5f03d32d87a5f77a5025c219a122",
];

fn inspect(
    root: &Path,
    workspace: &Path,
    stage: &Path,
    state: &Value,
    config: &Value,
) -> Result<stage_adaptation::Selection> {
    let pin = s(&config["template_commit"]);
    full_sha(pin)?;
    let production = workspace.join("templates").join(pin);
    content::checkout("mathesis-papers/paper-template", &production, Some(pin))?;
    stage_adaptation::inspect(root, stage, state, &production, config)
}

pub(super) fn selected_template(
    root: &Path,
    workspace: &Path,
    stage: Option<&Path>,
    state: &Value,
    config: &Value,
) -> Result<Value> {
    match stage {
        Some(stage) => {
            Ok(inspect(root, workspace, stage, state, config)?.binding["template_commit"].clone())
        }
        None => Ok(config["template_commit"].clone()),
    }
}

pub(super) fn eligible(state: &Value) -> bool {
    JOBS.contains(&s(&state["key"]))
        && state["phase"] == "needs_attention"
        && state["blocked_stage"] == "source_restore"
        && state.get(FIELD).is_none()
}

fn candidate(state: &Value, selected: &Value, config: &Value) -> Result<Value> {
    let recovery = &state["source_restore_recovery"];
    let history = arr(&state["publication_history"]);
    ensure(
        eligible(state)
            && owns_material_job(state)
            && state.get("publication_intent").is_none()
            && state["waiting_stage"] == "source_restore"
            && state["last_error"]["reason"] == ERROR
            && state["last_error"]["observed_at"].is_string()
            && config["template_commit"] == PRODUCTION
            && selected["template_commit"] == FACTORY
            && state["last_published_template"] == FACTORY
            && state["template_adaptation"]
                == json!({"template_commit":PRODUCTION,
                "reused_source_archive_sha256":state["source_archive_sha256"]})
            && recovery["schema"] == "mathesis.saved-source-restore-recovery.v1"
            && recovery["publisher_stage"]["key"] == state["key"]
            && recovery["publisher_stage"]["identity"] == state["identity"]
            && recovery["publisher_stage"]["source_archive_sha256"]
                == state["source_archive_sha256"]
            && recovery["publisher_stage"]["template_commit"] == FACTORY
            && recovery["publisher_stage"]["production_template_commit"] == PRODUCTION
            && recovery["publisher_stage"]["toolchain_image"] == config["toolchain_image"]
            && recovery["publisher_stage"]["source_revision"] != state["publication_base"]
            && selected["source_revision"] == state["publication_base"]
            && [
                "schema",
                "key",
                "identity",
                "source_archive_sha256",
                "template_commit",
                "template_manifest_sha256",
                "production_template_commit",
                "toolchain_image",
                "renderer_inputs",
            ]
            .iter()
            .all(|field| {
                !selected[field].is_null() && selected[field] == recovery["publisher_stage"][field]
            })
            && state["publication_base"] == state["published_commit"]
            && history.len() == 2,
        "saved publication is outside the exact selected-template requeue incident",
    )?;
    let last = &history[1];
    ensure(
        object(last)?.len() == 4
            && ["published_commit", "expected_manifest", "build_receipt"]
                .iter()
                .all(|field| !state[field].is_null() && last[field] == state[field])
            && last["publication_intent"].is_object()
            && last["publication_intent"]["manifest"] == state["expected_manifest"]
            && last["publication_intent"]["source_tree"].is_object(),
        "latest publication history differs from the original checked publication",
    )?;
    let mut restored = state.clone();
    restored["phase"] = json!("published");
    restored["publication_intent"] = last["publication_intent"].clone();
    restored.as_object_mut().unwrap().remove("blocked_stage");
    restored.as_object_mut().unwrap().remove("waiting_stage");
    ensure(
        checked_publication_template(&restored)? == Some(FACTORY),
        "false requeue repair requires the original checked factory publication",
    )?;
    Ok(restored)
}

pub(super) fn commit_checked(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    selected: &Value,
    config: &Value,
    http: &dyn crate::doi::Fetch,
) -> Result<bool> {
    let mut restored = candidate(state, selected, config)?;
    // Both phase and checked template stamp already match. Existing readback
    // verifies exact Git and Pages/products without writing a checkpoint.
    if !readback(ledger, &mut restored, http)? {
        return Ok(false);
    }
    restored[FIELD] = json!({"schema":"mathesis.selected-factory-publication-recovery.v1",
        "key":state["key"],"published_commit":state["published_commit"],
        "publication_history_sha256":digest(&state["publication_history"]),
        "original_error_sha256":digest(&state["last_error"]),
        "publisher_stage":selected,"verified_at":now()});
    ledger.save(&restored)?;
    *state = restored;
    Ok(true)
}

pub(super) fn recover(
    root: &Path,
    workspace: &Path,
    stage: &Path,
    config: &Value,
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    http: &dyn crate::doi::Fetch,
) -> Result<bool> {
    let selected = inspect(root, workspace, stage, state, config)?;
    commit_checked(ledger, state, &selected.binding, config, http)
}
