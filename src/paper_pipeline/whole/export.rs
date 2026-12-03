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
    let (paper, archive) = source::published_edition(repo, &plan.input.base_revision, version)?;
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
                    && context.work["authors"] == work["authors"]
                    && context.work["title"] == work["title"],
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
    ensure(
        work["current_version"] == version
            && work["source"]["sha256"] == sha(&archive)
            && work["source"]["bytes"] == archive.len(),
        "published archive binding differs",
    )?;
    let legacy_tex_name = plan.source_preparation.as_ref().map_or_else(
        || {
            plan.sources.iter().any(|source| {
                crate::source_members::relative(&source.member.path, version)
                    .is_ok_and(|path| path == crate::source_members::LEGACY_TEX_MEMBER)
            })
        },
        |context| {
            context
                .archive_members
                .contains_key(crate::source_members::LEGACY_TEX_MEMBER)
        },
    );
    let derivative = plan
        .source_preparation
        .as_ref()
        .and_then(|context| context.pdf_reading.as_ref());
    let package = if let Some(reading) = derivative {
        let context = plan.source_preparation.as_ref().unwrap();
        crate::source_reading::validate(context, &plan.sources, &plan.input.base_revision)?;
        crate::source_reading::verify_git(repo, reading, &plan.sources[0].text)?;
        crate::source_members::Package {
            format: if archive.starts_with(b"%PDF-") {
                "pdf"
            } else {
                "opaque"
            },
            members: BTreeMap::new(),
        }
    } else {
        crate::source_members::parse_saved(&archive, legacy_tex_name)?
    };
    let mut members = BTreeMap::new();
    let mut audited = BTreeSet::new();
    if let Some(reading) = derivative {
        audited.insert(reading.text_member.path.clone());
    }
    for (name, bytes) in package.members {
        let relative = crate::source_members::relative(&name, version)?;
        let source = plan.sources.iter().find(|source| {
            crate::source_members::relative(&source.member.path, version)
                .is_ok_and(|p| crate::source_members::same_member_name(package.format, p, relative))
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
        let original = store
            .get(s(&link["key"]))?
            .ok_or_else(|| Error::Dependency("original child checkpoint missing".into()))?;
        let checkpoints = super::super::revision::history(original, store)?;
        ensure(
            checkpoints.last().unwrap()["key"]
                == link["effective_key"].as_str().unwrap_or(s(&link["key"])),
            "effective correction differs from the original candidate history",
        )?;
        let mut history = Vec::new();
        for child in checkpoints {
            let key = s(&child["key"]);
            ensure(
                child["whole_paper"]["candidate"] == *candidate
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
            history.push(json!({"checkpoint":child,"producer":child_producer,"audit":child_audit,"finalized_proposal":finalized}));
        }
        children.push(json!({"entry_id":link["entry_id"],"original_key":link["key"],"effective_key":link["effective_key"],"history":history}));
    }
    let mut output = json!({"schema":"mathesis.prepared-source-export.v1","state":if run["phase"] == "prepared" || run["phase"] == "candidate_intake_complete" { "prepared" } else { "incomplete" },"package_audit_coverage":if derivative.is_some() {"pdf_text_layer"}else if complete {"complete"}else{"partial"},"audited_members":audited.len(),"archive_members":members.len(),"publication_identity_binding":binding,"original_phase":run["phase"],"plan":plan,"published_record_utf8":String::from_utf8(paper).map_err(|_|Error::Invalid("published record not UTF-8".into()))?,"archive":{"sha256":sha(&archive),"bytes":archive.len(),"base64":b64(&archive),"format":package.format,"members":members},"producer":producer,"audit":audit,"handoff":handoff,"children":children,"new_admission":false,"new_proof_credit":false,"provider_calls":0});
    if let Some(reading) = derivative {
        output["derived_reading"] = json!({"binding":reading,"text_utf8":plan.sources[0].text,"basis":"published_pdf_text"});
    }
    Ok(output)
}
