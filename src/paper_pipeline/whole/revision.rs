//! Explicit revision selection and activation on the existing checkpoint store.
use super::*;

fn parent_evidence(
    parent: &Value,
    store: &mut dyn Checkpoints,
) -> Result<(Plan, Vec<u8>, Option<Vec<u8>>, Option<Value>)> {
    let plan = saved_plan(parent)?;
    let mechanical = parent["phase"] == "needs_repair" && plan.source_preparation.is_some();
    let after_mechanical =
        parent["phase"] == "requires_source_revision" && plan.can_revise_audit_after_mechanical();
    ensure(
        (parent["phase"] == "requires_source_revision" || mechanical)
            && (plan.revision.is_none() || after_mechanical)
            && parent["children"].as_array().is_some_and(Vec::is_empty)
            && parent["active_child"].is_null(),
        "only a terminal unadvanced original whole-paper revise audit permits one explicit preparation revision",
    )?;
    if after_mechanical {
        gate(parent, store)?;
    }
    let backend = s(&parent["execution_backend"]);
    let workspace = s(&parent["execution_workspace"]);
    ensure(
        matches!(backend, "cma" | "local-codex") && !workspace.is_empty(),
        "original revision backend/workspace pins missing",
    )?;
    let mut originals = Vec::new();
    let mut producer = Value::Null;
    let mut auditor = Value::Null;
    for (stage, name) in [
        (Stage::Proposal, "whole-paper-proposal"),
        (Stage::Audit, "whole-paper-audit"),
    ] {
        if mechanical && stage == Stage::Audit {
            break;
        }
        let key = source::operation_key(&plan, stage);
        let op = store.get(&key)?.ok_or_else(|| {
            Error::Dependency("original completed revision operation missing".into())
        })?;
        let bytes = store.bytes(&output_path(&op, name))?.ok_or_else(|| {
            Error::Dependency(
                "original rejected preparation bytes missing; recover them exactly".into(),
            )
        })?;
        let expected = source::operation(
            &plan,
            stage,
            originals.first().map(Vec::as_slice),
            backend,
            workspace,
            provider::origin(&op),
        )?;
        ensure(
            op["schema"] == expected["schema"]
                && op["kind"] == OPERATION
                && op["key"] == expected["key"]
                && op["identity"] == expected["identity"]
                && op["execution_backend"] == backend
                && op["idempotency_key"] == expected["idempotency_key"]
                && same_paper_request(&op["request"], &expected["request"])?
                && op["phase"] == "awaiting_review"
                && op["output_saved"] == true
                && op["cleanup_complete"] == true
                && op["output_sha256"] == sha(&bytes),
            "original preparation operation is uncertain, incomplete, uncleaned or changed; resume its original handles",
        )?;
        provider::request_bytes(&op)?;
        terminal_receipt(&op, store)?;
        if stage == Stage::Proposal {
            producer = op;
        } else {
            auditor = op;
        }
        originals.push(bytes);
    }
    if mechanical {
        ensure(
            parent["last_error"]["uncertain"] == false
                && parent["handoff"].is_null()
                && parent["proposal_sha256"].is_null()
                && store
                    .get(&source::operation_key(&plan, Stage::Audit))?
                    .is_none(),
            "mechanical producer rejection must precede independent audit",
        )?;
        let proposal = originals.pop().unwrap();
        let rejection = source::validate_proposal(&plan, &proposal)
            .err()
            .ok_or_else(|| {
                Error::Invalid("original producer now passes native validation".into())
            })?;
        ensure(
            matches!(rejection, Error::Invalid(_) | Error::Json(_))
                && parent["last_error"]["message"] == rejection.to_string(),
            "original deterministic rejection differs",
        )?;
        let context = json!({"error":parent["last_error"],"operation_key":producer["key"],"operation_sha256":sha(&packed(&producer)),"output_sha256":producer["output_sha256"]});
        return Ok((plan, proposal, None, Some(context)));
    }
    let audit = originals.pop().unwrap();
    let proposal = originals.pop().unwrap();
    let handoff = source::validate(&plan, &proposal, &audit)?;
    let bytes = packed(&serde_json::to_value(&handoff)?);
    let path = evidence_path(&plan.key, "handoff");
    ensure(
        handoff.audit.disposition == AuditDisposition::Revise
            && handoff.candidates.is_empty()
            && parent["proposal_sha256"] == sha(&proposal)
            && parent["handoff"] == serde_json::to_value(handoff)?
            && parent["handoff_sha256"] == sha(&bytes)
            && parent["handoff_path"] == path
            && store.bytes(&path)?.as_deref() == Some(bytes.as_slice()),
        "original rejected handoff or raw evidence differs",
    )?;
    let evidence=after_mechanical.then(||json!({"producer_operation_sha256":sha(&packed(&producer)),"auditor_operation_sha256":sha(&packed(&auditor)),"proposal_output_sha256":producer["output_sha256"],"audit_output_sha256":auditor["output_sha256"],"handoff_sha256":parent["handoff_sha256"]}));
    Ok((plan, proposal, Some(audit), evidence))
}

fn linked(
    parent: &Value,
    child: &Value,
    original: &Plan,
    proposal: &[u8],
    audit: Option<&[u8]>,
    rejection: Option<&Value>,
) -> Result<()> {
    let plan = saved_plan(child)?;
    let revision = plan.revision.as_ref().ok_or_else(|| {
        Error::Invalid("linked preparation revision has no original evidence".into())
    })?;
    let link = &parent["preparation_revision"];
    ensure(
        link["schema"] == "mathesis.whole-paper-revision-link.v1"
            && link["key"] == child["key"]
            && link["plan_sha256"] == sha(&packed(&child["plan"]))
            && revision.parent.as_ref() == original
            && revision.proposal_sha256 == sha(proposal)
            && (if audit.is_some() {
                revision.audit_repair_evidence.as_ref() == rejection
                    && revision.mechanical_rejection.is_none()
            } else {
                revision.mechanical_rejection.as_ref() == rejection
                    && revision.audit_repair_evidence.is_none()
            })
            && audit.map(sha).unwrap_or_default() == revision.audit_sha256
            && child["execution_backend"] == parent["execution_backend"]
            && child["execution_workspace"] == parent["execution_workspace"]
            && child["published_source"] == parent["published_source"],
        "preparation revision is not the parent's exact selected child",
    )
}

/// Create/select one revised plan without provider calls. The original run only
/// gains a child link, fenced by the existing store's observed-parent save.
pub fn revise(parent: &Value, store: &mut dyn Checkpoints) -> Result<Value> {
    ensure(
        store.get(s(&parent["key"]))?.as_ref() == Some(parent),
        "original checkpoint changed; reread it before selecting a revision",
    )?;
    let (original, proposal, audit, rejection) = parent_evidence(parent, store)?;
    if parent["preparation_revision"].is_object() {
        let child = store
            .get(s(&parent["preparation_revision"]["key"]))?
            .ok_or_else(|| {
                Error::Dependency("selected revision checkpoint missing; recover it exactly".into())
            })?;
        linked(
            parent,
            &child,
            &original,
            &proposal,
            audit.as_deref(),
            rejection.as_ref(),
        )?;
        return Ok(child);
    }
    ensure(
        parent["preparation_revision"].is_null(),
        "invalid preparation revision link",
    )?;
    let revised_plan = match (audit, rejection) {
        (Some(audit), Some(evidence)) => {
            source::revise_after_mechanical(&original, &proposal, &audit, evidence)?
        }
        (Some(audit), None) => source::revise_plan(&original, &proposal, &audit)?,
        (None, Some(rejection)) => {
            source::revise_rejected_proposal(&original, &proposal, rejection)?
        }
        (None, None) => return Err(Error::Invalid("missing revision evidence".into())),
    };
    // Check the unchanged native invocation bound before reserving the only
    // revision. Never create an unusable link by truncating original evidence.
    source::operation(
        &revised_plan,
        Stage::Proposal,
        None,
        s(&parent["execution_backend"]),
        s(&parent["execution_workspace"]),
        provider::ORIGIN,
    )?;
    let mut planned = start(revised_plan)?;
    for field in [
        "execution_backend",
        "execution_workspace",
        "published_source",
    ] {
        if let Some(value) = parent.get(field) {
            planned[field] = value.clone();
        }
    }
    let child = if let Some(saved) = store.get(s(&planned["key"]))? {
        // A crash may have created the child before linking the parent. That
        // unactivated original must be recovered, never replaced or executed.
        ensure(
            saved == planned,
            "unlinked preparation revision has changed; recover its original checkpoint",
        )?;
        saved
    } else {
        store.create(&planned)?;
        planned
    };
    let mut updated = parent.clone();
    updated["preparation_revision"] = json!({"schema":"mathesis.whole-paper-revision-link.v1",
        "key":child["key"],"plan_sha256":sha(&packed(&child["plan"]))});
    // Ledger's held-value fence refuses a racing parent update. An unlinked
    // loser is harmless: gate() prevents its provider admission.
    store.save(&updated)?;
    Ok(child)
}

pub(super) fn gate(run: &Value, store: &mut dyn Checkpoints) -> Result<()> {
    let plan = saved_plan(run)?;
    let Some(revision) = &plan.revision else {
        return Ok(());
    };
    let parent = store
        .get(&revision.parent.key)?
        .ok_or_else(|| Error::Dependency("original revision parent missing".into()))?;
    let (original, proposal, audit, rejection) = parent_evidence(&parent, store)?;
    linked(
        &parent,
        run,
        &original,
        &proposal,
        audit.as_deref(),
        rejection.as_ref(),
    )?;
    ensure(
        run["revision_activated"] == true,
        "preparation revision awaits explicit paper-pipeline resume; status/deployment/reconciliation does not activate it",
    )
}

/// Only the explicit CLI resume calls this. Selection/status/reconciliation
/// cannot activate a newly prepared revision or spend another provider call.
pub fn activate_revision(run: &mut Value, store: &mut dyn Checkpoints) -> Result<()> {
    let plan = saved_plan(run)?;
    if plan.revision.is_none() {
        return Ok(());
    }
    ensure(
        store.get(s(&run["key"]))?.as_ref() == Some(run),
        "revision checkpoint changed; reread the original revision",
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
