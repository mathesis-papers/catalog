//! Reporting for an explicitly selected original material recovery only.
//! A successful queue observation is not successful recovery of a held job.
use super::*;

fn bounded(value: &Value, limit: usize) -> String {
    s(value).chars().take(limit).collect()
}

pub(super) fn project(
    key: &str,
    result: &Value,
    original: &Value,
    config: &Value,
) -> Result<Value> {
    hosted::validate_material_key(key)?;
    ensure(
        result["selected_key"] == key
            && result["admission_mode"] == "saved_only"
            && original["key"] == key
            && original["schema"] == "mathesis.cma-content.v1"
            && result["phases"].as_object().is_some_and(|phases| {
                phases.len() == 1 && phases.get(s(&original["phase"])) == Some(&json!(1))
            }),
        "selected material outcome differs from its original job",
    )?;
    let deferred = arr(&result["source_restores"])
        .iter()
        .rev()
        .find(|restore| restore["key"] == key && restore["state"] == "deferred");
    let publication = &result["selected_publication_readback"];
    let publication_matches = publication["key"] == key
        && publication["published_commit"] == original["published_commit"]
        && publication["checked_template_commit"] == config["template_commit"]
        && publication["manifest_sha256"] == digest(&original["expected_manifest"]);
    let (outcome, reason) = if deferred.is_none()
        && result["state"] == "ready_for_host_qa"
        && original["phase"] == "sources_saved"
    {
        (
            "ready_for_host_qa",
            "Original sources are ready for the existing host build and QA; publication is still pending."
                .into(),
        )
    } else if deferred.is_none()
        && original["phase"] == "published"
        && matches(r"^[a-f0-9]{40}$", s(&config["template_commit"]))
        && original["last_published_template"] == config["template_commit"]
        && publication_matches
        && publication["outcome"] == "passed"
    {
        (
            "already_published",
            "The selected original publication passed current readback; this reconciliation creates no new build or publication receipt."
                .into(),
        )
    } else {
        let reason = deferred
            .map(|restore| bounded(&restore["reason"], 1000))
            .filter(|reason| !reason.is_empty())
            .or_else(|| {
                (publication["key"] == key && publication["outcome"] != "passed")
                    .then(|| bounded(&publication["reason"], 1000))
                    .filter(|reason| !reason.is_empty())
            })
            .unwrap_or_else(|| bounded(&original["last_error"]["reason"], 1000));
        (
            "held",
            if reason.is_empty() {
                format!(
                    "Selected original job remains in phase {}; its existing recovery or provider observation must complete before host QA.",
                    bounded(&original["phase"], 80)
                )
            } else {
                reason
            },
        )
    };
    Ok(json!({
        "schema":"mathesis.selected-material-reconcile.v1",
        "key":key,
        "outcome":outcome,
        "phase":bounded(&original["phase"], 80),
        "waiting_stage":bounded(&original["waiting_stage"], 80),
        "blocked_stage":bounded(&original["blocked_stage"], 80),
        "publication_readback":if publication_matches { publication["outcome"].clone() } else { Value::Null },
        "reason":reason,
    }))
}

pub(super) fn finish(workspace: &Path, outcome: &Value) -> Result<()> {
    // This existing artifact glob retains reconciliation evidence even when no
    // authored run or QA receipt exists. The schema makes no QA success claim.
    let path = workspace.join("reconciliation/qa-receipt/selected-reconcile.json");
    write(&path, outcome)?;
    ensure(
        matches!(
            s(&outcome["outcome"]),
            "ready_for_host_qa" | "already_published"
        ),
        format!(
            "selected material {} remains held: {}; see {}",
            s(&outcome["key"]),
            s(&outcome["reason"]),
            path.display()
        ),
    )
}

#[cfg(test)]
mod tests;
