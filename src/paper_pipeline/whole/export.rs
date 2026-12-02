//! Read-only export of saved operations. Recover no provider and create no job.
use super::*;

fn retained_operation(
    store: &mut dyn Checkpoints,
    key: &str,
    stage: &str,
    parent: &str,
) -> Result<Value> {
    let op = store
        .get(key)?
        .ok_or_else(|| Error::Dependency(format!("original {stage} checkpoint missing")))?;
    let bytes = store
        .bytes(&output_path(&op, stage))?
        .ok_or_else(|| Error::Dependency(format!("original {stage} bytes missing")))?;
    ensure(
        op["key"] == key
            && op["kind"] == OPERATION
            && op["identity"]["run"] == parent
            && op["identity"]["stage"] == stage
            && op["output_sha256"] == sha(&bytes),
        "original operation identity or output digest differs",
    )?;
    let serialized: Value = serde_json::from_str(s(&op["request_serialized"]))?;
    ensure(
        serialized == op["request"],
        "original request serialization differs",
    )?;
    Ok(
        json!({"checkpoint":op,"output_utf8":String::from_utf8(bytes).map_err(|_| Error::Invalid("original model packet is not UTF-8".into()))?}),
    )
}

pub fn export(
    run: &Value,
    store: &mut dyn Checkpoints,
    repo: &Path,
    version: u64,
) -> Result<Value> {
    let plan = saved_plan(run)?;
    ensure(version > 0, "published version required")?;
    let paper = source::blob(
        repo,
        &plan.input.base_revision,
        &format!("versions/v{version}/publication/paper.json"),
        CAP,
    )?;
    let paper_record: Value = serde_json::from_slice(&paper)?;
    let work = &paper_record["work"];
    let publication_identity = crate::paper_pipeline::reconcile::source_identity(work)?;
    let binding = if run["published_source"].is_object() || plan.source_preparation.is_some() {
        if run["published_source"].is_object() {
            ensure(
                run["published_source"] == publication_identity,
                "saved run binds another published edition",
            )?;
        }
        if let Some(context) = &plan.source_preparation {
            ensure(
                crate::paper_pipeline::reconcile::source_identity(&context.work)?
                    == publication_identity
                    && context.work["authors"] == work["authors"],
                "source-first context binds another publication",
            )?;
        }
        "saved_publication_identity"
    } else {
        ensure(
            plan.input.members.iter().all(|member| {
                member
                    .path
                    .starts_with(&format!("versions/v{version}/manuscript/"))
            }),
            "legacy source lacks explicit versioned Git member pin",
        )?;
        "historical_versioned_git_members_no_saved_archive_identity"
    };
    let archive = source::blob(
        repo,
        &plan.input.base_revision,
        &format!("versions/v{version}/publication/source.archive"),
        crate::source_members::ARCHIVE_LIMIT,
    )?;
    ensure(
        work["current_version"] == version
            && work["source"]["sha256"] == sha(&archive)
            && work["source"]["bytes"] == archive.len(),
        "published archive binding differs",
    )?;
    let package = crate::source_members::parse(&archive)?;
    let mut members = BTreeMap::new();
    let mut audited = BTreeSet::new();
    for (name, bytes) in package.members {
        let relative = crate::source_members::relative(&name, version)?;
        let source = plan.sources.iter().find(|source| {
            crate::source_members::relative(&source.member.path, version)
                .is_ok_and(|p| p == relative)
        });
        let (path, revision) = if let Some(source) = source {
            ensure(
                bytes == source.text.as_bytes() && audited.insert(source.member.path.clone()),
                "original archive and audited plan differ",
            )?;
            (source.member.path.clone(), source.member.revision.clone())
        } else {
            let path = crate::source_members::published_path(&name, version)?;
            (path, plan.input.base_revision.clone())
        };
        ensure(
            source::blob(repo, &revision, &path, source::SOURCE_LIMIT)? == bytes,
            "original archive and Git member bytes differ",
        )?;
        members.insert(name, json!({"member":{"path":path,"revision":revision,"sha256":sha(&bytes)},"utf8":String::from_utf8(bytes).map_err(|_|Error::Invalid("original archive member not UTF-8".into()))?,"in_original_audit_scope":source.is_some(),"member_kind":source::member_kind(&path),"execution_receipt":null}));
    }
    ensure(
        audited.len() == plan.sources.len(),
        "original audited plan contains a member outside the published source",
    )?;
    let complete = audited.len() == members.len();
    let producer = retained_operation(
        store,
        &source::operation_key(&plan, Stage::Proposal),
        "whole-paper-proposal",
        &plan.key,
    )?;
    let audit = retained_operation(
        store,
        &source::operation_key(&plan, Stage::Audit),
        "whole-paper-audit",
        &plan.key,
    )?;
    let handoff = source::validate(
        &plan,
        s(&producer["output_utf8"]).as_bytes(),
        s(&audit["output_utf8"]).as_bytes(),
    )?;
    let handoff = serde_json::to_value(&handoff)?;
    ensure(
        run["handoff"] == handoff && run["handoff_sha256"] == sha(&packed(&handoff)),
        "retained handoff differs from original independently audited bytes",
    )?;
    let mut children = Vec::new();
    for link in arr(&run["children"]) {
        let candidate = arr(&handoff["candidates"])
            .iter()
            .find(|c| c["entry_id"] == link["entry_id"])
            .ok_or_else(|| Error::Invalid("child is outside original discovery".into()))?;
        let mut history = Vec::new();
        for key in [Some(s(&link["key"])), link["effective_key"].as_str()]
            .into_iter()
            .flatten()
        {
            let child = store
                .get(key)?
                .ok_or_else(|| Error::Dependency("original child checkpoint missing".into()))?;
            ensure(
                child["key"] == key
                    && child["whole_paper"]["candidate"] == *candidate
                    && child["whole_paper"]["handoff_sha256"] == run["handoff_sha256"]
                    && child["identity"]["intake"]["source"] == candidate["intake"]["source"],
                "candidate/source/child linkage differs",
            )?;
            let child_producer =
                retained_operation(store, &operation_key(&child, "proposal"), "proposal", key)?;
            let mut child_audit = Value::Null;
            let mut finalized = Value::Null;
            if child["proposal"].is_object() {
                finalized =
                    finalize_proposal(&child, s(&child_producer["output_utf8"]).as_bytes())?;
                ensure(
                    finalized == child["proposal"]
                        && child["proposal_sha256"] == sha(&packed(&finalized))
                        && child["producer_raw_sha256"]
                            == child_producer["checkpoint"]["output_sha256"],
                    "child exact producer/finalized proposal differs",
                )?;
            }
            if child["audit"].is_object() {
                child_audit =
                    retained_operation(store, &operation_key(&child, "audit"), "audit", key)?;
                let parsed: Value = serde_json::from_str(s(&child_audit["output_utf8"]))?;
                ensure(
                    parsed == child["audit"]
                        && parsed["reviewer_operation"] == operation_key(&child, "audit")
                        && child["audit_sha256"] == child_audit["checkpoint"]["output_sha256"],
                    "child independent audit bytes or identity differ",
                )?;
            }
            if link["effective_key"] == key {
                ensure(
                    child["revision"]["parent_key"] == link["key"],
                    "effective correction does not bind original child",
                )?;
            }
            history.push(json!({"checkpoint":child,"producer":child_producer,"audit":child_audit,"finalized_proposal":finalized}));
        }
        children.push(json!({"entry_id":link["entry_id"],"original_key":link["key"],"effective_key":link["effective_key"],"history":history}));
    }
    Ok(
        json!({"schema":"mathesis.prepared-source-export.v1","state":if run["phase"] == "prepared" || run["phase"] == "candidate_intake_complete" { "prepared" } else { "incomplete" },"package_audit_coverage":if complete {"complete"}else{"partial"},"audited_members":audited.len(),"archive_members":members.len(),"publication_identity_binding":binding,"original_phase":run["phase"],"plan":plan,"published_record_utf8":String::from_utf8(paper).map_err(|_|Error::Invalid("published record not UTF-8".into()))?,"archive":{"sha256":sha(&archive),"bytes":archive.len(),"base64":b64(&archive),"format":package.format,"members":members},"producer":producer,"audit":audit,"handoff":handoff,"children":children,"new_admission":false,"new_proof_credit":false,"provider_calls":0}),
    )
}
