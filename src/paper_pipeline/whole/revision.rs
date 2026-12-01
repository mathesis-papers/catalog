//! Explicit revision selection and activation on the existing checkpoint store.
use super::*;

fn terminal_receipt(op: &Value, store: &mut dyn Checkpoints) -> Result<()> {
    if op["execution_backend"] == "cma" {
        provider::identifier(s(&op["lifecycle_id"]))?;
        provider::identifier(s(&op["agent_id"]))?;
        provider::artifact_prefix(op)?;
        return Ok(());
    }
    let key = s(&op["key"]);
    let events = store
        .bytes(&format!("paper-sources/{key}/events.jsonl"))?
        .ok_or_else(|| Error::Dependency("original completed local events missing".into()))?;
    let errors = store
        .bytes(&format!("paper-sources/{key}/stderr.log"))?
        .ok_or_else(|| Error::Dependency("original local stderr missing".into()))?;
    let mut thread = None;
    let mut completed = false;
    for line in events
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let row: Value = serde_json::from_slice(line)?;
        if row["type"] == "thread.started" {
            thread = row["thread_id"].as_str().map(str::to_owned);
        }
        completed |= row["type"] == "turn.completed";
    }
    let receipt = &op["local_receipt"];
    ensure(
        events.len() <= 8 * 1024 * 1024
            && errors.len() <= 256 * 1024
            && op["local_started"] == true
            && (op["local_exit_code"].is_null() || op["local_exit_code"] == 0)
            && completed
            && thread.is_some()
            && receipt["thread_id"].as_str() == thread.as_deref()
            && receipt["events_sha256"] == sha(&events)
            && receipt["stderr_sha256"] == sha(&errors)
            && receipt["model_requested"] == op["request"]["profile"]["model"]
            && receipt["reasoning_effort_requested"]
                == op["request"]["profile"]["reasoning_effort"],
        "original local completion receipt differs or is uncertain; retain its original operation",
    )
}

fn parent_evidence(
    parent: &Value,
    store: &mut dyn Checkpoints,
) -> Result<(Plan, Vec<u8>, Vec<u8>)> {
    let plan = saved_plan(parent)?;
    ensure(
        parent["phase"] == "requires_source_revision"
            && plan.revision.is_none()
            && parent["children"].as_array().is_some_and(Vec::is_empty)
            && parent["active_child"].is_null(),
        "only a terminal unadvanced original whole-paper revise audit permits one explicit preparation revision",
    )?;
    let backend = s(&parent["execution_backend"]);
    let workspace = s(&parent["execution_workspace"]);
    ensure(
        matches!(backend, "cma" | "local-codex") && !workspace.is_empty(),
        "original revision backend/workspace pins missing",
    )?;
    let mut originals = Vec::new();
    for (stage, name) in [
        (Stage::Proposal, "whole-paper-proposal"),
        (Stage::Audit, "whole-paper-audit"),
    ] {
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
        originals.push(bytes);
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
    Ok((plan, proposal, audit))
}

fn linked(parent: &Value, child: &Value, original: &Plan) -> Result<()> {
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
    let (original, proposal, audit) = parent_evidence(parent, store)?;
    if parent["preparation_revision"].is_object() {
        let child = store
            .get(s(&parent["preparation_revision"]["key"]))?
            .ok_or_else(|| {
                Error::Dependency("selected revision checkpoint missing; recover it exactly".into())
            })?;
        linked(parent, &child, &original)?;
        return Ok(child);
    }
    ensure(
        parent["preparation_revision"].is_null(),
        "invalid preparation revision link",
    )?;
    let revised_plan = source::revise_plan(&original, &proposal, &audit)?;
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
    let (original, _, _) = parent_evidence(&parent, store)?;
    linked(&parent, run, &original)?;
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
