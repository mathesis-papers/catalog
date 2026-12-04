//! Full-source entry to the existing paper pipeline. Discovery is not admission.
//! This coordinator stores only its plan/handoff and links to original per-target
//! jobs; stage_output_with remains the sole provider/recovery/capacity path.
use super::*;
use crate::whole_paper::{self as source, AuditDisposition, Handoff, Input, Plan, Stage};
use std::collections::BTreeSet;

pub const KIND: &str = "mathesis.whole-paper-pipeline.v1";

mod export;
pub mod owner_stage;
pub mod publication;
mod revision;
pub use export::export;
pub use revision::{activate_revision, revise};

pub fn resources() -> Result<Value> {
    source::resources(&super::resources())
}

pub fn plan(repo: &Path, input: &Input) -> Result<Value> {
    let plan = source::plan(repo, input, &super::resources())?;
    preparation("paper-registry", json!({"registry":plan.registry}))?;
    start(plan)
}

/// Also used by tests/immutable loaders. No admission is inferred here; every
/// child still uses the existing owner-registry and source-review validator.
pub fn start(plan: Plan) -> Result<Value> {
    source::validate_plan(&plan)?;
    Ok(json!({"schema":KIND,"kind":KIND,"key":plan.key,"plan":plan,
        "phase":"awaiting_preparation","children":[],"proof_credit":false}))
}

pub(super) fn saved_plan(run: &Value) -> Result<Plan> {
    let plan: Plan = serde_json::from_value(run["plan"].clone())?;
    source::validate_plan(&plan)?;
    ensure(
        run["kind"] == KIND && run["schema"] == KIND && run["key"] == plan.key,
        "saved whole-paper plan/identity differs",
    )?;
    Ok(plan)
}

fn evidence_path(key: &str, name: &str) -> String {
    format!("whole-paper/{key}/{name}.json")
}

fn child_context(
    plan: &Plan,
    handoff: &Handoff,
    candidate: &source::Candidate,
    path: &str,
    digest: &Value,
) -> Result<Value> {
    let mut context = json!({"plan_key":plan.key,"handoff_sha256":digest,
        "handoff_path":path,"candidate":candidate,"inventory":handoff.inventory,
        "scope":"Discovery only; preserve exact prerequisites and original credit. No target/source/proof admission."});
    if let Some(claimed_uses) = &handoff.claimed_uses {
        context["claimed_uses"] = serde_json::to_value(claimed_uses)?;
    }
    Ok(context)
}

/// Reconstruct the original source-first candidate from its durable parent and
/// independently audited handoff. Used only for post-audit target correction.
pub(super) fn original_source_child(child: &Value, store: &mut dyn Checkpoints) -> Result<()> {
    let key = s(&child["identity"]["source_preparation"]["plan_key"]);
    let parent = store.get(key)?.ok_or_else(|| {
        Error::Dependency("source-first target's whole-paper checkpoint missing".into())
    })?;
    let plan = saved_plan(&parent)?;
    revision::gate(&parent, store)?;
    let plan_bytes = packed(&serde_json::to_value(&plan)?);
    ensure(
        plan.key == key
            && plan.source_preparation.is_some()
            && store.bytes(&evidence_path(key, "plan"))?.as_deref() == Some(plan_bytes.as_slice())
            && (child["preparation_revision"].is_object()
                || parent["active_child"] == child["key"]),
        "source-first target lacks its original active whole-paper plan",
    )?;
    let (handoff, _) = publication::whole_outputs(&parent, &plan, store)?;
    let entry = s(&child["whole_paper"]["candidate"]["entry_id"]);
    let candidate = handoff
        .candidates
        .iter()
        .find(|c| entry == c.entry_id)
        .ok_or_else(|| {
            Error::Invalid("source-first correction has no original audited candidate".into())
        })?;
    let links: Vec<_> = arr(&parent["children"])
        .iter()
        .filter(|link| link["entry_id"] == entry)
        .collect();
    ensure(
        links.len() == 1
            && links[0]["key"] == child["key"]
            && links[0]["intake"] == child["identity"]["intake"],
        "source-first target's original child link differs",
    )?;
    let context = child_context(
        &plan,
        &handoff,
        candidate,
        s(&parent["handoff_path"]),
        &parent["handoff_sha256"],
    )?;
    let mut intake: Intake = serde_json::from_value(candidate.intake.clone())?;
    intake.base_revision = plan.input.base_revision.clone();
    let original = plan
        .sources
        .iter()
        .find(|source| source.member.path == intake.source.path)
        .ok_or_else(|| {
            Error::Invalid("source-first target lost its original manuscript member".into())
        })?;
    let expected = super::independent_plan(&intake, original.text.clone(), &plan, context)?;
    ensure(
        [
            "key",
            "identity",
            "whole_paper",
            "registry",
            "preparation_profile",
            "source_bytes",
            "resources",
            "resources_sha256",
        ]
        .iter()
        .all(|field| child[*field] == expected[*field]),
        "source-first target differs from its original whole-paper handoff",
    )
}

/// Keep a V2 child's selected source conclusion attached to its generated
/// proposition. File identity alone cannot distinguish two results in one
/// paper. This checks byte coverage only; the independent source auditor must
/// still decide whether the Lean proposition faithfully expresses those bytes.
pub(super) fn selected_conclusion(run: &Value, proposal: &Value) -> Result<()> {
    let context = &run["whole_paper"];
    if context["inventory"]["schema"] != "mathesis.whole-paper-decomposition.v2" {
        // Original single-target/V1 jobs retain their saved validation contract.
        return Ok(());
    }
    let candidate: source::Candidate = serde_json::from_value(context["candidate"].clone())?;
    let inventory: source::Decomposition = serde_json::from_value(context["inventory"].clone())?;
    let entry = inventory
        .entries
        .iter()
        .find(|entry| entry.id == candidate.entry_id)
        .ok_or_else(|| Error::Invalid("V2 child has no selected source entry".into()))?;
    let brief = entry
        .brief
        .as_ref()
        .ok_or_else(|| Error::Invalid("V2 child lacks its selected source brief".into()))?;
    let input = &run["identity"]["intake"];
    ensure(
        candidate.intake["target_id"] == input["target_id"]
            && candidate.intake["source"] == input["source"],
        "V2 child changed its selected source/target identity",
    )?;
    let manuscript = s(&run["source_bytes"]);
    let excerpts: Vec<_> = arr(&proposal["clauses"])
        .iter()
        .filter(|clause| clause["source"] == "source.md")
        .map(|clause| s(&clause["excerpt"]))
        .filter(|excerpt| !excerpt.is_empty())
        .collect();
    ensure(
        !brief.conclusions.clauses.is_empty(),
        "V2 child has no selected conclusion anchors",
    )?;
    for id in &brief.conclusions.clauses {
        let bound = candidate
            .clauses
            .get(id)
            .ok_or_else(|| Error::Invalid("V2 child lost a selected conclusion anchor".into()))?;
        ensure(
            bound.source.revision == s(&input["source"]["revision"])
                && bound.source.path == s(&input["source"]["path"])
                && bound.source.sha256 == s(&input["source"]["sha256"])
                && !bound.quote.is_empty()
                && bound.quote.len() <= 60000
                && manuscript.get(bound.start..bound.end) == Some(bound.quote.as_str())
                && sha(bound.quote.as_bytes()) == bound.quote_sha256,
            "V2 child's selected conclusion differs from its pinned source",
        )?;
        // Bound memory by the selected source clause, rather than collecting
        // every occurrence of possibly tiny excerpts in a long manuscript.
        let mut covered = vec![false; bound.end - bound.start];
        for excerpt in &excerpts {
            for (start, _) in manuscript.match_indices(*excerpt) {
                let end = (start + excerpt.len()).min(bound.end);
                let start = start.max(bound.start);
                if start < end {
                    covered[start - bound.start..end - bound.start].fill(true);
                }
            }
        }
        ensure(
            covered.iter().all(|covered| *covered),
            "V2 target proposal omits selected conclusion source bytes; preserve the original output and repair the explicit intake",
        )?;
    }
    Ok(())
}

pub fn outcome(run: &Value) -> Result<Outcome> {
    let mut evidence = json!({"plan_path":evidence_path(s(&run["key"]),"plan"),
        "plan_sha256":sha(&packed(&run["plan"])),"operations":run["operations"],
        "handoff_path":run["handoff_path"],"handoff_sha256":run["handoff_sha256"],
        "handoff":run["handoff"],"candidate_order":run["candidate_order"],
        "children":run["children"],"active_child":run["active_child"],"last_error":run["last_error"]});
    if run["preparation_revision"].is_object() {
        evidence["preparation_revision"] = run["preparation_revision"].clone();
    }
    if run["plan"]["revision"].is_object() {
        evidence["revision_parent_key"] = run["plan"]["revision"]["parent"]["key"].clone();
        evidence["revision_activated"] = json!(run["revision_activated"] == true);
    }
    Ok(Outcome {
        schema: KIND.into(),
        key: s(&run["key"]).into(),
        state: serde_json::from_value(run["phase"].clone())?,
        repair: s(&run["repair"]).into(),
        evidence,
        proof_credit: false,
    })
}

/// Reflect the existing owner-maintenance operation without claiming owner
/// authentication or advancing another candidate before publication.
pub fn observe_child(run: &mut Value, child: &Value, store: &mut dyn Checkpoints) -> Result<()> {
    ensure(
        run["active_child"] == child["key"],
        "not the active original candidate",
    )?;
    let result = super::outcome(child)?;
    let links = run["children"]
        .as_array_mut()
        .ok_or_else(|| Error::Invalid("invalid child links".into()))?;
    let link = links
        .iter_mut()
        .find(|c| c["effective_key"].as_str().unwrap_or(s(&c["key"])) == child["key"])
        .ok_or_else(|| Error::Invalid("missing original candidate link".into()))?;
    let original = store
        .get(s(&link["key"]))?
        .ok_or_else(|| Error::Dependency("original candidate checkpoint missing".into()))?;
    ensure(
        super::revision::effective(original, store)? == *child,
        "candidate observation differs from the active correction history",
    )?;
    link["outcome"] = serde_json::to_value(&result)?;
    phase(
        run,
        result.state,
        &format!("Original candidate {}: {}", result.key, result.repair),
    )
}

/// Topological traversal includes supporting/reused entries. Filtering only
/// after traversal preserves dependencies through noncandidate intermediates.
fn candidate_order(handoff: &Handoff) -> Vec<String> {
    if let Some(selection) = &handoff.inventory.selection {
        let mut remaining: BTreeMap<_, _> = handoff
            .inventory
            .entries
            .iter()
            .map(|entry| (entry.id.clone(), entry))
            .collect();
        let mut seen = BTreeSet::new();
        let mut order = Vec::new();
        while let Some(id) = remaining
            .values()
            .filter(|entry| entry.dependencies.iter().all(|dep| seen.contains(dep)))
            .min_by_key(|entry| {
                (
                    selection
                        .get(&entry.id)
                        .map(|row| row.priority)
                        .unwrap_or(0),
                    &entry.id,
                )
            })
            .map(|entry| entry.id.clone())
        {
            remaining.remove(&id);
            if selection.contains_key(&id) {
                order.push(id.clone());
            }
            seen.insert(id);
        }
        return order;
    }
    fn visit(id: &str, h: &Handoff, seen: &mut BTreeSet<String>, order: &mut Vec<String>) {
        if !seen.insert(id.into()) {
            return;
        }
        let entry = h.inventory.entries.iter().find(|e| e.id == id).unwrap();
        for dependency in &entry.dependencies {
            visit(dependency, h, seen, order);
        }
        if h.candidates.iter().any(|c| c.entry_id == id) {
            order.push(id.into());
        }
    }
    let mut seen = BTreeSet::new();
    let mut order = Vec::new();
    for entry in &handoff.inventory.entries {
        visit(&entry.id, handoff, &mut seen, &mut order);
    }
    order
}

fn operations(plan: &Plan, store: &mut dyn Checkpoints) -> Result<Value> {
    let mut rows = Vec::new();
    for (stage, name) in [
        (Stage::Proposal, "whole-paper-proposal"),
        (Stage::Audit, "whole-paper-audit"),
    ] {
        if let Some(op) = store.get(&source::operation_key(plan, stage))? {
            rows.push(json!({"stage":name,"key":op["key"],"phase":op["phase"],
                "output_sha256":op["output_sha256"],"local_receipt":op["local_receipt"],
                "lifecycle_id":op["lifecycle_id"],"agent_id":op["agent_id"],
                "cleanup_complete":op["cleanup_complete"],"cleanup_error":op["cleanup_error"]}));
        }
    }
    Ok(json!(rows))
}

pub fn advance(
    run: &mut Value,
    repo: Option<&Path>,
    store: &mut dyn Checkpoints,
    provider: Option<&mut dyn Provider>,
    execution: &Execution<'_>,
) -> Result<Outcome> {
    advance_with_planner(run, store, provider, execution, |intake| {
        super::plan(repo.ok_or_else(|| Error::Dependency(
            "--paper-repository required to read the next immutable candidate registry/source; retain the original whole-paper run".into()))?, intake)
    })
}

fn advance_with_planner(
    run: &mut Value,
    store: &mut dyn Checkpoints,
    mut provider: Option<&mut dyn Provider>,
    execution: &Execution<'_>,
    mut planner: impl FnMut(&Intake) -> Result<Value>,
) -> Result<Outcome> {
    revision::gate(run, store)?;
    if run["preparation_revision"].is_object()
        && run["plan"]["source_preparation"].is_object()
        && run["phase"] == "needs_repair"
    {
        return outcome(run);
    }
    let plan = saved_plan(run)?;
    let result = (|| -> Result<()> {
        if run["execution_backend"].is_null() {
            run["execution_backend"] = json!(execution.backend);
            run["execution_workspace"] = json!(execution.workspace);
        }
        ensure(
            run["execution_backend"] == execution.backend
                && run["execution_workspace"] == execution.workspace,
            "resume with the original provider/workspace; do not change saved operations",
        )?;
        store.preserve(
            run,
            &evidence_path(&plan.key, "plan"),
            &packed(&serde_json::to_value(&plan)?),
        )?;
        phase(
            run,
            Phase::AwaitingPreparation,
            "Resume original full-source producer; no source admission has occurred.",
        )?;
        // Read saved originals even after handoff: request/byte bindings and
        // cleanup use the same adapter. Never start another author on recovery.
        let Some(proposal) = stage_output_with(
            &source::operation_key(&plan, Stage::Proposal),
            "whole-paper-proposal",
            &plan.resources["execution_policy"],
            &mut provider,
            store,
            execution,
            |origin| {
                source::operation(
                    &plan,
                    Stage::Proposal,
                    None,
                    execution.backend,
                    execution.workspace,
                    origin,
                )
            },
        )?
        else {
            return Ok(());
        };
        source::validate_proposal(&plan, &proposal)?;
        run["proposal_sha256"] = json!(sha(&proposal));
        phase(
            run,
            Phase::AwaitingAudit,
            "Resume the separate original full-source auditor; discovery does not admit targets.",
        )?;
        store.save(run)?;
        let Some(audit) = stage_output_with(
            &source::operation_key(&plan, Stage::Audit),
            "whole-paper-audit",
            &plan.resources["execution_policy"],
            &mut provider,
            store,
            execution,
            |origin| {
                source::operation(
                    &plan,
                    Stage::Audit,
                    Some(&proposal),
                    execution.backend,
                    execution.workspace,
                    origin,
                )
            },
        )?
        else {
            return Ok(());
        };
        let handoff = source::validate(&plan, &proposal, &audit)?;
        let handoff_bytes = packed(&serde_json::to_value(&handoff)?);
        let path = evidence_path(&plan.key, "handoff");
        if !run["handoff"].is_null() {
            ensure(
                run["handoff"] == serde_json::to_value(&handoff)?
                    && run["handoff_sha256"] == sha(&handoff_bytes)
                    && run["handoff_path"] == path,
                "saved whole-paper handoff differs from original provider bytes",
            )?;
        }
        run["handoff"] = serde_json::to_value(&handoff)?;
        run["handoff_sha256"] = json!(sha(&handoff_bytes));
        run["handoff_path"] = json!(path);
        store.preserve(run, &path, &handoff_bytes)?;
        if handoff.audit.disposition == AuditDisposition::Revise {
            ensure(
                arr(&run["children"]).is_empty(),
                "revise cannot retain advancing candidates",
            )?;
            let repair = if plan.can_revise_audit_after_mechanical() {
                "The mechanical producer correction is complete. This real independent revise audit permits one explicit mathematical audit correction after cleanup; preserve the original source and complete evidence chain."
            } else if plan.revision.is_some() {
                "Read the retained revised preparation and independent audit. Its one explicit preparation revision is exhausted; no candidate advances or automatic author replay occurs. Repair the source/input explicitly."
            } else if plan.resources["schema"] == "mathesis.whole-paper-resources.v2" {
                "Read the complete retained inventory/audit and omitted clauses. No candidate advances. After both original operations complete cleanup, paper-pipeline revise may select one explicit preparation correction without changing the manuscript; resume its returned new key explicitly. Original operations are never replayed."
            } else {
                "Read the complete retained inventory/audit and omitted clauses. No candidate advances. Revise the source/input explicitly; do not replay the original provider operations."
            };
            phase(run, Phase::RequiresSourceRevision, repair)?;
            return Ok(());
        }
        let independent = plan.source_preparation.is_some();
        phase(
            run,
            Phase::AwaitingCandidateIntake,
            if independent {
                "Prepare candidate propositions in audited priority and prerequisite order through the existing independent source-audit stages."
            } else {
                "Advance candidates in prerequisite order through the existing per-target source audit, protected owner maintenance, pinned CI and publisher discovery."
            },
        )?;
        let order = candidate_order(&handoff);
        run["candidate_order"] = json!(order);
        let mut base = plan.input.base_revision.clone();
        let mut completed = Vec::<Value>::new();
        for entry_id in &order {
            let candidate = handoff
                .candidates
                .iter()
                .find(|c| &c.entry_id == entry_id)
                .unwrap();
            let context = child_context(&plan, &handoff, candidate, &path, &run["handoff_sha256"])?;
            let existing: Vec<_> = arr(&run["children"])
                .iter()
                .filter(|c| c["entry_id"] == *entry_id)
                .cloned()
                .collect();
            ensure(existing.len() <= 1, "duplicate whole-paper child linkage")?;
            let mut child = if let Some(link) = existing.first() {
                let child = store.get(s(&link["key"]))?.ok_or_else(|| {
                    Error::Dependency(
                        "original candidate checkpoint absent; recover it, do not replace it"
                            .into(),
                    )
                })?;
                let mut intake = candidate.intake.clone();
                intake["base_revision"] = json!(base);
                ensure(
                    child["kind"] == super::KIND
                        && child["identity"]["intake"] == intake
                        && child["whole_paper"] == context
                        && link["intake"] == intake,
                    "saved candidate source/base/handoff linkage differs",
                )?;
                child
            } else {
                let mut intake: Intake = serde_json::from_value(candidate.intake.clone())?;
                // Only a preceding child's validated existing publication can
                // advance the registry base. Original handoff remains immutable.
                intake.base_revision = base.clone();
                let original_source = plan
                    .sources
                    .iter()
                    .find(|source| source.member.path == intake.source.path)
                    .unwrap()
                    .text
                    .clone();
                let mut planned = if independent {
                    super::independent_plan(&intake, original_source, &plan, context.clone())?
                } else {
                    planner(&intake)?
                };
                // A delayed candidate inherits this run's retained execution
                // policy, even if the catalog default changed since discovery.
                planned["resources"] = plan.resources["execution_policy"].clone();
                planned["resources_sha256"] = json!(sha(&packed(&planned["resources"])));
                ensure(
                    planned["kind"] == super::KIND
                        && planned["identity"]["intake"] == serde_json::to_value(&intake)?
                        && planned["source_bytes"]
                            == plan
                                .sources
                                .iter()
                                .find(|s| s.member.path == intake.source.path)
                                .unwrap()
                                .text
                        && (independent
                            || planned["registry"]["environment"] == plan.registry["environment"]),
                    "candidate plan changed original source, intake or pinned environment",
                )?;
                if !independent {
                    for (id, original) in object(&plan.registry["targets"])? {
                        for field in ["target_digest", "source", "kind"] {
                            ensure(
                                planned["registry"]["targets"][id][field] == original[field],
                                "candidate registry changed an original target binding",
                            )?;
                        }
                    }
                    for prior in &completed {
                        let id = s(&prior["identity"]["intake"]["target_id"]);
                        ensure(
                            planned["registry"]["targets"][id]["target_digest"]
                                == prior["proposal"]["target"]["target_digest"]
                                && planned["registry"]["targets"][id]["source"]
                                    == prior["identity"]["intake"]["source"],
                            "next candidate registry omits/changes preceding published target",
                        )?;
                    }
                }
                planned["whole_paper"] = context;
                let child = if let Some(saved) = store.get(s(&planned["key"]))? {
                    ensure(
                        saved["kind"] == super::KIND
                            && saved["identity"] == planned["identity"]
                            && saved["source_bytes"] == planned["source_bytes"]
                            && saved["whole_paper"] == planned["whole_paper"],
                        "original candidate checkpoint has different provenance",
                    )?;
                    saved
                } else {
                    store.save(&planned)?;
                    planned
                };
                run["children"].as_array_mut().ok_or_else(|| Error::Invalid("invalid child links".into()))?
                    .push(json!({"entry_id":entry_id,"key":child["key"],"intake":child["identity"]["intake"],
                        "dependency_entries":candidate.dependency_entries}));
                store.save(run)?;
                child
            };
            let original_key = child["key"].clone();
            let mut history = super::revision::history(child, store)?;
            child = history.pop().unwrap();
            let link = run["children"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|link| link["entry_id"] == *entry_id)
                .unwrap();
            if link.get("effective_key").is_some() {
                ensure(
                    child["key"] != original_key
                        && (link["effective_key"] == child["key"]
                            || history
                                .get(1)
                                .is_some_and(|previous| link["effective_key"] == previous["key"])),
                    "original candidate correction link changed or deactivated",
                )?;
                link["effective_key"] = child["key"].clone();
            } else if child["key"] != original_key {
                link["original_outcome"] = link["outcome"].clone();
                link["effective_key"] = child["key"].clone();
            }
            run["active_child"] = child["key"].clone();
            store.save(run)?;
            let state = if let Some(ref mut p) = provider {
                super::advance(&mut child, store, Some(&mut **p), execution)?
            } else {
                super::advance(&mut child, store, None, execution)?
            };
            for link in run["children"].as_array_mut().unwrap() {
                if link["entry_id"] == *entry_id {
                    link["outcome"] = serde_json::to_value(&state)?;
                }
            }
            if independent {
                if state.state != Phase::Prepared {
                    phase(run,state.state,&format!("Candidate {entry_id}, original key {}: {} Resume the original whole-paper key to continue preparation.",state.key,state.repair))?;
                    return Ok(());
                }
                completed.push(child);
                continue;
            }
            if state.state != Phase::Published {
                phase(run,state.state,&format!("Candidate {entry_id}, original key {}: {} Resume this whole-paper key for preparation/maintenance; use paper-pipeline publish with the child key for existing owner/CI/discovery gates.",state.key,state.repair))?;
                return Ok(());
            }
            ensure(
                matches!(
                    s(&child["publication"]["state"]),
                    "ready" | "verified" | "disproved"
                ),
                "preceding candidate publication has a source conflict; repair original admission",
            )?;
            base = s(&child["publication"]["registry_revision"]).into();
            full_sha(&base)?;
            completed.push(child);
        }
        run["active_child"] = Value::Null;
        if independent {
            return phase(run,Phase::Prepared,"The complete source inventory and original independently audited candidate propositions are prepared. Inspect all gaps and auxiliary evidence; owner admission, elaboration and publication are separate.");
        }
        phase(run,Phase::CandidateIntakeComplete,"All supported candidates passed through the existing per-target publication route, or the complete inventory has no candidates. Inspect retained incomplete/uncertain entries; this is not a whole-paper proof/coverage or credit claim.")
    })();
    if let Err(error) = result {
        let uncertain = matches!(
            error,
            Error::Uncertain(_)
                | Error::Retryable(_)
                | Error::Http {
                    status: 404 | 408 | 429 | 500 | 502 | 503 | 504,
                    ..
                }
        );
        phase(run,if uncertain {Phase::ProviderUncertain} else {Phase::NeedsRepair},
            "Inspect original plan/request/output/receipts and candidate links. Resume this same key/handles after repair; never regenerate an uncertain author or authenticate an owner from model output.")?;
        run["last_error"] = json!({"message":error.to_string(),"at":now(),"uncertain":uncertain});
    }
    run["operations"] = operations(&plan, store)?;
    store.save(run)?;
    outcome(run)
}

#[cfg(test)]
mod tests;
