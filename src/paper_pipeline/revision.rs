//! Bounded correction of a completed, rejected target preparation.
use super::*;

const SCHEMA: &str = "mathesis.paper-target-preparation-revision.v1";
const LINK: &str = "mathesis.paper-target-preparation-revision-link.v1";

// The pinned checker rejects scope wrappers in fixed proposition files. Keep
// this exact diagnostic list closed instead of interpreting arbitrary SDK errors.
fn scope_wrapper_rejection(message: &str) -> bool {
    matches!(message,
        "SDK preparation-check refused: mathesis-proof-harness: paper targets support the fixed Mathlib proposition language: forbidden construct: namespace\n"
        | "SDK preparation-check refused: mathesis-proof-harness: paper targets support the fixed Mathlib proposition language: forbidden construct: section\n"
        | "SDK preparation-check refused: mathesis-proof-harness: paper targets support the fixed Mathlib proposition language: forbidden construct: end\n"
    )
}

pub(super) fn post_audit_syntax_rejection(run: &Value) -> bool {
    independent(run)
        && run["phase"] == "needs_repair"
        && run["last_error"]["uncertain"] == false
        && scope_wrapper_rejection(s(&run["last_error"]["message"]))
        && run["proposal"].is_object()
        && run["audit"]["disposition"] == "supported"
}

pub(super) fn can_correct(run: &Value) -> bool {
    match s(&run["phase"]) {
        "needs_repair" => run.get("revision").is_none(),
        "requires_source_revision" => {
            run.get("revision").is_none()
                || independent(run)
                    && run["revision_activated"] == true
                    && run["revision"].is_object()
                    && run["revision"]["original_audit"].is_null()
        }
        _ => false,
    }
}

fn completed_operation(
    parent: &Value,
    stage: &str,
    backend: &str,
    workspace: &str,
    store: &mut dyn Checkpoints,
) -> Result<(Value, String)> {
    let key = operation_key(parent, stage);
    let op = store
        .get(&key)?
        .ok_or_else(|| Error::Dependency("original preparation operation missing".into()))?;
    let mut request_run = parent.clone();
    if stage == "proposal" {
        request_run.as_object_mut().unwrap().remove("proposal");
    }
    let expected = operation(
        &request_run,
        stage,
        backend,
        workspace,
        provider::origin(&op),
    )?;
    let bytes = store
        .bytes(&output_path(&op, stage))?
        .ok_or_else(|| Error::Dependency("original preparation output missing".into()))?;
    ensure(
        bytes.len() <= CAP
            && op["kind"] == OPERATION
            && op["schema"] == expected["schema"]
            && op["key"] == expected["key"]
            && op["identity"] == expected["identity"]
            && op["execution_backend"] == backend
            && op["idempotency_key"] == expected["idempotency_key"]
            && same_paper_request(&op["request"], &expected["request"])?
            && op["phase"] == "awaiting_review"
            && op["output_saved"] == true
            && op["cleanup_complete"] == true
            && op["output_sha256"] == sha(&bytes),
        "original preparation is uncertain, incomplete, uncleaned or changed",
    )?;
    provider::request_bytes(&op)?;
    terminal_receipt(&op, store)?;
    let raw = String::from_utf8(bytes)
        .map_err(|_| Error::Invalid("rejected output is not UTF-8 correction context".into()))?;
    Ok((op, raw))
}

fn original_evidence(
    parent: &Value,
    correction: &str,
    store: &mut dyn Checkpoints,
) -> Result<Value> {
    ensure(
        parent["kind"] == KIND && parent["schema"] == KIND
            && can_correct(parent)
            && parent["key"] == sha(&packed(parent.get("revision").unwrap_or(&parent["identity"])))
            && parent["identity"]["intake"]["source"]["sha256"] == sha(s(&parent["source_bytes"]).as_bytes())
            && ["maintenance", "publication", "publication_receipts", "readback"].iter().all(|f| parent[*f].is_null())
            && !correction.trim().is_empty() && correction.len() <= 12000,
        "correction requires a rejected preparation with remaining budget and no owner or publication activity",
    )?;
    let key = operation_key(parent, "proposal");
    let producer = store
        .get(&key)?
        .ok_or_else(|| Error::Dependency("original proposal operation missing".into()))?;
    let backend = s(&producer["execution_backend"]);
    let workspace = s(&producer["request"]["workspace_id"]);
    ensure(
        matches!(backend, "local-codex" | "cma") && !workspace.is_empty(),
        "original execution pins missing",
    )?;
    let (op, raw) = completed_operation(parent, "proposal", backend, workspace, store)?;
    let post_audit = post_audit_syntax_rejection(parent);
    let (rejection, audit_context) = if parent["phase"] == "needs_repair" && !post_audit {
        ensure(
            parent["last_error"]["uncertain"] == false
                && ["proposal", "audit", "validation", "candidate_registry"]
                    .iter()
                    .all(|f| parent[*f].is_null())
                && store.get(&operation_key(parent, "audit"))?.is_none(),
            "deterministic finalization rejection must precede audit admission",
        )?;
        let rejection = finalize_proposal(parent, raw.as_bytes())
            .err()
            .ok_or_else(|| {
                Error::Invalid("original proposal now passes deterministic finalization".into())
            })?;
        ensure(
            parent["last_error"]["message"] == rejection.to_string()
                && (!independent(parent)
                    || matches!(rejection, Error::Invalid(_) | Error::Json(_))),
            "original deterministic rejection differs",
        )?;
        (rejection.to_string(), Value::Null)
    } else {
        // Reconstruct both original provider packets before replaying the native gate.
        let proposal = finalize_proposal(parent, raw.as_bytes())?;
        ensure(
            parent["proposal"] == proposal
                && parent["producer_raw_sha256"] == sha(raw.as_bytes())
                && parent["proposal_sha256"] == sha(&packed(&proposal))
                && store
                    .bytes(&format!("paper-sources/{key}/finalized-proposal.json"))?
                    .as_deref()
                    == Some(packed(&proposal).as_slice()),
            "original finalized proposal differs",
        )?;
        let (audit_op, audit_raw) =
            completed_operation(parent, "audit", backend, workspace, store)?;
        let audit: Value = serde_json::from_str(&audit_raw)?;
        let disposition = if post_audit { "supported" } else { "revise" };
        ensure(
            audit["reviewer_operation"] == audit_op["key"]
                && audit["disposition"] == disposition
                && parent["audit"] == audit
                && parent["audit_sha256"] == sha(audit_raw.as_bytes()),
            "original independent audit is missing, changed or has a different disposition",
        )?;
        let rejection = if post_audit {
            // Syntax is checked before the SDK's full source audit validation.
            // Check the saved audit's binding and completeness as correction
            // context. The revised proposal still requires fresh native validation.
            whole::original_source_child(parent, store)?;
            let proposal_clauses = arr(&proposal["clauses"]);
            let audit_clauses = arr(&audit["clauses"]);
            ensure(
                parent["validation"].is_null()
                    && parent["candidate_registry"].is_null()
                    && parent["owner_handoff"].is_null()
                    && parent["owner_publication"].is_null()
                    && parent["proof_credit"] == false
                    && audit["schema"] == "mathesis.paper-target-audit.v1"
                    && audit["repository"] == proposal["repository"]
                    && audit["target_id"] == proposal["target_id"]
                    && audit["source_digest"] == proposal["source_digest"]
                    && audit["proposal_digest"] == parent["proposal_sha256"]
                    && audit["omitted_source_clauses"] == json!([])
                    && s(&audit["source_completeness_argument"]).len() >= 100
                    && !proposal_clauses.is_empty()
                    && proposal_clauses.len() == audit_clauses.len()
                    && proposal_clauses.iter().all(|clause| {
                        !s(&clause["id"]).is_empty()
                            && audit_clauses
                                .iter()
                                .filter(|row| {
                                    row["clause"] == clause["id"] && row["verdict"] == "matches"
                                })
                                .count()
                                == 1
                    }),
                "original supported audit binding or preflight state differs",
            )?;
            let error = validate_preparation(parent).err().ok_or_else(|| {
                Error::Invalid("original target now passes native preflight".into())
            })?;
            ensure(
                matches!(error, Error::Invalid(_))
                    && scope_wrapper_rejection(&error.to_string())
                    && parent["last_error"]["message"] == error.to_string(),
                "original deterministic SDK syntax rejection differs",
            )?;
            error.to_string()
        } else {
            let validated = validate_preparation(parent)?;
            ensure(
                parent["validation"] == validated["validation"]
                    && parent["candidate_registry"] == validated["registry"]
                    && validated["validation"]["state"] == "requires_source_revision",
                "original audit rejection validation differs",
            )?;
            "independent source audit requires revision".into()
        };
        (
            rejection,
            json!({"operation":audit_op["key"],"raw":audit_raw,"sha256":audit_op["output_sha256"],"operation_sha256":sha(&packed(&audit_op))}),
        )
    };
    Ok(
        json!({"schema":SCHEMA,"parent_key":parent["key"],"identity":parent["identity"],
        "source_sha256":sha(s(&parent["source_bytes"]).as_bytes()),"registry_sha256":sha(&packed(&parent["registry"])),
        "resources_sha256":parent["resources_sha256"],"whole_paper_sha256":sha(&packed(&parent["whole_paper"])),
        "backend":backend,"workspace":workspace,"profile":op["request"]["profile"],
        "proposal_operation":key,"original_operation_sha256":sha(&packed(&op)),"original_raw":raw,"original_raw_sha256":op["output_sha256"],
        "original_audit":audit_context,"rejection":rejection,"correction":correction}),
    )
}

fn planned(parent: &Value, revision: Value) -> Value {
    let key = sha(&packed(&revision));
    let mut child = json!({"schema": KIND,"kind": KIND,"key":key,"identity":parent["identity"],
        "phase":"awaiting_preparation","registry":parent["registry"],"source_bytes":parent["source_bytes"],
        "resources_sha256":parent["resources_sha256"],"resources":parent["resources"],"proof_credit":false,
        "execution_backend":revision["backend"],"execution_workspace":revision["workspace"],"revision":revision});
    if let Some(profile) = parent.get("preparation_profile") {
        child["preparation_profile"] = profile.clone();
    }
    if let Some(context) = parent.get("whole_paper") {
        child["whole_paper"] = context.clone();
    }
    child
}

fn linked(parent: &Value, child: &Value, store: &mut dyn Checkpoints) -> Result<()> {
    let revision = original_evidence(parent, s(&child["revision"]["correction"]), store)?;
    let expected = planned(parent, revision);
    ensure(
        parent["preparation_revision"] == json!({"schema":LINK,"key":expected["key"]})
            && (child.get("preparation_revision").is_none() || can_correct(child))
            && [
                "schema",
                "kind",
                "key",
                "identity",
                "registry",
                "source_bytes",
                "resources_sha256",
                "resources",
                "whole_paper",
                "preparation_profile",
                "execution_backend",
                "execution_workspace",
                "revision",
            ]
            .iter()
            .all(|f| child[*f] == expected[*f]),
        "selected target correction differs from its original evidence",
    )
}

pub fn revise(parent: &Value, correction: &str, store: &mut dyn Checkpoints) -> Result<Value> {
    ensure(
        store.get(s(&parent["key"]))?.as_ref() == Some(parent),
        "original target checkpoint changed",
    )?;
    if parent.get("revision").is_some() {
        gate(parent, store)?;
    }
    let revision = original_evidence(parent, correction, store)?;
    let proposed = planned(parent, revision);
    if parent["preparation_revision"].is_object() {
        let child = store
            .get(s(&parent["preparation_revision"]["key"]))?
            .ok_or_else(|| {
                Error::Dependency("selected target correction checkpoint missing".into())
            })?;
        linked(parent, &child, store)?;
        ensure(
            child["revision"] == proposed["revision"],
            "a correction has already been selected for this target checkpoint",
        )?;
        return Ok(child);
    }
    ensure(
        parent.get("preparation_revision").is_none(),
        "invalid target correction link",
    )?;
    // Check packet bounds before reserving the correction.
    operation(
        &proposed,
        "proposal",
        s(&proposed["execution_backend"]),
        s(&proposed["execution_workspace"]),
        provider::ORIGIN,
    )?;
    let child = if let Some(saved) = store.get(s(&proposed["key"]))? {
        ensure(saved == proposed, "unlinked target correction changed")?;
        saved
    } else {
        store.create(&proposed)?;
        proposed
    };
    let mut updated = parent.clone();
    updated["preparation_revision"] = json!({"schema":LINK,"key":child["key"]});
    store.save(&updated)?;
    Ok(child)
}

pub fn gate(run: &Value, store: &mut dyn Checkpoints) -> Result<()> {
    if run.get("revision").is_none() {
        ensure(
            run["key"] == sha(&packed(&run["identity"])),
            "original target identity or correction link missing",
        )?;
        if run.get("preparation_revision").is_some() {
            effective(run.clone(), store)?;
        }
        return Ok(());
    }
    ensure(
        run["revision"].is_object(),
        "invalid target correction identity",
    )?;
    let parent = store
        .get(s(&run["revision"]["parent_key"]))?
        .ok_or_else(|| Error::Dependency("original target correction parent missing".into()))?;
    if parent.get("revision").is_some() {
        let root = store
            .get(s(&parent["revision"]["parent_key"]))?
            .ok_or_else(|| Error::Dependency("original target correction root missing".into()))?;
        ensure(
            root.get("revision").is_none(),
            "target correction budget exhausted",
        )?;
        linked(&root, &parent, store)?;
    }
    linked(&parent, run, store)?;
    ensure(
        run["revision_activated"] == true,
        "target correction awaits explicit resume of the selected key",
    )
}

pub fn activate(
    run: &mut Value,
    store: &mut dyn Checkpoints,
    backend: &str,
    workspace: &str,
) -> Result<()> {
    if run.get("revision").is_none() {
        return Ok(());
    }
    ensure(
        run["execution_backend"] == backend
            && run["execution_workspace"] == workspace
            && store.get(s(&run["key"]))?.as_ref() == Some(run),
        "target correction backend/workspace or checkpoint differs",
    )?;
    let mut active = run.clone();
    active["revision_activated"] = json!(true);
    gate(&active, store)?;
    if active != *run {
        store.save(&active)?;
        *run = active;
    }
    Ok(())
}

pub(super) fn effective(original: Value, store: &mut dyn Checkpoints) -> Result<Value> {
    Ok(history(original, store)?.pop().unwrap())
}

pub(super) fn history(original: Value, store: &mut dyn Checkpoints) -> Result<Vec<Value>> {
    ensure(
        original.get("revision").is_none(),
        "target history expects its original checkpoint",
    )?;
    let mut history = vec![original];
    while let Some(link) = history.last().unwrap().get("preparation_revision") {
        ensure(
            link.is_object() && history.len() < 3,
            "invalid target correction link or budget",
        )?;
        let child = store.get(s(&link["key"]))?.ok_or_else(|| {
            Error::Dependency("selected target correction checkpoint missing".into())
        })?;
        linked(history.last().unwrap(), &child, store)?;
        if child["revision_activated"] != true {
            break;
        }
        history.push(child);
    }
    Ok(history)
}

#[cfg(test)]
mod tests;
