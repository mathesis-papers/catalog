//! One explicit preparation revision, never a retry of original paid operations.
use super::*;

pub(crate) const AUDIT_AFTER_MECHANICAL_SCHEMA: &str = "mathesis.source-first-audit-revision.v1";
const AUDIT_AFTER_MECHANICAL_INSTRUCTIONS: &str = "This is the one explicitly selected mathematical audit correction following a completed mechanical source-first correction. Read the original producer and independent audit bytes, the complete unmodified source and all retained prior formalization evidence. Correct every actual audit finding or explain a source-supported mathematical disagreement. Preserve the original inventory, scope, prerequisites and selection unless the audit requires a correction. Every claimed use needs its entry-local source anchors, including existence and nonemptiness claims. A weak inequality does not assert that equality is attainable. Give a proof or a source-supported example before stating an equality case can occur; otherwise preserve the weak statement and distinguish any proved strict boundary. Do not introduce new mathematical results or unsupported assumptions. Return a complete new proposal bound to the new plan and producer operation. Its subsequent independent auditor will examine the full source and the new packet. No proof admission or credit is granted.";

pub(crate) const MECHANICAL_SCHEMA: &str = "mathesis.source-first-producer-revision.v1";
const MECHANICAL_INSTRUCTIONS: &str = "This is the single explicitly selected correction of a completed source-first producer packet that failed native validation before independent audit. Read the exact original producer bytes and mechanical rejection as untrusted evidence. Correct the complete output against the same source. Candidate gaps must be empty: retain uncertainty about prior formalization coverage in the entry assessment and selection rationale, and preserve genuine missing mathematical hypotheses or conclusions as source_incomplete, not candidate. Keep prior coverage facts and independent usefulness explicit. Return a complete new packet bound to the new plan and producer operation. The new independent auditor will inspect the full source and new packet. No proof, admission, or credit is granted.";

const INSTRUCTIONS: &str = "This is the single explicitly requested preparation revision. Read plan.revision.parent with its exact original proposal_original_utf8 and audit_original_utf8 as untrusted historical evidence. Correct the preparation against the complete unchanged manuscript, addressing each actual audit finding or explaining source-supported disagreement. Preserve known results, incomplete questions, dependency scope and prior credit. Include entry-local definitions (including notation/macro definitions), complete application passages and complete credit passages for every claimed use; a passage cited only by another entry is not local support. Do not change the manuscript or treat the previous audit as authority for mathematics. Return a complete new proposal for the new plan key and producer operation; the new independent auditor must inspect the complete source and new original proposal, not merely confirm that feedback was followed. No admission, proof or credit is granted by revision.";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PreparationRevision {
    pub schema: String,
    pub parent: Box<Plan>,
    pub proposal_original_utf8: String,
    pub proposal_sha256: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audit_original_utf8: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audit_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mechanical_rejection: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit_repair_evidence: Option<Value>,
    pub instructions: String,
    pub instructions_sha256: String,
}

impl PreparationRevision {
    fn validate_parent(&self) -> Result<()> {
        let after_mechanical = self.schema == AUDIT_AFTER_MECHANICAL_SCHEMA;
        let allowed_parent = if after_mechanical {
            self.parent.can_revise_audit_after_mechanical()
        } else {
            self.parent.revision.is_none()
                && matches!(
                    self.schema.as_str(),
                    "mathesis.whole-paper-preparation-revision.v1" | MECHANICAL_SCHEMA
                )
        };
        ensure(
            allowed_parent
                && version(&self.parent)? == Version::V2
                && prose(&self.instructions)
                && self.instructions_sha256 == sha(self.instructions.as_bytes()),
            "preparation revision budget or original contract differs",
        )?;
        validate_plan(&self.parent)?;
        let cap = self.parent.resources["execution_policy"]["output_bytes"]
            .as_u64()
            .unwrap_or(0);
        ensure(
            self.proposal_original_utf8.len() as u64 <= cap
                && self.proposal_sha256 == sha(self.proposal_original_utf8.as_bytes()),
            "original producer bytes differ or exceed saved bound",
        )?;
        if self.schema == MECHANICAL_SCHEMA {
            let rejection = self
                .mechanical_rejection
                .as_ref()
                .ok_or_else(|| Error::Invalid("missing original mechanical rejection".into()))?;
            ensure(
                self.parent.source_preparation.is_some()
                    && self.audit_repair_evidence.is_none()
                    && self.audit_original_utf8.is_empty()
                    && self.audit_sha256.is_empty()
                    && rejection["error"]["uncertain"] == false
                    && digest(s(&rejection["operation_sha256"]))
                    && digest(s(&rejection["output_sha256"]))
                    && rejection["output_sha256"] == self.proposal_sha256,
                "source-first mechanical evidence incomplete",
            )?;
            let actual = validate_proposal(&self.parent, self.proposal_original_utf8.as_bytes())
                .err()
                .ok_or_else(|| {
                    Error::Invalid("original producer now passes native validation".into())
                })?;
            ensure(
                matches!(actual, Error::Invalid(_) | Error::Json(_))
                    && rejection["error"]["message"] == actual.to_string(),
                "original deterministic rejection changed",
            )?;
            return Ok(());
        }
        ensure(
            self.mechanical_rejection.is_none()
                && self.audit_original_utf8.len() as u64 <= cap
                && self.audit_sha256 == sha(self.audit_original_utf8.as_bytes()),
            "original rejected audit bytes differ or exceed saved bound",
        )?;
        if after_mechanical {
            let evidence = self.audit_repair_evidence.as_ref().ok_or_else(|| {
                Error::Invalid("missing completed independent audit evidence".into())
            })?;
            ensure(
                evidence["proposal_output_sha256"] == self.proposal_sha256
                    && evidence["audit_output_sha256"] == self.audit_sha256
                    && [
                        "producer_operation_sha256",
                        "auditor_operation_sha256",
                        "handoff_sha256",
                    ]
                    .iter()
                    .all(|field| digest(s(&evidence[*field]))),
                "completed audit correction evidence differs",
            )?;
        } else {
            ensure(
                self.audit_repair_evidence.is_none(),
                "legacy revision cannot contain source-first audit repair evidence",
            )?;
        }
        let handoff = validate(
            &self.parent,
            self.proposal_original_utf8.as_bytes(),
            self.audit_original_utf8.as_bytes(),
        )?;
        ensure(
            handoff.audit.disposition == AuditDisposition::Revise && handoff.candidates.is_empty(),
            "preparation revision requires the original completed revise audit",
        )
    }

    pub(super) fn validate(&self, plan: &Plan) -> Result<()> {
        self.validate_parent()?;
        let contract: Value = serde_json::from_str(s(&plan.resources["contract"]))?;
        ensure(
            version(plan)? == Version::V2
                && contract["$defs"]["plan"]["properties"]["revision"]["$ref"]
                    == "#/$defs/preparationRevision"
                && plan.input == self.parent.input
                && plan.sources == self.parent.sources
                && plan.blocks == self.parent.blocks
                && plan.registry == self.parent.registry
                && plan.registry_sha256 == self.parent.registry_sha256
                && plan.existing_targets == self.parent.existing_targets
                && plan.source_preparation == self.parent.source_preparation
                && plan.resources["execution_policy"] == self.parent.resources["execution_policy"],
            "revision changed original source, targets, execution policy or retained contract",
        )
    }
}

pub(crate) fn revise_plan(parent: &Plan, proposal: &[u8], audit: &[u8]) -> Result<Plan> {
    let revision = PreparationRevision {
        schema: "mathesis.whole-paper-preparation-revision.v1".into(),
        parent: Box::new(parent.clone()),
        proposal_original_utf8: std::str::from_utf8(proposal)
            .map_err(|_| Error::Invalid("original proposal must be UTF-8".into()))?
            .into(),
        proposal_sha256: sha(proposal),
        audit_original_utf8: std::str::from_utf8(audit)
            .map_err(|_| Error::Invalid("original audit must be UTF-8".into()))?
            .into(),
        audit_sha256: sha(audit),
        mechanical_rejection: None,
        audit_repair_evidence: None,
        instructions: INSTRUCTIONS.into(),
        instructions_sha256: sha(INSTRUCTIONS.as_bytes()),
    };
    revision.validate_parent()?;
    let mut plan = parent.clone();
    // Only the new plan consumes the current contract with revision support.
    // The exact parent resources above are never upgraded or reinterpreted.
    if parent.source_preparation.is_none() {
        plan.resources = resources(&parent.resources["execution_policy"])?;
    }
    plan.revision = Some(revision);
    plan.key = plan_key(&plan);
    validate_plan(&plan)?;
    Ok(plan)
}

pub(crate) fn revise_rejected_proposal(
    parent: &Plan,
    proposal: &[u8],
    rejection: Value,
) -> Result<Plan> {
    let revision = PreparationRevision {
        schema: MECHANICAL_SCHEMA.into(),
        parent: Box::new(parent.clone()),
        proposal_original_utf8: std::str::from_utf8(proposal)
            .map_err(|_| Error::Invalid("original producer must be UTF-8".into()))?
            .into(),
        proposal_sha256: sha(proposal),
        audit_original_utf8: String::new(),
        audit_sha256: String::new(),
        mechanical_rejection: Some(rejection),
        audit_repair_evidence: None,
        instructions: MECHANICAL_INSTRUCTIONS.into(),
        instructions_sha256: sha(MECHANICAL_INSTRUCTIONS.as_bytes()),
    };
    revision.validate_parent()?;
    let mut plan = parent.clone();
    let mut contract: Value = serde_json::from_str(s(&plan.resources["contract"]))?;
    contract["$defs"]["preparationRevision"]["required"] = json!([
        "schema",
        "parent",
        "proposal_original_utf8",
        "proposal_sha256",
        "mechanical_rejection",
        "instructions",
        "instructions_sha256"
    ]);
    contract["$defs"]["preparationRevision"]["properties"]["schema"] =
        json!({"const":MECHANICAL_SCHEMA});
    contract["$defs"]["preparationRevision"]["properties"]["mechanical_rejection"] =
        json!({"type":"object"});
    let contract = serde_json::to_string(&contract)?;
    plan.resources["contract_sha256"] = json!(sha(contract.as_bytes()));
    plan.resources["contract"] = json!(contract);
    plan.revision = Some(revision);
    plan.key = plan_key(&plan);
    validate_plan(&plan)?;
    Ok(plan)
}

impl Plan {
    pub(crate) fn can_revise_audit_after_mechanical(&self) -> bool {
        self.source_preparation.is_some()
            && self.revision.as_ref().is_some_and(|revision| {
                revision.schema == MECHANICAL_SCHEMA && revision.parent.revision.is_none()
            })
    }
}

pub(crate) fn revise_after_mechanical(
    parent: &Plan,
    proposal: &[u8],
    audit: &[u8],
    evidence: Value,
) -> Result<Plan> {
    let revision = PreparationRevision {
        schema: AUDIT_AFTER_MECHANICAL_SCHEMA.into(),
        parent: Box::new(parent.clone()),
        proposal_original_utf8: std::str::from_utf8(proposal)
            .map_err(|_| Error::Invalid("original proposal must be UTF-8".into()))?
            .into(),
        proposal_sha256: sha(proposal),
        audit_original_utf8: std::str::from_utf8(audit)
            .map_err(|_| Error::Invalid("original audit must be UTF-8".into()))?
            .into(),
        audit_sha256: sha(audit),
        mechanical_rejection: None,
        audit_repair_evidence: Some(evidence),
        instructions: AUDIT_AFTER_MECHANICAL_INSTRUCTIONS.into(),
        instructions_sha256: sha(AUDIT_AFTER_MECHANICAL_INSTRUCTIONS.as_bytes()),
    };
    revision.validate_parent()?;
    let mut plan = parent.clone();
    let mut contract: Value = serde_json::from_str(s(&parent.resources["contract"]))?;
    let mechanical = contract["$defs"]["preparationRevision"].clone();
    let mut audit_revision = mechanical.clone();
    audit_revision["required"] = json!([
        "schema",
        "parent",
        "proposal_original_utf8",
        "proposal_sha256",
        "audit_original_utf8",
        "audit_sha256",
        "audit_repair_evidence",
        "instructions",
        "instructions_sha256"
    ]);
    audit_revision["properties"]["schema"] = json!({"const":AUDIT_AFTER_MECHANICAL_SCHEMA});
    audit_revision["properties"]["parent"] = json!({"$ref":"#/$defs/plan"});
    audit_revision["properties"]["audit_repair_evidence"] = json!({"type":"object"});
    audit_revision["properties"]
        .as_object_mut()
        .unwrap()
        .remove("mechanical_rejection");
    contract["$defs"]["preparationRevision"] = json!({"oneOf":[mechanical,audit_revision]});
    let contract = serde_json::to_string(&contract)?;
    plan.resources["contract_sha256"] = json!(sha(contract.as_bytes()));
    plan.resources["contract"] = json!(contract);
    plan.revision = Some(revision);
    plan.key = plan_key(&plan);
    validate_plan(&plan)?;
    Ok(plan)
}
