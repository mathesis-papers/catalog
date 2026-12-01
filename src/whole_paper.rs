//! Whole-manuscript discovery before per-target preparation. This module only
//! builds immutable provider intents and validates fallible discovery packets.
//! It owns no provider, queue, recovery loop, admission, publication or credit.
use crate::common::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

pub const INPUT_SCHEMA: &str = "mathesis.whole-paper-input.v1";
pub const PROPOSAL_SCHEMA: &str = "mathesis.whole-paper-decomposition.v1";
pub const AUDIT_SCHEMA: &str = "mathesis.whole-paper-audit.v1";
pub const SOURCE_LIMIT: usize = 2 * 1024 * 1024;
const REGISTRY_LIMIT: usize = 32 * 1024 * 1024;
const ENTRIES_LIMIT: usize = 64;
#[cfg(test)]
const POLICY: &str = include_str!("../resources/whole-paper-v1.md");
#[cfg(test)]
const SCHEMA: &str = include_str!("../contracts/whole-paper-v1.schema.json");
const POLICY_V2: &str = include_str!("../resources/whole-paper-v2.md");
const SCHEMA_V2: &str = include_str!("../contracts/whole-paper-v2.schema.json");

mod revision;
pub(crate) use revision::revise_plan;
pub use revision::PreparationRevision;

/// Saved resources select semantics. Never infer a version from producer bytes
/// or this executable's current defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Version {
    V1,
    V2,
}
impl Version {
    fn proposal(self) -> &'static str {
        match self {
            Self::V1 => PROPOSAL_SCHEMA,
            Self::V2 => "mathesis.whole-paper-decomposition.v2",
        }
    }
    fn audit(self) -> &'static str {
        match self {
            Self::V1 => AUDIT_SCHEMA,
            Self::V2 => "mathesis.whole-paper-audit.v2",
        }
    }
    fn handoff(self) -> &'static str {
        match self {
            Self::V1 => "mathesis.whole-paper-handoff.v1",
            Self::V2 => "mathesis.whole-paper-handoff.v2",
        }
    }
}
fn version(plan: &Plan) -> Result<Version> {
    let contract: Value = serde_json::from_str(s(&plan.resources["contract"]))?;
    match (s(&plan.resources["schema"]), s(&contract["$id"])) {
        ("mathesis.whole-paper-resources.v1", "mathesis.whole-paper.v1") => Ok(Version::V1),
        ("mathesis.whole-paper-resources.v2", "mathesis.whole-paper.v2")
            if contract["$defs"]["decomposition"]["properties"]["schema"]["const"]
                == Version::V2.proposal()
                && contract["$defs"]["audit"]["properties"]["schema"]["const"]
                    == Version::V2.audit()
                && contract["$defs"]["handoff"]["properties"]["schema"]["const"]
                    == Version::V2.handoff()
                && contract["$defs"]["plan"]["properties"]["resources"]["properties"]["schema"]
                    ["const"]
                    == "mathesis.whole-paper-resources.v2" =>
        {
            Ok(Version::V2)
        }
        _ => Err(Error::Invalid(
            "unknown or mismatched saved whole-paper contract version".into(),
        )),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub revision: String,
    pub path: String,
    pub sha256: String,
}

/// Source selection/credit only: callers do not provide theorem IDs or briefs.
/// The member list must include the complete readable manuscript and appendices.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub schema: String,
    pub repository: String,
    pub branch: String,
    pub base_revision: String,
    pub members: Vec<Member>,
    pub authors: Vec<String>,
    pub prior_credit: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SourceText {
    pub member: Member,
    pub text: String,
}

/// Mechanical partitions account for bytes, not mathematical targets. A block
/// can contain several results; a result can span any number of blocks.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Block {
    pub id: String,
    pub member: String,
    pub start: usize,
    pub end: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema: String,
    pub key: String,
    pub input: Input,
    pub sources: Vec<SourceText>,
    pub blocks: Vec<Block>,
    pub registry: Value,
    pub registry_sha256: String,
    pub existing_targets: BTreeMap<String, String>,
    pub resources: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<PreparationRevision>,
}

fn prose(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 60000
}
fn argument(text: &str) -> bool {
    text.trim().len() >= 30 && text.len() <= 60000
}
fn id(text: &str) -> bool {
    matches(r"^[A-Za-z0-9_-]{1,100}$", text)
}
fn digest(text: &str) -> bool {
    matches(r"^[a-f0-9]{64}$", text)
}

/// The caller passes paper_pipeline::resources(). Model, effort, deadline and
/// output cap are inherited verbatim; this is not a second execution policy.
fn validate_execution(execution: &Value) -> Result<()> {
    ensure(
        execution["schema"] == "mathesis.paper-execution-policy.v1"
            && prose(s(&execution["model"]))
            && prose(s(&execution["reasoning_effort"]))
            && execution["deadline_seconds"]
                .as_u64()
                .is_some_and(|n| n > 0)
            && execution["output_bytes"]
                .as_u64()
                .is_some_and(|n| n > 0 && n <= SOURCE_LIMIT as u64)
            && execution["policy_sha256"] == sha(s(&execution["policy"]).as_bytes())
            && prose(s(&execution["policy"]))
            && execution["intake_schema_sha256"] == sha(s(&execution["intake_schema"]).as_bytes())
            && prose(s(&execution["intake_schema"])),
        "complete current native paper execution policy required",
    )?;
    Ok(())
}

pub fn resources(execution: &Value) -> Result<Value> {
    validate_execution(execution)?;
    Ok(json!({"schema":"mathesis.whole-paper-resources.v2",
        "execution_policy":execution, "instructions":POLICY_V2,"instructions_sha256":sha(POLICY_V2.as_bytes()),
        "contract":SCHEMA_V2,"contract_sha256":sha(SCHEMA_V2.as_bytes())}))
}

/// Git reads only. No checkout, filters, hooks, candidate execution or writes.
pub(crate) fn blob(repo: &Path, revision: &str, path: &str, cap: usize) -> Result<Vec<u8>> {
    full_sha(revision)?;
    safe_path(path)?;
    let tree = cmd(&["git", "ls-tree", revision, "--", path], Some(repo))?;
    ensure(
        tree.starts_with("100644 blob ")
            && tree.ends_with(&format!("\t{path}"))
            && tree.lines().count() == 1,
        "whole-paper input must be an ordinary immutable Git blob",
    )?;
    let mut child = Command::new("git")
        .args(["cat-file", "blob", &format!("{revision}:{path}")])
        .current_dir(repo)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > cap {
        let _ = child.kill();
        let _ = child.wait();
        read?;
        return Err(Error::Invalid("whole-paper Git blob exceeds bound".into()));
    }
    ensure(child.wait()?.success(), "whole-paper Git blob unavailable")?;
    Ok(bytes)
}

/// Read the entire declared paper and every existing own Target.lean at pins.
/// Semantic completeness of the declared package still requires source audit.
pub fn plan(repo: &Path, input: &Input, execution: &Value) -> Result<Plan> {
    validate_input(input)?;
    let mut sources = BTreeMap::new();
    let mut source_total = 0;
    for member in &input.members {
        cmd(
            &[
                "git",
                "merge-base",
                "--is-ancestor",
                &member.revision,
                &input.base_revision,
            ],
            Some(repo),
        )?;
        let bytes = blob(repo, &member.revision, &member.path, SOURCE_LIMIT)?;
        source_total += bytes.len();
        ensure(
            source_total <= SOURCE_LIMIT,
            "complete paper package exceeds source bound",
        )?;
        sources.insert(member.path.clone(), bytes);
    }
    let registry = blob(
        repo,
        &input.base_revision,
        "lean/targets.json",
        REGISTRY_LIMIT,
    )?;
    let parsed: Value = serde_json::from_slice(&registry)?;
    let mut targets = BTreeMap::new();
    let mut target_total = 0;
    ensure(
        object(&parsed["targets"])?.len() <= 128,
        "existing target inventory exceeds bound",
    )?;
    for target_id in object(&parsed["targets"])?.keys() {
        ensure(id(target_id), "invalid existing target ID")?;
        let bytes = blob(
            repo,
            &input.base_revision,
            &format!("lean/targets/{target_id}/Target.lean"),
            SOURCE_LIMIT,
        )?;
        target_total += bytes.len();
        ensure(
            target_total <= SOURCE_LIMIT,
            "pinned existing target bytes exceed packet bound",
        )?;
        targets.insert(target_id.clone(), bytes);
    }
    let installed = crate::paper_pipeline::installed_continuity(repo, &input.base_revision)?;
    let origin = crate::paper_targets::location::intake_origin(
        &input.repository,
        &parsed,
        &input.base_revision,
        installed.as_deref(),
    )?;
    plan_from_bytes_at_origin(input, &sources, &registry, &targets, execution, &origin)
}

fn plan_from_bytes_at_origin(
    input: &Input,
    sources: &BTreeMap<String, Vec<u8>>,
    registry: &[u8],
    targets: &BTreeMap<String, Vec<u8>>,
    execution: &Value,
    origin: &crate::paper_targets::location::RepositoryOrigin,
) -> Result<Plan> {
    ensure(
        origin.contains(&input.repository),
        "whole paper is outside authenticated location",
    )?;
    // New input only: retained whole-paper plans, handoffs, candidate identities
    // and selected-conclusion derivation keep their exact original bytes.
    let mut input = input.clone();
    input.repository = origin.origin().into();
    plan_from_bytes(&input, sources, registry, targets, execution)
}

fn validate_input(input: &Input) -> Result<()> {
    ensure(
        input.schema == INPUT_SCHEMA
            && matches(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$", &input.repository)
            && prose(&input.branch)
            && !input.branch.starts_with('-')
            && !input.authors.is_empty()
            && input.authors.len() <= 64
            && input.authors.iter().all(|a| prose(a))
            && prose(&input.prior_credit)
            && !input.members.is_empty()
            && input.members.len() <= 16,
        "incomplete whole-paper identity, package or original credit",
    )?;
    full_sha(&input.base_revision)?;
    let mut paths = BTreeSet::new();
    for member in &input.members {
        full_sha(&member.revision)?;
        safe_path(&member.path)?;
        ensure(
            digest(&member.sha256)
                && paths.insert(&member.path)
                && !member.path.starts_with("lean/")
                && !member.path.starts_with(".github/"),
            "duplicate, protected or unpinned manuscript member",
        )?;
    }
    Ok(())
}

/// Pure entry for an existing immutable source loader. Exact byte maps are
/// required, including all registry targets; no URLs or lexical extraction
/// establish known coverage. Git provenance is the loader's responsibility.
pub fn plan_from_bytes(
    input: &Input,
    source_bytes: &BTreeMap<String, Vec<u8>>,
    registry_bytes: &[u8],
    target_bytes: &BTreeMap<String, Vec<u8>>,
    execution: &Value,
) -> Result<Plan> {
    plan_from_bytes_with_resources(
        input,
        source_bytes,
        registry_bytes,
        target_bytes,
        resources(execution)?,
    )
}

fn plan_from_bytes_with_resources(
    input: &Input,
    source_bytes: &BTreeMap<String, Vec<u8>>,
    registry_bytes: &[u8],
    target_bytes: &BTreeMap<String, Vec<u8>>,
    resources: Value,
) -> Result<Plan> {
    validate_input(input)?;
    ensure(
        source_bytes.len() == input.members.len()
            && source_bytes
                .values()
                .try_fold(0usize, |n, b| n.checked_add(b.len()))
                .is_some_and(|n| n <= SOURCE_LIMIT)
            && registry_bytes.len() <= REGISTRY_LIMIT,
        "whole-paper package exceeds bound or omits members",
    )?;
    let registry: Value = serde_json::from_slice(registry_bytes)?;
    ensure(
        registry["schema"] == "mathesis.paper-targets.v1"
            && registry["repository"] == input.repository
            && registry["branch"] == input.branch
            && registry["environment"].is_object(),
        "whole-paper input differs from installed paper registry",
    )?;
    let targets = object(&registry["targets"])?;
    ensure(
        targets.len() <= 128 && targets.len() == target_bytes.len(),
        "existing target inventory incomplete or exceeds bounded decomposition",
    )?;
    let mut existing_targets = BTreeMap::new();
    let mut total = 0usize;
    for (target_id, target) in targets {
        ensure(id(target_id), "invalid existing target ID")?;
        let bytes = target_bytes
            .get(target_id)
            .ok_or_else(|| Error::Invalid("missing pinned existing Target.lean".into()))?;
        total = total
            .checked_add(bytes.len())
            .ok_or_else(|| Error::Invalid("target bytes overflow".into()))?;
        ensure(
            total <= SOURCE_LIMIT && target["target_digest"] == sha(bytes),
            "existing target bytes/digest differ or exceed bound",
        )?;
        existing_targets.insert(
            target_id.clone(),
            String::from_utf8(bytes.clone())
                .map_err(|_| Error::Invalid("existing target is not UTF-8".into()))?,
        );
    }
    let mut sources = Vec::new();
    let mut blocks = Vec::new();
    for (index, member) in input.members.iter().enumerate() {
        let bytes = source_bytes
            .get(&member.path)
            .ok_or_else(|| Error::Invalid("missing manuscript member".into()))?;
        ensure(
            !bytes.is_empty() && sha(bytes) == member.sha256,
            "stale or empty whole-paper source",
        )?;
        ensure(
            !bytes.starts_with(b"%PDF-") && !bytes.starts_with(b"PK\x03\x04") && !bytes.contains(&0),
            "binary document is not a complete readable manuscript; use the existing extraction boundary",
        )?;
        let text = String::from_utf8(bytes.clone()).map_err(|_| Error::Invalid("complete UTF-8 manuscript required; use the existing source extraction boundary for binary papers".into()))?;
        // Prefer paragraph boundaries, without assuming theorem environments.
        let mut start = 0;
        while start < text.len() {
            let mut end = (start + 4096).min(text.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            if let Some(offset) = text[start..end].find("\n\n") {
                end = start + offset + 2;
            }
            blocks.push(Block {
                id: format!("m{index}-b{}", blocks.len()),
                member: member.path.clone(),
                start,
                end,
                sha256: sha(&bytes[start..end]),
            });
            start = end;
        }
        sources.push(SourceText {
            member: member.clone(),
            text,
        });
    }
    ensure(
        blocks.len() <= 2048,
        "too many source blocks; no silent truncated decomposition",
    )?;
    let registry_sha256 = sha(registry_bytes);
    let key = sha(&packed(
        &json!({"schema":INPUT_SCHEMA,"input":input,"registry_sha256":registry_sha256,"registry":registry,
        "existing_targets":existing_targets,"resources":resources}),
    ));
    Ok(Plan {
        schema: "mathesis.whole-paper-plan.v1".into(),
        key,
        input: input.clone(),
        sources,
        blocks,
        registry,
        registry_sha256,
        existing_targets,
        resources,
        revision: None,
    })
}

pub(crate) fn validate_plan(plan: &Plan) -> Result<()> {
    // Fence both original registry bytes and its parsed content. Neither a new
    // environment nor changed historical target records may hide behind a hash.
    validate_input(&plan.input)?;
    // Validate the retained contract intrinsically. Comparing to this binary's
    // current include_str! bytes would strand an original operation after a
    // documentation/policy deployment and would invite paid reauthoring.
    validate_execution(&plan.resources["execution_policy"])?;
    version(plan)?;
    if let Some(revision) = &plan.revision {
        revision.validate(plan)?;
    }
    ensure(
        plan.schema == "mathesis.whole-paper-plan.v1"
            && digest(&plan.registry_sha256)
            && prose(s(&plan.resources["instructions"]))
            && plan.resources["instructions_sha256"]
                == sha(s(&plan.resources["instructions"]).as_bytes())
            && prose(s(&plan.resources["contract"]))
            && plan.resources["contract_sha256"] == sha(s(&plan.resources["contract"]).as_bytes()),
        "saved whole-paper resources differ",
    )?;
    let sources = plan
        .sources
        .iter()
        .map(|s| (s.member.path.clone(), s.text.as_bytes().to_vec()))
        .collect();
    let targets = plan
        .existing_targets
        .iter()
        .map(|(id, text)| (id.clone(), text.as_bytes().to_vec()))
        .collect();
    let rebuilt = plan_from_bytes_with_resources(
        &plan.input,
        &sources,
        &packed(&plan.registry),
        &targets,
        plan.resources.clone(),
    )?;
    let key = plan_key(plan);
    ensure(
        plan.key == key && rebuilt.sources == plan.sources && rebuilt.blocks == plan.blocks,
        "saved whole-paper source, identity or byte coverage differs",
    )
}

fn plan_key(plan: &Plan) -> String {
    let mut identity = json!({"schema":INPUT_SCHEMA,"input":plan.input,
        "registry_sha256":plan.registry_sha256,"registry":plan.registry,
        "existing_targets":plan.existing_targets,"resources":plan.resources});
    if let Some(revision) = &plan.revision {
        identity["revision"] = serde_json::to_value(revision).expect("serializable revision");
    }
    sha(&packed(&identity))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Proposal,
    Audit,
}

pub fn operation_key(plan: &Plan, stage: Stage) -> String {
    sha(&packed(
        &json!({"run":plan.key,"stage":match stage {Stage::Proposal=>"whole-paper-proposal",Stage::Audit=>"whole-paper-audit"}}),
    ))
}

/// A native paper-preparation intent for the SAME durable provider/ledger
/// lifecycle. The caller dispatches this operation, preserving its original
/// output/receipts; this module never invokes a backend or retries a job.
pub fn operation(
    plan: &Plan,
    stage: Stage,
    proposal_bytes: Option<&[u8]>,
    backend: &str,
    workspace: &str,
    origin: &str,
) -> Result<Value> {
    validate_plan(plan)?;
    ensure(
        matches!(backend, "local-codex" | "cma"),
        "unsupported native paper backend",
    )?;
    crate::provider::validate_origin(origin)?;
    if backend == "cma" {
        crate::provider::identifier(workspace)?;
    }
    let proposal =
        match (stage, proposal_bytes) {
            (Stage::Proposal, None) => None,
            (Stage::Audit, Some(bytes)) => Some(validate_proposal(plan, bytes)?),
            _ => return Err(Error::Invalid(
                "audit requires original proposal; producer cannot receive its own later result"
                    .into(),
            )),
        };
    let key = operation_key(plan, stage);
    let stage_name = match stage {
        Stage::Proposal => "whole-paper-proposal",
        Stage::Audit => "whole-paper-audit",
    };
    let destination = format!("mathesis-content/{key}/{stage_name}.json");
    let mut packet = json!({"stage":stage,"plan":plan,"producer_operation":operation_key(plan,Stage::Proposal),
        "auditor_operation":operation_key(plan,Stage::Audit),"proposal":proposal,
        "proposal_original_utf8":proposal_bytes.map(std::str::from_utf8).transpose().map_err(|_|Error::Invalid("proposal must be UTF-8".into()))?,
        "proposal_sha256":proposal_bytes.map(sha)});
    if version(plan)? == Version::V2 {
        if let (Some(proposal), Some(bytes)) = (&proposal, proposal_bytes) {
            packet["claimed_uses"] =
                serde_json::to_value(derive_claimed_uses(plan, proposal, bytes))?;
        }
    }
    let instructions = if let Some(revision) = &plan.revision {
        format!(
            "{}\n\n{}",
            s(&plan.resources["instructions"]),
            revision.instructions
        )
    } else {
        s(&plan.resources["instructions"]).into()
    };
    let prompt = format!("{instructions}\n\nComplete host packet:\n{}\n\nReturn only the prescribed JSON. For CMA save exactly those same output bytes to {destination} under the existing worktree (the sole allowed write). Local Codex returns them as its final answer for host preservation.",serde_json::to_string(&packet)?);
    ensure(
        prompt.len() <= 3 * 1024 * 1024,
        "whole-paper invocation exceeds current native packet bound; do not send a partial paper",
    )?;
    let execution = &plan.resources["execution_policy"];
    let request = json!({"name":format!("Paper {stage_name} {}",&key[..16]),"workspace_id":workspace,
        "profile":{"model":execution["model"],"reasoning_effort":execution["reasoning_effort"],"permission_mode":"autonomous"},"initial_message":prompt});
    Ok(
        json!({"schema":"mathesis.cma-content.v1","kind":"mathesis.paper-preparation.v1","key":key,
        "execution_backend":backend,"identity":{"run":plan.key,"stage":stage_name,"input":plan.input,
        "proposal_digest":proposal_bytes.map(sha)},"phase":"intent","cma_origin":origin,
        "idempotency_key":format!("mathesis:paper-preparation:{key}"),"request":request,
        "request_serialized":legacy_json(&request,false,true)}),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub member: String,
    pub quote: String,
    /// Zero-based non-overlapping occurrence of the exact UTF-8 substring.
    pub occurrence: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoundClause {
    pub source: Member,
    pub start: usize,
    pub end: usize,
    pub quote_sha256: String,
    pub quote: String,
}
fn bind(plan: &Plan, anchor: &Anchor) -> Result<BoundClause> {
    ensure(prose(&anchor.quote), "empty/oversized exact source clause")?;
    let source = plan
        .sources
        .iter()
        .find(|s| s.member.path == anchor.member)
        .ok_or_else(|| Error::Invalid("clause names an undeclared source member".into()))?;
    let (start, _) = source
        .text
        .match_indices(anchor.quote.as_str())
        .nth(anchor.occurrence)
        .ok_or_else(|| Error::Invalid("stale or invented exact source clause/occurrence".into()))?;
    Ok(BoundClause {
        source: source.member.clone(),
        start,
        end: start + anchor.quote.len(),
        quote_sha256: sha(anchor.quote.as_bytes()),
        quote: anchor.quote.clone(),
    })
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Facet {
    Definitions,
    Domains,
    Quantifiers,
    Assumptions,
    Conclusions,
    Boundaries,
    Nonvacuity,
    WhyUseful,
    Prerequisites,
    Credit,
    Proof,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clause {
    pub id: String,
    pub source: Anchor,
    pub facets: Vec<Facet>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcedText {
    pub text: String,
    pub clauses: Vec<String>,
    pub support: Support,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Explicit,
    DerivedFromSource,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    pub definitions: SourcedText,
    pub domains: SourcedText,
    pub quantifiers: SourcedText,
    pub assumptions: SourcedText,
    pub conclusions: SourcedText,
    pub boundaries: SourcedText,
    pub nonvacuity: SourcedText,
    pub why_useful: SourcedText,
}
impl Brief {
    fn fields(&self) -> [(Facet, &SourcedText); 8] {
        [
            (Facet::Definitions, &self.definitions),
            (Facet::Domains, &self.domains),
            (Facet::Quantifiers, &self.quantifiers),
            (Facet::Assumptions, &self.assumptions),
            (Facet::Conclusions, &self.conclusions),
            (Facet::Boundaries, &self.boundaries),
            (Facet::Nonvacuity, &self.nonvacuity),
            (Facet::WhyUseful, &self.why_useful),
        ]
    }
    fn intake(&self) -> Value {
        json!({"definitions":self.definitions.text,"domains":self.domains.text,"quantifiers":self.quantifiers.text,
            "assumptions":self.assumptions.text,"conclusions":self.conclusions.text,"boundaries":self.boundaries.text,
            "nonvacuity":self.nonvacuity.text,"why_useful":self.why_useful.text})
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    MainResult,
    KeyLemma,
    OtherResult,
    OpenQuestion,
    Definition,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mathematics {
    WrittenResult,
    Unresolved,
    Refuted,
    Unclear,
    NotAResult,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Candidate,
    ReuseExisting,
    KnownInSource,
    Uncertain,
    SourceIncomplete,
    SupportingOnly,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Distinct,
    SameOrSubsumed,
    Uncertain,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub target_id: String,
    pub relation: Relation,
    pub argument: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub role: Role,
    pub mathematics: Mathematics,
    pub disposition: Disposition,
    pub primary: bool,
    pub clauses: Vec<Clause>,
    pub brief: Option<Brief>,
    pub prerequisites: SourcedText,
    pub dependencies: Vec<String>,
    pub comparisons: Vec<Comparison>,
    /// Source-specific status/credit reasoning, including limits of known claims.
    pub assessment: SourcedText,
    /// Concrete missing definition/formula/interpretation/evidence; never hidden.
    pub gaps: Vec<String>,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CoverageKind {
    Mathematical,
    Context,
    References,
    Uncertain,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub block_id: String,
    pub kind: CoverageKind,
    pub entries: Vec<String>,
    pub argument: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decomposition {
    pub schema: String,
    pub plan_key: String,
    pub producer_operation: String,
    pub story: String,
    pub entries: Vec<Entry>,
    pub coverage: Vec<Coverage>,
}

fn parse<T: for<'de> Deserialize<'de>>(plan: &Plan, bytes: &[u8]) -> Result<T> {
    let cap = plan.resources["execution_policy"]["output_bytes"]
        .as_u64()
        .unwrap_or(0);
    ensure(
        !bytes.is_empty() && bytes.len() as u64 <= cap,
        "whole-paper output exceeds inherited byte bound or is empty",
    )?;
    Ok(serde_json::from_slice(bytes)?)
}
fn sourced(
    text: &SourcedText,
    clauses: &BTreeMap<&str, &Clause>,
    facet: Option<Facet>,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    ensure(
        prose(&text.text)
            && !text.clauses.is_empty()
            && text.clauses.len() <= 128
            && text.clauses.iter().all(|id| {
                seen.insert(id)
                    && clauses
                        .get(id.as_str())
                        .is_some_and(|c| facet.is_none_or(|f| c.facets.contains(&f)))
            }),
        "missing exact source support/definition/facet for mathematical reading",
    )
}

pub fn validate_proposal(plan: &Plan, bytes: &[u8]) -> Result<Decomposition> {
    validate_plan(plan)?;
    let version = version(plan)?;
    let output: Decomposition = parse(plan, bytes)?;
    ensure(
        output.schema == version.proposal()
            && output.plan_key == plan.key
            && output.producer_operation == operation_key(plan, Stage::Proposal)
            && argument(&output.story)
            && output.entries.len() <= ENTRIES_LIMIT,
        "whole-paper proposal identity/inventory differs",
    )?;
    let mut entries = BTreeMap::new();
    let mut conclusions = BTreeSet::new();
    let mut clause_count = 0usize;
    let mut primaries = 0;
    let mut entry_bounds = BTreeMap::new();
    for entry in &output.entries {
        ensure(
            id(&entry.id)
                && prose(&entry.title)
                && entries.insert(entry.id.as_str(), entry).is_none(),
            "duplicate/invalid source entry",
        )?;
        primaries += usize::from(entry.primary);
        ensure(
            !entry.primary || entry.role == Role::MainResult,
            "primary must designate a source main result",
        )?;
        clause_count += entry.clauses.len();
        ensure(
            !entry.clauses.is_empty() && clause_count <= 1024,
            "missing source clauses or clause bound exceeded",
        )?;
        let mut clauses = BTreeMap::new();
        let mut bounds = Vec::new();
        for clause in &entry.clauses {
            ensure(
                id(&clause.id)
                    && (version == Version::V2 || !clause.facets.is_empty())
                    && clause.facets.len() <= 11
                    && clauses.insert(clause.id.as_str(), clause).is_none(),
                "duplicate/empty exact clause",
            )?;
            bounds.push(bind(plan, &clause.source)?);
        }
        entry_bounds.insert(entry.id.as_str(), bounds);
        let required_facet = |facet| (version == Version::V1).then_some(facet);
        sourced(
            &entry.prerequisites,
            &clauses,
            required_facet(Facet::Prerequisites),
        )?;
        sourced(&entry.assessment, &clauses, required_facet(Facet::Credit))?;
        ensure(
            entry.gaps.len() <= 32 && entry.gaps.iter().all(|g| argument(g)),
            "empty or excessive source gap",
        )?;
        let mut compared = BTreeSet::new();
        for comparison in &entry.comparisons {
            ensure(
                plan.existing_targets.contains_key(&comparison.target_id)
                    && compared.insert(&comparison.target_id)
                    && argument(&comparison.argument),
                "duplicate, invented or unsupported existing-target comparison",
            )?;
        }
        ensure(
            compared.len() == plan.existing_targets.len(),
            "existing own target silently omitted from deduplication",
        )?;
        let reused = entry
            .comparisons
            .iter()
            .any(|c| c.relation == Relation::SameOrSubsumed);
        let uncertain = entry
            .comparisons
            .iter()
            .any(|c| c.relation == Relation::Uncertain);
        ensure(
            !reused || entry.disposition == Disposition::ReuseExisting,
            "existing target cannot become a new candidate",
        )?;
        ensure(
            !uncertain
                || matches!(
                    entry.disposition,
                    Disposition::Uncertain
                        | Disposition::SourceIncomplete
                        | Disposition::ReuseExisting
                ),
            "uncertain overlap cannot be advertised as new",
        )?;
        ensure(
            entry.disposition != Disposition::ReuseExisting || reused,
            "reuse requires an exact existing own target comparison",
        )?;
        if let Some(brief) = &entry.brief {
            for (facet, text) in brief.fields() {
                sourced(text, &clauses, required_facet(facet))?;
            }
        }
        if entry.disposition == Disposition::Candidate {
            ensure(entry.gaps.is_empty() && matches!(entry.mathematics,Mathematics::WrittenResult|Mathematics::Unresolved|Mathematics::Refuted)
                && !matches!(entry.role,Role::Definition) && (entry.mathematics != Mathematics::Unresolved || entry.role == Role::OpenQuestion)
                && (entry.role != Role::OpenQuestion || entry.mathematics == Mathematics::Unresolved),
                "incomplete/unclear source or incorrect written/open classification cannot yield intake")?;
            let brief = entry.brief.as_ref().ok_or_else(|| {
                Error::Invalid("candidate lacks complete source-derived brief".into())
            })?;
            ensure(
                brief.conclusions.support == Support::Explicit,
                "target conclusion/question must be explicit in exact source",
            )?;
            let members: BTreeSet<_> = entry.clauses.iter().map(|c| &c.source.member).collect();
            ensure(members.len() == 1, "current per-target contract accepts one complete source member; retain cross-member target as source_incomplete")?;
            let mut anchors: Vec<_> = brief
                .conclusions
                .clauses
                .iter()
                .map(|id| {
                    let bound = bind(plan, &clauses[id.as_str()].source)?;
                    Ok((bound.source.path, bound.start, bound.end))
                })
                .collect::<Result<_>>()?;
            anchors.sort();
            ensure(
                conclusions.insert(anchors),
                "duplicate source conclusion proposed as multiple new targets",
            )?;
        }
        if matches!(
            entry.disposition,
            Disposition::Uncertain | Disposition::SourceIncomplete
        ) {
            ensure(
                !entry.gaps.is_empty(),
                "uncertainty/source incompleteness requires an actionable gap",
            )?;
        }
        if entry.disposition == Disposition::KnownInSource {
            ensure(
                entry.mathematics != Mathematics::Unresolved,
                "known-in-source status cannot silently resolve an open question",
            )?;
        }
    }
    ensure(primaries <= 1, "at most one designated primary theorem")?;
    let mut done = BTreeSet::new();
    for entry in &output.entries {
        ensure(
            entry.dependencies.len() <= ENTRIES_LIMIT,
            "prerequisite graph exceeds entry bound",
        )?;
        let mut seen = BTreeSet::new();
        for dependency in &entry.dependencies {
            let other = entries
                .get(dependency.as_str())
                .ok_or_else(|| Error::Invalid("missing prerequisite entry".into()))?;
            ensure(
                dependency != &entry.id && seen.insert(dependency),
                "self/duplicate prerequisite",
            )?;
            ensure(
                entry.disposition != Disposition::Candidate
                    || !matches!(
                        other.disposition,
                        Disposition::Uncertain | Disposition::SourceIncomplete
                    ),
                "candidate depends on unresolved source preparation",
            )?;
        }
        let mut visiting = BTreeSet::new();
        acyclic(entry, &entries, &mut visiting, &mut done)?;
        if entry.disposition == Disposition::Candidate {
            let mut pending: Vec<_> = entry.dependencies.iter().map(String::as_str).collect();
            let mut checked = BTreeSet::new();
            while let Some(dependency) = pending.pop() {
                if !checked.insert(dependency) {
                    continue;
                }
                let prerequisite = entries
                    .get(dependency)
                    .ok_or_else(|| Error::Invalid("missing prerequisite entry".into()))?;
                ensure(
                    !matches!(
                        prerequisite.disposition,
                        Disposition::Uncertain | Disposition::SourceIncomplete
                    ),
                    "candidate transitively depends on incomplete source preparation",
                )?;
                ensure(
                    prerequisite.clauses.iter().all(|clause| {
                        clause.source.member == entry.clauses[0].source.member
                    }),
                    "current per-target source contract cannot carry cross-member prerequisites; retain dependent entry as source_incomplete",
                )?;
                pending.extend(prerequisite.dependencies.iter().map(String::as_str));
            }
        }
    }
    let mut covered = BTreeMap::new();
    for coverage in &output.coverage {
        ensure(
            covered
                .insert(coverage.block_id.as_str(), coverage)
                .is_none()
                && argument(&coverage.argument)
                && coverage.entries.iter().collect::<BTreeSet<_>>().len() == coverage.entries.len()
                && coverage
                    .entries
                    .iter()
                    .all(|id| entries.contains_key(id.as_str()))
                && (!matches!(
                    coverage.kind,
                    CoverageKind::Mathematical | CoverageKind::Uncertain
                ) || !coverage.entries.is_empty()),
            "duplicate or unsupported whole-source coverage block",
        )?;
    }
    ensure(
        covered.len() == plan.blocks.len(),
        "partial whole-paper coverage is not accepted",
    )?;
    for block in &plan.blocks {
        let coverage = covered
            .get(block.id.as_str())
            .ok_or_else(|| Error::Invalid("omitted exact source block".into()))?;
        for entry in &output.entries {
            for bound in &entry_bounds[entry.id.as_str()] {
                if bound.source.path == block.member
                    && bound.start < block.end
                    && bound.end > block.start
                {
                    ensure(
                        coverage.entries.contains(&entry.id)
                            && matches!(
                                coverage.kind,
                                CoverageKind::Mathematical | CoverageKind::Uncertain
                            ),
                        "exact mathematical clause omitted/misclassified in source coverage",
                    )?;
                }
            }
        }
    }
    Ok(output)
}

fn acyclic<'a>(
    entry: &'a Entry,
    entries: &BTreeMap<&str, &'a Entry>,
    visiting: &mut BTreeSet<&'a str>,
    done: &mut BTreeSet<&'a str>,
) -> Result<()> {
    if done.contains(entry.id.as_str()) {
        return Ok(());
    }
    ensure(
        visiting.insert(&entry.id),
        "cyclic source prerequisite graph",
    )?;
    for dependency in &entry.dependencies {
        let dependency = entries
            .get(dependency.as_str())
            .ok_or_else(|| Error::Invalid("missing prerequisite entry".into()))?;
        acyclic(dependency, entries, visiting, done)?;
    }
    visiting.remove(entry.id.as_str());
    done.insert(entry.id.as_str());
    Ok(())
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Matches,
    Gap,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuditDisposition {
    Supported,
    Revise,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryAudit {
    pub entry_id: String,
    pub verdict: Verdict,
    pub exact_statement: String,
    pub definitions_domains: String,
    pub quantifiers_assumptions: String,
    pub conclusions_boundaries: String,
    pub nonvacuity_use: String,
    pub prerequisites_credit: String,
    pub status_and_deduplication: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockAudit {
    pub block_id: String,
    pub verdict: Verdict,
    pub argument: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Audit {
    pub schema: String,
    pub plan_key: String,
    pub proposal_sha256: String,
    pub reviewer_operation: String,
    pub disposition: AuditDisposition,
    pub entries: Vec<EntryAudit>,
    pub coverage: Vec<BlockAudit>,
    pub omitted_source_clauses: Vec<Anchor>,
    pub completeness_argument: String,
}

/// Validated discovery, never source admission. Original provider bytes must
/// remain in the caller's ledger; digests here refer to those exact bytes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "Value")]
pub struct Handoff {
    pub schema: String,
    pub plan_key: String,
    pub proposal_sha256: String,
    pub audit_sha256: String,
    pub inventory: Decomposition,
    pub audit: Audit,
    pub candidates: Vec<Candidate>,
    pub source_admitted: bool,
    pub proof_credit: bool,
    /// Present only in v2. A deterministic citation index, never a source verdict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claimed_uses: Option<ClaimedUses>,
}

impl TryFrom<Value> for Handoff {
    type Error = String;
    fn try_from(value: Value) -> std::result::Result<Self, Self::Error> {
        // Preserve V1's exact accepted shape, including rejection of a new key
        // even if its value is null. No V1 index is ever synthesized on load.
        match s(&value["schema"]) {
            "mathesis.whole-paper-handoff.v1" if value.get("claimed_uses").is_none() => (),
            "mathesis.whole-paper-handoff.v2" if value["claimed_uses"].is_object() => (),
            _ => return Err("unknown or mismatched whole-paper handoff version".into()),
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            schema: String,
            plan_key: String,
            proposal_sha256: String,
            audit_sha256: String,
            inventory: Decomposition,
            audit: Audit,
            candidates: Vec<Candidate>,
            source_admitted: bool,
            proof_credit: bool,
            #[serde(default)]
            claimed_uses: Option<ClaimedUses>,
        }
        let wire: Wire = serde_json::from_value(value).map_err(|e| e.to_string())?;
        if let Some(index) = &wire.claimed_uses {
            if index.schema != "mathesis.whole-paper-claimed-uses.v2"
                || index.plan_key != wire.plan_key
                || index.proposal_schema != Version::V2.proposal()
                || index.proposal_sha256 != wire.proposal_sha256
                || wire.inventory.schema != Version::V2.proposal()
                || wire.audit.schema != Version::V2.audit()
            {
                return Err("claimed uses version or original proposal binding differs".into());
            }
        }
        Ok(Self {
            schema: wire.schema,
            plan_key: wire.plan_key,
            proposal_sha256: wire.proposal_sha256,
            audit_sha256: wire.audit_sha256,
            inventory: wire.inventory,
            audit: wire.audit,
            candidates: wire.candidates,
            source_admitted: wire.source_admitted,
            proof_credit: wire.proof_credit,
            claimed_uses: wire.claimed_uses,
        })
    }
}

/// Every entry/clause is retained, even when no typed field cites it. Facets
/// remain source annotations in inventory and are never used to infer a claim.
/// For every entry e, clause c and typed role r, r is in entries[e][c] iff
/// the SourcedText at role r in e cites c. Proof annotations create no uses.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClaimedUses {
    pub schema: String,
    pub plan_key: String,
    pub proposal_schema: String,
    pub proposal_sha256: String,
    pub entries: BTreeMap<String, BTreeMap<String, Vec<Facet>>>,
}

fn derive_claimed_uses(plan: &Plan, inventory: &Decomposition, bytes: &[u8]) -> ClaimedUses {
    let entries = inventory
        .entries
        .iter()
        .map(|entry| {
            let mut clauses: BTreeMap<_, Vec<_>> = entry
                .clauses
                .iter()
                .map(|clause| (clause.id.clone(), Vec::new()))
                .collect();
            let mut fields = Vec::new();
            if let Some(brief) = &entry.brief {
                fields.extend(brief.fields());
            }
            fields.extend([
                (Facet::Prerequisites, &entry.prerequisites),
                (Facet::Credit, &entry.assessment),
            ]);
            for (role, field) in fields {
                for clause in &field.clauses {
                    clauses
                        .get_mut(clause)
                        .expect("validated entry-local citation")
                        .push(role);
                }
            }
            (entry.id.clone(), clauses)
        })
        .collect();
    ClaimedUses {
        schema: "mathesis.whole-paper-claimed-uses.v2".into(),
        plan_key: plan.key.clone(),
        proposal_schema: inventory.schema.clone(),
        proposal_sha256: sha(bytes),
        entries,
    }
}

/// Rebuild from original bytes so callers cannot supply an authoritative index.
pub fn claimed_uses(plan: &Plan, bytes: &[u8]) -> Result<ClaimedUses> {
    let inventory = validate_proposal(plan, bytes)?;
    ensure(
        version(plan)? == Version::V2,
        "claimed uses requires saved v2 resources",
    )?;
    Ok(derive_claimed_uses(plan, &inventory, bytes))
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub entry_id: String,
    /// Deserializes directly as current paper_pipeline::Intake.
    pub intake: Value,
    pub clauses: BTreeMap<String, BoundClause>,
    pub prerequisites: SourcedText,
    pub dependency_entries: Vec<String>,
}

/// Reconstruct discovery from original packets, never migrate a saved handoff.
/// Candidate IDs bind the selected conclusions at exact source pins; historical
/// IDs generated from the full clause map alone are not replay-compatible.
pub fn validate(plan: &Plan, proposal_bytes: &[u8], audit_bytes: &[u8]) -> Result<Handoff> {
    let inventory = validate_proposal(plan, proposal_bytes)?;
    let version = version(plan)?;
    let audit: Audit = parse(plan, audit_bytes)?;
    ensure(
        audit.schema == version.audit()
            && audit.plan_key == plan.key
            && audit.proposal_sha256 == sha(proposal_bytes)
            && audit.reviewer_operation == operation_key(plan, Stage::Audit)
            && audit.reviewer_operation != inventory.producer_operation
            && audit.completeness_argument.trim().len() >= 100
            && audit.completeness_argument.len() <= 60000,
        "audit must bind original discovery bytes and a distinct whole-source operation",
    )?;
    let mut entry_ids = BTreeSet::new();
    let mut block_ids = BTreeSet::new();
    let mut supported = audit.omitted_source_clauses.is_empty();
    for checked in &audit.entries {
        ensure(
            inventory.entries.iter().any(|e| e.id == checked.entry_id)
                && entry_ids.insert(&checked.entry_id)
                && [
                    &checked.exact_statement,
                    &checked.definitions_domains,
                    &checked.quantifiers_assumptions,
                    &checked.conclusions_boundaries,
                    &checked.nonvacuity_use,
                    &checked.prerequisites_credit,
                    &checked.status_and_deduplication,
                ]
                .iter()
                .all(|v| argument(v)),
            "audit omits substantive exact entry checks or duplicates an entry",
        )?;
        supported &= checked.verdict == Verdict::Matches;
    }
    for checked in &audit.coverage {
        ensure(
            plan.blocks.iter().any(|b| b.id == checked.block_id)
                && block_ids.insert(&checked.block_id)
                && argument(&checked.argument),
            "audit coverage names duplicate/unknown blocks or lacks argument",
        )?;
        supported &= checked.verdict == Verdict::Matches;
    }
    ensure(
        entry_ids.len() == inventory.entries.len() && block_ids.len() == plan.blocks.len(),
        "audit silently omits a result or source block",
    )?;
    ensure(
        audit.omitted_source_clauses.len() <= 128,
        "audit omissions exceed output bound",
    )?;
    for omitted in &audit.omitted_source_clauses {
        bind(plan, omitted)?;
    }
    ensure(
        audit.disposition != AuditDisposition::Supported || supported,
        "supported verdict hides source omission/weakening/gap",
    )?;
    let mut candidates = Vec::new();
    let mut target_ids = BTreeSet::new();
    if audit.disposition == AuditDisposition::Supported {
        for entry in &inventory.entries {
            if entry.disposition != Disposition::Candidate {
                continue;
            }
            let clauses: BTreeMap<_, _> = entry
                .clauses
                .iter()
                .map(|c| Ok((c.id.clone(), bind(plan, &c.source)?)))
                .collect::<Result<_>>()?;
            let source = &clauses.values().next().unwrap().source;
            // Local clause labels, their order, and shared supporting context
            // do not identify a result. Bind the exact selected conclusions,
            // sorted by source location and with aliases of one anchor folded.
            let target_id = {
                let conclusions: BTreeMap<_, _> = entry
                    .brief
                    .as_ref()
                    .unwrap()
                    .conclusions
                    .clauses
                    .iter()
                    .map(|id| {
                        let clause = &clauses[id];
                        (
                            (clause.source.path.as_str(), clause.start, clause.end),
                            clause,
                        )
                    })
                    .collect();
                format!(
                    "paper-{}",
                    &sha(&packed(
                        &json!({"schema":"mathesis.whole-paper-candidate-identity.v1",
                        "repository":plan.input.repository,
                        "conclusions":conclusions.values().collect::<Vec<_>>()})
                    ))[..24]
                )
            };
            ensure(
                target_ids.insert(target_id.clone()),
                "duplicate generated candidate target ID; no advancing handoff can be preserved",
            )?;
            ensure(
                plan.registry["targets"].get(&target_id).is_none(),
                "source candidate already has an owner target ID",
            )?;
            let locator = clauses
                .iter()
                .map(|(id, c)| {
                    format!(
                        "{id}: bytes {}..{} sha256 {}",
                        c.start, c.end, c.quote_sha256
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            let intake = json!({"schema":"mathesis.paper-intake.v1","repository":plan.input.repository,"branch":plan.input.branch,
                "base_revision":plan.input.base_revision,"target_id":target_id,"kind":if entry.mathematics == Mathematics::Unresolved {"open-question"} else {"written-result"},
                "primary":entry.primary,"source":{"revision":source.revision,"path":source.path,"sha256":source.sha256,
                "locator":locator,"authors":plan.input.authors,"prior_credit":plan.input.prior_credit},"brief":entry.brief.as_ref().unwrap().intake()});
            ensure(
                locator.len() <= 60000,
                "source locator exceeds per-target contract",
            )?;
            candidates.push(Candidate {
                entry_id: entry.id.clone(),
                intake,
                clauses,
                prerequisites: entry.prerequisites.clone(),
                dependency_entries: entry.dependencies.clone(),
            });
        }
    }
    Ok(Handoff {
        schema: version.handoff().into(),
        plan_key: plan.key.clone(),
        proposal_sha256: sha(proposal_bytes),
        audit_sha256: sha(audit_bytes),
        claimed_uses: (version == Version::V2)
            .then(|| derive_claimed_uses(plan, &inventory, proposal_bytes)),
        inventory,
        audit,
        candidates,
        source_admitted: false,
        proof_credit: false,
    })
}

#[cfg(test)]
pub(crate) mod tests;
