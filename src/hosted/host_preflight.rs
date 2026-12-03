//! Owned caller for one explicit legacy post-consumption host-preflight repair.
//! No provider, new authoring, source capability or direct state reset exists here.
use super::*;

const HISTORY: &str = "host_preflight_recovery_history";

fn candidate(
    state: &Value,
    config: &Value,
    intent: &Value,
    handoff: &[u8],
    pack: &[u8],
) -> Result<Option<Value>> {
    // Existing consumed history is terminal for this capability, even if a
    // control later changes its ID. Do not fetch/reimport original material.
    if state.get(HISTORY).is_some() {
        return Ok(None);
    }
    let handoff_json = std::str::from_utf8(handoff)
        .map_err(|_| Error::Invalid("original saved handoff is not UTF-8".into()))?;
    let receipt: Value = serde_json::from_slice(handoff)?;
    ensure(
        state["validated_handoff"].is_null()
            && receipt["schema"] == "mathesis.cma-content-handoff.v1"
            && receipt["identity"] == state["identity"]
            && receipt["archive_sha256"] == state["source_archive_sha256"]
            && sha(pack) == state["source_archive_sha256"]
            && sha(handoff) == state["source_restore_recovery"]["handoff_sha256"],
        "host preflight recovery requires the original saved archive and exact handoff bytes",
    )?;
    // Read every entry with the existing bounded native unpacker. This is only
    // an inventory check; no source is extracted, rewritten or imported here.
    let files = provider::unpack(pack)?;
    let inventory: Value = files
        .iter()
        .map(|(name, (bytes, mode))| (name.clone(), json!({"sha256":sha(bytes),"mode":mode})))
        .collect();
    ensure(
        inventory == receipt["inventory"],
        "host preflight original source inventory differs",
    )?;
    ensure(
        config["template_commit"]
            == state["source_restore_recovery"]["publisher_stage"]["production_template_commit"],
        "host preflight recovery changes the original production environment",
    )?;
    let response = material(
        "resume_host_preflight",
        json!({"state":state,"recovery":intent,
        "handoff_json":handoff_json,"toolchain_image":config["toolchain_image"],"observed_at":now()}),
    )?;
    if response["changed"] == false {
        ensure(
            response["state"] == *state,
            "SDK changed a retained host preflight operation",
        )?;
        return Ok(None);
    }
    ensure(
        response["changed"] == true,
        "SDK host preflight decision missing",
    )?;
    let admitted = &response["state"];
    ensure(
        admitted["phase"] == "sources_saved"
            && admitted.get("blocked_stage").is_none()
            && arr(&admitted[HISTORY]).len() == 1
            && admitted[HISTORY][0]["original_failure"] == state["last_error"],
        "SDK returned an invalid host preflight transition",
    )?;
    let mut original = admitted.clone();
    original["phase"] = state["phase"].clone();
    original["blocked_stage"] = state["blocked_stage"].clone();
    original.as_object_mut().unwrap().remove(HISTORY);
    ensure(
        original == *state,
        "SDK host preflight changed original source, marker, failures or provider receipts",
    )?;
    Ok(Some(admitted.clone()))
}

/// SDK returns an authorized candidate, never a caller-manufactured phase.
/// Complete existing local source/stage/tree preparation before the sole CAS.
/// A failure leaves the original failure, marker and intent consumption intact.
pub(super) fn prepare_and_commit<T>(
    state: &mut Value,
    config: &Value,
    intent: &Value,
    ledger: &mut Ledger<'_>,
    prepare: impl FnOnce(&Value, &mut Ledger<'_>) -> Result<T>,
) -> Result<Option<T>> {
    if state.get(HISTORY).is_some() {
        return Ok(None);
    }
    let prefix = format!("sources/{}/", s(&state["key"]));
    let mut original = |name: &str| {
        ledger
            .get_bytes(&format!("{prefix}{name}"))?
            .ok_or_else(|| {
                Error::Retryable("original durable material is missing; never reauthor".into())
            })
    };
    let handoff = original("handoff.json")?;
    let pack = original("sources.tar.gz")?;
    let Some(admitted) = candidate(state, config, intent, &handoff, &pack)? else {
        return Ok(None);
    };
    let prepared = prepare(&admitted, ledger)?;
    ledger.save(&admitted)?;
    *state = admitted;
    Ok(Some(prepared))
}

#[cfg(test)]
mod tests;
