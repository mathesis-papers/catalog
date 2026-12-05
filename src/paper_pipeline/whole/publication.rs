//! Public, source-bound projection of completed preparation. The private
//! checkpoint ledger remains the authority for each original operation.
use super::*;
use crate::doi::Fetch;
use crate::github::{Http, APP};
mod adoption;
pub mod bank;
mod credit;
pub mod lean_check;
pub use adoption::adoption_files;

pub const FEED: &str = "prepared-paper-targets-index.json";
pub const PACKAGE_PREFIX: &str = "prepared-paper-targets/";
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 10_000;

pub fn managed(path: &str) -> bool {
    path == FEED
        || path
            .strip_prefix(PACKAGE_PREFIX)
            .is_some_and(|name| matches(r"^[a-f0-9]{64}\.json$", name))
}

fn original_output(store: &mut dyn Checkpoints, expected: &Value, stage: &str) -> Result<Vec<u8>> {
    let op = store
        .get(s(&expected["key"]))?
        .ok_or_else(|| Error::Dependency(format!("original {stage} operation missing")))?;
    let bytes = store
        .bytes(&output_path(&op, stage))?
        .ok_or_else(|| Error::Dependency(format!("original {stage} output missing")))?;
    for field in [
        "schema",
        "kind",
        "key",
        "identity",
        "execution_backend",
        "idempotency_key",
    ] {
        ensure(
            op[field] == expected[field],
            "saved operation identity differs",
        )?;
    }
    ensure(
        op["phase"] == "awaiting_review"
            && op["output_saved"] == true
            && op["output_sha256"] == sha(&bytes)
            && same_paper_request(&op["request"], &expected["request"])?
            && bytes.len() <= CAP,
        "original operation bytes or request differs",
    )?;
    provider::request_bytes(&op)?;
    terminal_receipt(&op, store)?;
    Ok(bytes)
}

fn whole_outputs(
    run: &Value,
    plan: &Plan,
    store: &mut dyn Checkpoints,
) -> Result<(Handoff, Value)> {
    let backend = s(&run["execution_backend"]);
    let workspace = s(&run["execution_workspace"]);
    let mut results = Vec::new();
    for (stage, name) in [
        (Stage::Proposal, "whole-paper-proposal"),
        (Stage::Audit, "whole-paper-audit"),
    ] {
        let operation_key = source::operation_key(plan, stage);
        let op = store
            .get(&operation_key)?
            .ok_or_else(|| Error::Dependency(format!("original {name} operation missing")))?;
        let expected = source::operation(
            plan,
            stage,
            results.first().map(Vec::as_slice),
            backend,
            workspace,
            provider::origin(&op),
        )?;
        results.push(original_output(store, &expected, name)?);
    }
    let handoff = source::validate(plan, &results[0], &results[1])?;
    let serialized = serde_json::to_value(&handoff)?;
    let bytes = packed(&serialized);
    let path = evidence_path(&plan.key, "handoff");
    ensure(
        handoff.audit.disposition == AuditDisposition::Supported
            && run["handoff"] == serialized
            && run["handoff_sha256"] == sha(&bytes)
            && run["handoff_path"] == path
            && store.bytes(&path)?.as_deref() == Some(bytes.as_slice()),
        "saved independently supported handoff differs",
    )?;
    Ok((
        handoff,
        json!({"whole_key":plan.key,"whole_proposal_sha256":sha(&results[0]),"whole_audit_sha256":sha(&results[1])}),
    ))
}

fn child_output(
    child: &Value,
    store: &mut dyn Checkpoints,
    backend: &str,
    workspace: &str,
) -> Result<Value> {
    super::super::revision::gate(child, store)?;
    ensure(
        child["phase"] == "prepared"
            && independent(child)
            && child["registry"].is_null()
            && child["candidate_registry"].is_null()
            && child["proof_credit"] == false
            && child["maintenance"].is_null()
            && child["publication"].is_null(),
        "target lacks independent source preparation",
    )?;
    let mut producer_child = child.clone();
    producer_child.as_object_mut().unwrap().remove("proposal");
    let read_stage = |run: &Value, stage: &str, store: &mut dyn Checkpoints| -> Result<Vec<u8>> {
        let key = operation_key(run, stage);
        let op = store
            .get(&key)?
            .ok_or_else(|| Error::Dependency(format!("original target {stage} missing")))?;
        let expected = operation(run, stage, backend, workspace, provider::origin(&op))?;
        original_output(store, &expected, stage)
    };
    let raw = read_stage(&producer_child, "proposal", store)?;
    let proposal = finalize_proposal(child, &raw)?;
    let audit = read_stage(child, "audit", store)?;
    let parsed: Value = serde_json::from_slice(&audit)?;
    ensure(
        child["proposal"] == proposal
            && child["producer_raw_sha256"] == sha(&raw)
            && child["proposal_sha256"] == sha(&packed(&proposal))
            && child["audit"] == parsed
            && child["audit_sha256"] == sha(&audit)
            && parsed["disposition"] == "supported",
        "original per-target proposal or audit differs",
    )?;
    let checked = validate_preparation(child)?;
    ensure(
        checked["state"] == "prepared"
            && checked["admitted"] == false
            && checked["proof_credit"] == false
            && checked["validation"] == child["validation"]
            && checked["target_digest"] == proposal["target"]["target_digest"],
        "retained independent preparation check differs",
    )?;
    Ok(proposal)
}

fn public_text(value: &str, limit: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= limit
        && !value
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

fn reading(proposal: &Value) -> Result<Value> {
    let mut reading = json!({});
    for locale in ["en", "zh"] {
        for (field, limit) in [
            ("title", 2_000),
            ("statement", 60_000),
            ("motivation", 20_000),
            ("credit", 20_000),
            ("contribution", 20_000),
        ] {
            let value = s(&proposal["reading"][locale][field]);
            ensure(
                public_text(value, limit),
                "incomplete public mathematical reading",
            )?;
            reading[locale][field] = json!(value);
        }
    }
    Ok(reading)
}

/// Read current public detail without selecting a historical edition.
pub(crate) fn current_source(
    work: &Value,
    fetch: &dyn Fetch,
) -> Result<Option<(&'static str, Value)>> {
    let detail_at = |path: &str| -> Result<Value> {
        Ok(serde_json::from_slice(
            &fetch.fetch(&format!("{APP}{path}"), MAX_BYTES)?,
        )?)
    };
    let work_key = urlpart(s(&work["work"]));
    let (lane, detail) = match detail_at(&format!("/api/v1/collected-papers/{work_key}")) {
        Ok(detail) => {
            if detail["id"] != work["work"]
                || !same_version(&detail["revision"], &work["current_version"])
                || detail["license"] != work["license"]
            {
                return Ok(None);
            }
            ("collection", detail)
        }
        Err(Error::Http { status: 404, .. }) if s(&work["record"]).starts_with("WP-") => {
            let record = urlpart(s(&work["record"]));
            match detail_at(&format!("/api/v1/papers/{record}")) {
                Ok(detail) if detail["publication"]["version"] == work["current_version"] => {
                    ("record", detail)
                }
                Ok(_) | Err(Error::Http { status: 404, .. }) => return Ok(None),
                Err(error) => return Err(error),
            }
        }
        Err(Error::Http { status: 404, .. }) => return Ok(None),
        Err(error) => return Err(error),
    };
    let (kind, descriptor, authors, title) = if lane == "collection" {
        (
            "collected",
            &detail["source"],
            &detail["authors"],
            &detail["title"],
        )
    } else {
        if detail["summary"]["archive_consent"] != true
            || detail["archive"]["marker"] != "public-archive-2026-11-12"
            || detail["archive"]["licence"] != "CC-BY-4.0"
            || detail["summary"]["record"] != work["record"]
        {
            return Ok(None);
        }
        (
            "record",
            &detail["archive"]["source"],
            &detail["summary"]["authors"],
            &detail["summary"]["title"],
        )
    };
    if descriptor != &work["source"] || authors != &work["authors"] || title != &work["title"] {
        return Ok(None);
    }
    Ok(Some((kind, descriptor.clone())))
}

/// The public projection also reads and measures the bounded archive bytes.
fn current_archive(work: &Value, http: &Http) -> Result<Option<(&'static str, Vec<u8>)>> {
    let Some((kind, descriptor)) = current_source(work, http)? else {
        return Ok(None);
    };
    let url = s(&descriptor["url"]);
    ensure(
        url.starts_with("/api/v1/") && !url.contains(".."),
        "invalid public archive URL",
    )?;
    let bytes = http.get(&format!("{APP}{url}"), crate::source_members::ARCHIVE_LIMIT)?;
    ensure(
        descriptor["sha256"] == sha(&bytes) && descriptor["bytes"] == bytes.len(),
        "live public archive bytes differ",
    )?;
    Ok(Some((kind, bytes)))
}

fn project_run(
    run: &Value,
    work: &Value,
    mapping: &Value,
    kind: &str,
    archive: &[u8],
    store: &mut dyn Checkpoints,
    credit_corrections: &BTreeMap<String, credit::Correction>,
    with_template: bool,
) -> Result<Vec<(Value, String, Vec<u8>)>> {
    let plan = saved_plan(run)?;
    revision::gate(run, store)?;
    let context = plan
        .source_preparation
        .as_ref()
        .ok_or_else(|| Error::Invalid("missing source-first provenance".into()))?;
    ensure(
        crate::paper_pipeline::reconcile::source_identity(work)? == run["published_source"]
            && crate::paper_pipeline::reconcile::source_identity(&context.work)?
                == run["published_source"]
            && ["title", "authors", "license", "source"]
                .iter()
                .all(|field| context.work[*field] == work[*field])
            && work["source"]["sha256"] == sha(archive)
            && work["source"]["bytes"] == archive.len(),
        "prepared work differs from current source edition",
    )?;
    let mapped = mapping[s(&work["work"])]
        .as_str()
        .map(|name| format!("{}/{name}", crate::github::ORG));
    ensure(
        mapped.as_deref() == Some(&context.current_repository)
            || work["repository_url"]
                == format!("https://github.com/{}", context.current_repository),
        "prepared repository is outside current publication mapping",
    )?;
    let package = if context.pdf_reading.is_some() {
        None
    } else {
        Some(crate::source_members::parse_saved(
            archive,
            context
                .archive_members
                .contains_key(crate::source_members::LEGACY_TEX_MEMBER),
        )?)
    };
    let mut source_members = BTreeMap::new();
    if let Some(reading) = &context.pdf_reading {
        crate::source_reading::validate(context, &plan.sources, &plan.input.base_revision)?;
        source_members.insert(
            reading.text_member.path.as_str(),
            ("published_pdf_text", plan.sources[0].text.as_str()),
        );
    } else if let Some(package) = &package {
        ensure(
            package.format == context.archive_format
                && package.members.len() == context.archive_members.len()
                && plan.sources.len() == package.members.len(),
            "prepared plan does not cover the complete source archive",
        )?;
        for (name, bytes) in &package.members {
            let member = context
                .archive_members
                .get(name)
                .ok_or_else(|| Error::Invalid("archive member absent from prepared plan".into()))?;
            let pinned = plan
                .sources
                .iter()
                .find(|source| source.member == *member)
                .ok_or_else(|| Error::Invalid("prepared manuscript member missing".into()))?;
            ensure(
                pinned.text.as_bytes() == bytes && member.sha256 == sha(bytes),
                "prepared manuscript differs from exact current archive bytes",
            )?;
            source_members.insert(member.path.as_str(), (name.as_str(), pinned.text.as_str()));
        }
    }
    let (handoff, whole_provenance) = whole_outputs(run, &plan, store)?;
    // A completed run must account for its whole original handoff. A run
    // still preparing other candidates publishes only its children that have
    // independently completed proposal and source audit.
    let complete = run["phase"] == "prepared";
    ensure(
        if complete {
            arr(&run["children"]).len() == handoff.candidates.len() && run["active_child"].is_null()
        } else {
            arr(&run["children"]).len() <= handoff.candidates.len()
        },
        "prepared candidate set differs from original handoff",
    )?;
    let selections = handoff
        .inventory
        .selection
        .as_ref()
        .ok_or_else(|| Error::Invalid("prepared priority missing".into()))?;
    let ids: BTreeMap<_, _> = handoff
        .candidates
        .iter()
        .map(|c| {
            (
                c.entry_id.as_str(),
                format!("{}/{}", plan.input.repository, s(&c.intake["target_id"])),
            )
        })
        .collect();
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for link in arr(&run["children"]) {
        let entry = s(&link["entry_id"]);
        ensure(seen.insert(entry), "duplicate prepared entry")?;
        let candidate = handoff
            .candidates
            .iter()
            .find(|candidate| candidate.entry_id == entry)
            .ok_or_else(|| Error::Invalid("prepared child absent from handoff".into()))?;
        let original = store
            .get(s(&link["key"]))?
            .ok_or_else(|| Error::Dependency("original prepared child missing".into()))?;
        let child = super::super::revision::effective(original.clone(), store)?;
        if !complete && child["phase"] != "prepared" {
            continue;
        }
        let expected_context = child_context(
            &plan,
            &handoff,
            candidate,
            s(&run["handoff_path"]),
            &run["handoff_sha256"],
        )?;
        let input: &Value = &candidate.intake;
        let source = input["source"].clone();
        let (_, source_utf8) = source_members
            .get(s(&source["path"]))
            .ok_or_else(|| Error::Invalid("selected prepared member missing".into()))?;
        let expected_plan = independent_plan(
            &serde_json::from_value(input.clone())?,
            (*source_utf8).to_owned(),
            &plan,
            expected_context.clone(),
        )?;
        ensure(
            original["key"] == expected_plan["key"]
                && original["identity"] == expected_plan["identity"]
                && child["identity"] == expected_plan["identity"]
                && child["whole_paper"] == expected_context
                && child["source_bytes"] == *source_utf8
                && link["intake"] == *input
                && (child["key"] == link["key"] && link["effective_key"].is_null()
                    || child["key"] == link["effective_key"]),
            "prepared child differs from original selected source and profile",
        )?;
        let proposal = child_output(
            &child,
            store,
            s(&run["execution_backend"]),
            s(&run["execution_workspace"]),
        )?;
        let reading = reading(&proposal)?;
        let selection = selections
            .get(entry)
            .ok_or_else(|| Error::Invalid("prepared priority absent".into()))?;
        let priority = match selection.priority {
            1 => "start_here",
            2..=3 => "next",
            _ => "deep",
        };
        let dependencies: Vec<_> = candidate
            .dependency_entries
            .iter()
            .map(|id| json!({"entry_id":id,"target_identity":ids.get(id.as_str())}))
            .collect();
        let mut provenance = whole_provenance.clone();
        provenance["child_key"] = child["key"].clone();
        provenance["proposal_sha256"] = child["proposal_sha256"].clone();
        provenance["audit_sha256"] = child["audit_sha256"].clone();
        let mut source = source;
        source["kind"] = json!(kind);
        let path = s(&source["path"]);
        let authors: Vec<_> = arr(&work["authors"])
            .iter()
            .map(|author| s(&author["name"]))
            .collect();
        ensure(
            source["authors"] == json!(authors)
                && !authors.is_empty()
                && authors.len() <= 200
                && authors.iter().all(|name| public_text(name, 500))
                && source["revision"] == plan.input.base_revision
                && public_text(s(&source["locator"]), 4000)
                && public_text(s(&source["prior_credit"]), 20_000)
                && path.len() <= 2048
                && !path.contains(['\\', '\0', '\r', '\n', '?', '#'])
                && public_text(s(&proposal["target"]["lean"]), 256 * 1024)
                && (kind != "record" || s(&work["work"]).starts_with("WP-")),
            "prepared source metadata exceeds public projection bounds",
        )?;
        let encoded = path.split('/').map(urlpart).collect::<Vec<_>>().join("/");
        source["url"] = json!(format!(
            "https://github.com/{}/blob/{}/{encoded}",
            context.current_repository, plan.input.base_revision
        ));
        source["bytes"] = json!(source_utf8.len());
        if let Some(reading) = &context.pdf_reading {
            source["reading"] = json!({"protocol":crate::source_reading::PROTOCOL,"receipt_sha256":reading.receipt_sha256,"pdf_sha256":reading.receipt["pdf"]["sha256"],"pdf_url":reading.receipt["pdf_url"]});
        }
        let identity = &ids[entry];
        let mut row = json!({"identity":identity,"status":"prepared","work":work["work"],"version":work["current_version"],"archive_sha256":work["source"]["sha256"],
            "repository":{"id":context.repository_id,"origin":plan.input.repository,"current":context.current_repository,"revision":plan.input.base_revision,"tree":context.tree},
            "source":source,"target":{"id":input["target_id"],"kind":input["kind"],"sha256":proposal["target"]["target_digest"],"lean":proposal["target"]["lean"],"environment":environment(&child),"reading":reading},
            "selection":{"priority":priority,"reason":{"en":reading["en"]["motivation"],"zh":reading["zh"]["motivation"]},"dependencies":dependencies},"provenance":provenance});
        // A statement that failed pinned elaboration is never offered, with
        // or without the template projection.
        let digest = s(&row["target"]["sha256"]);
        let saved =
            store.prepared_check(&lean_check::key(digest, &row["target"]["environment"]))?;
        if lean_check::projection(saved.as_ref(), digest).is_none() {
            eprintln!("prepared target {identity} withheld: its exact statement failed pinned Lean elaboration");
            continue;
        }
        if with_template {
            let Some(block) = template(&handoff, candidate, input, &row["target"], store)? else {
                eprintln!("prepared target {identity} withheld: its exact statement failed pinned Lean elaboration");
                continue;
            };
            row["template"] = block;
        }
        if let Some(correction) = credit_corrections.get(identity) {
            correction.apply(&mut row)?;
        }
        let path = format!("{PACKAGE_PREFIX}{}.json", sha(identity.as_bytes()));
        let bytes = packed(
            &json!({"schema":"mathesis.prepared-paper-target-package.v1","identity":row["identity"],"work":row["work"],"version":row["version"],"archive_sha256":row["archive_sha256"],"repository":row["repository"],"source":row["source"],"target":row["target"],"source_utf8":source_utf8}),
        );
        ensure(
            bytes.len() <= MAX_BYTES,
            "prepared public source package exceeds bound",
        )?;
        row["package"] = json!({"path":path,"sha256":sha(&bytes)});
        rows.push((row, path, bytes));
    }
    Ok(rows)
}

/// The unified formalization-target template of one prepared row, built only
/// from the audited handoff and the saved statement check: no model call.
/// `None` withholds a row whose exact statement failed pinned elaboration.
fn template(
    handoff: &Handoff,
    candidate: &source::Candidate,
    input: &Value,
    target: &Value,
    store: &mut dyn Checkpoints,
) -> Result<Option<Value>> {
    let entry = handoff
        .inventory
        .entries
        .iter()
        .find(|entry| entry.id == candidate.entry_id)
        .ok_or_else(|| Error::Invalid("prepared template entry absent from inventory".into()))?;
    let role = serde_json::to_value(entry.role)?;
    let status = match (s(&input["kind"]), s(&role)) {
        ("open-question", "open_question") => "open",
        ("written-result", "main_result" | "key_lemma" | "other_result") => {
            "awaiting_formalization"
        }
        _ => {
            return Err(Error::Invalid(
                "prepared template role differs from target kind".into(),
            ))
        }
    };
    ensure(
        entry.disposition == source::Disposition::Candidate,
        "only new candidates enter the prepared template",
    )?;
    let mut fields = serde_json::Map::new();
    for name in [
        "definitions",
        "domains",
        "quantifiers",
        "assumptions",
        "conclusions",
        "boundaries",
        "nonvacuity",
        "why_useful",
    ] {
        fields.insert(name.into(), input["brief"][name].clone());
    }
    fields.insert("prerequisites".into(), json!(candidate.prerequisites.text));
    ensure(
        fields
            .values()
            .all(|value| value.as_str().is_some_and(|text| public_text(text, 20_000))),
        "prepared template field exceeds public projection bounds",
    )?;
    let digest = s(&target["sha256"]);
    let saved = store.prepared_check(&lean_check::key(digest, &target["environment"]))?;
    let Some(check) = lean_check::projection(saved.as_ref(), digest) else {
        return Ok(None);
    };
    Ok(Some(
        json!({"schema":"mathesis.formalization-target-template.v1","role":role,"status":status,
        "fields":fields,"coverage":{"state":"new","checked":["paper_repository_targets"],"external":"not_checked"},
        "lean_check":check}),
    ))
}

pub fn project(
    store: &mut dyn Checkpoints,
    works: &BTreeMap<String, Value>,
    mapping: &Value,
    http: &Http,
) -> Result<BTreeMap<String, Vec<u8>>> {
    project_with(store, works, mapping, http, false, &[])
}

/// `with_template` adds the unified template block; enable it only after the
/// consuming Mathesis deployment accepts it (its index parser is strict).
pub fn project_with(
    store: &mut dyn Checkpoints,
    works: &BTreeMap<String, Value>,
    mapping: &Value,
    http: &Http,
    with_template: bool,
    banks: &[Value],
) -> Result<BTreeMap<String, Vec<u8>>> {
    let credit_corrections = credit::load()?;
    let mut rows = BTreeMap::new();
    let mut files = BTreeMap::new();
    for run in store.jobs()?.into_iter().filter(|run| {
        run["kind"] == KIND
            && run["plan"]["source_preparation"].is_object()
            && (run["phase"] == "prepared" || !arr(&run["children"]).is_empty())
    }) {
        let Some(work) = works.get(s(&run["published_source"]["work"])) else {
            continue;
        };
        // One paper's unavailable source or inconsistent evidence withholds
        // only that paper; it never empties the shared prepared feed.
        let projected = (|| -> Result<Vec<(Value, String, Vec<u8>)>> {
            if run["published_source"] != crate::paper_pipeline::reconcile::source_identity(work)? {
                return Ok(Vec::new());
            }
            let Some((kind, archive)) = current_archive(work, http)? else {
                return Ok(Vec::new());
            };
            let plan = saved_plan(&run)?;
            if let Some(reading) = plan
                .source_preparation
                .as_ref()
                .and_then(|context| context.pdf_reading.as_ref())
            {
                if !crate::source_reading::live_matches(http, work, reading)? {
                    return Ok(Vec::new());
                }
            }
            project_run(
                &run,
                work,
                mapping,
                kind,
                &archive,
                store,
                &credit_corrections,
                with_template,
            )
        })();
        let projected = match projected {
            Ok(projected) => projected,
            Err(error) => {
                eprintln!(
                    "prepared targets withheld for whole-paper run {}: {error}",
                    s(&run["key"])
                );
                continue;
            }
        };
        for (row, path, bytes) in projected {
            ensure(
                rows.insert(s(&row["identity"]).to_owned(), row).is_none()
                    && files.insert(path, bytes).is_none(),
                "duplicate prepared target identity",
            )?;
        }
    }
    // Directly prepared bank entries: one paper's stale or inconsistent bank
    // withholds only that paper.
    for bank_file in banks {
        let Some(work) = works.get(s(&bank_file["work"])) else {
            continue;
        };
        let projected = (|| -> Result<Vec<(Value, String, Vec<u8>)>> {
            let Some((kind, archive)) = current_archive(work, http)? else {
                return Ok(Vec::new());
            };
            bank::project_bank(
                bank_file,
                work,
                mapping,
                kind,
                &archive,
                http,
                store,
                with_template,
            )
        })();
        match projected {
            Ok(projected) => {
                for (row, path, bytes) in projected {
                    ensure(
                        rows.insert(s(&row["identity"]).to_owned(), row).is_none()
                            && files.insert(path, bytes).is_none(),
                        "duplicate prepared target identity",
                    )?;
                }
            }
            Err(error) => eprintln!(
                "prepared bank withheld for work {}: {error}",
                s(&bank_file["work"])
            ),
        }
    }
    let feed = packed(
        &json!({"schema":"mathesis.prepared-paper-targets-index.v1","generated_at":now(),"targets":rows.values().collect::<Vec<_>>()}),
    );
    ensure(
        rows.len() <= MAX_ROWS && feed.len() <= MAX_BYTES,
        "prepared paper target index exceeds feed bounds",
    )?;
    files.insert(FEED.into(), feed);
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_record_requires_current_archive_consent() {
        struct Record(Value);
        impl Fetch for Record {
            fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
                if url == format!("{APP}/api/v1/papers/WP-2026-0001") {
                    return Ok(packed(&self.0));
                }
                assert_eq!(url, format!("{APP}/api/v1/collected-papers/WP-2026-0001"));
                Err(Error::Http {
                    service: "fixture".into(),
                    method: "GET".into(),
                    path: url.into(),
                    status: 404,
                    code: None,
                    field: None,
                    diagnostic: String::new(),
                })
            }
        }
        let source =
            json!({"url":"/api/v1/papers/WP-2026-0001/source","sha256":"f".repeat(64),"bytes":10});
        let work = json!({"work":"WP-2026-0001","record":"WP-2026-0001","license":"CC-BY-4.0",
            "current_version":2,"source":source,"authors":[],"title":"Fixture"});
        let mut record = Record(json!({"publication":{"version":2},"summary":{
            "record":work["record"],"authors":[],"title":"Fixture","archive_consent":true},
            "archive":{"source":source,"marker":"public-archive-2026-11-12","licence":"CC-BY-4.0"}}));
        assert_eq!(
            current_source(&work, &record).unwrap(),
            Some(("record", source))
        );
        record.0["summary"]["archive_consent"] = json!(false);
        assert!(current_source(&work, &record).unwrap().is_none());
        record.0["summary"]["archive_consent"] = json!(true);
        record.0["publication"]["version"] = json!(3);
        assert!(current_source(&work, &record).unwrap().is_none());
    }

    #[test]
    fn public_reading_whitelists_fields_and_uses_consumer_bounds() {
        let reading_source = json!({"title":"A closed-window bound","statement":"A complete quantified proposition.",
            "motivation":"A quantitative inference at both endpoints.","credit":"Original manuscript authors.",
            "contribution":"The dip bounds the two thresholds.","private_review":"private raw audit"});
        let mut proposal = json!({"reading":{"en":reading_source,"zh":reading_source},"review_scope":{"private":"no projection"}});
        let public = reading(&proposal).unwrap();
        for locale in ["en", "zh"] {
            assert_eq!(public[locale].as_object().unwrap().len(), 5);
            assert!(public[locale].get("private_review").is_none());
        }
        proposal["reading"]["en"]["statement"] = json!("a".repeat(60_000));
        assert!(reading(&proposal).is_ok());
        proposal["reading"]["en"]["title"] = json!("a".repeat(2001));
        assert!(reading(&proposal).is_err());
    }

    #[test]
    fn configured_native_harness_exposes_independent_preparation() {
        if std::env::var_os("MATHESIS_PROOF_HARNESS_BINARY").is_none() {
            return;
        }
        let profile =
            preparation("paper-preparation-profile", json!({"profile":"mathlib"})).unwrap();
        assert_eq!(profile["schema"], "mathesis.paper-preparation-profile.v1");
        for (path, bytes) in object(&profile["files"]).unwrap() {
            assert_eq!(profile["file_sha256"][path], sha(s(bytes).as_bytes()));
        }
        let result = preparation(
            "paper-validate-independent",
            json!({"repository":"fixture/paper","profile":profile,"target_id":"fixture","proposal":{},"audit":{},"source":"fixture"}),
        );
        let failure = result.unwrap_err().to_string();
        assert!(
            failure.contains("incomplete paper review scope"),
            "{failure}"
        );
    }

    #[test]
    fn one_runs_projection_error_withholds_only_that_run_and_never_fails_the_feed() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Rehearsal::open(temp.path()).unwrap();
        let run = |key: &str, phase: &str, work: &str, children: Value| {
            json!({"kind":KIND,"schema":KIND,"key":key.repeat(64),"phase":phase,
            "plan":{"source_preparation":{}},"children":children,"published_source":{"work":work}})
        };
        // Still preparing, but already holding a child: now projected, and its
        // work facts are ineligible, so the first step of its projection fails.
        store
            .save(&run(
                "a",
                "awaiting_preparation",
                "ineligible",
                json!([{"entry_id":"x"}]),
            ))
            .unwrap();
        // A completed run whose work facts are equally unusable.
        store
            .save(&run("b", "prepared", "ineligible", json!([])))
            .unwrap();
        // A completed run whose work is absent from the current facts.
        store
            .save(&run("c", "prepared", "absent", json!([])))
            .unwrap();
        // Still preparing with no child yet: not a projection candidate.
        store
            .save(&run("d", "awaiting_preparation", "ineligible", json!([])))
            .unwrap();
        let works = BTreeMap::from([(
            "ineligible".to_owned(),
            json!({"work":"ineligible","publication":"private"}),
        )]);
        let files = project(&mut store, &works, &json!({}), &Http::new().unwrap()).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), [&FEED.to_owned()]);
        let feed: Value = serde_json::from_slice(&files[FEED]).unwrap();
        assert_eq!(feed["schema"], "mathesis.prepared-paper-targets-index.v1");
        assert_eq!(feed["targets"], json!([]));
    }

    #[test]
    fn prepared_publisher_only_owns_its_feed_and_valid_package_paths() {
        assert!(managed(FEED));
        assert!(managed(&format!("{PACKAGE_PREFIX}{}.json", "a".repeat(64))));
        assert!(!managed("paper-targets-index.json"));
        assert!(!managed("prepared-paper-targets/other.json"));
        assert!(!managed("prepared-paper-targets/private/operation.json"));
    }
}

#[cfg(test)]
mod ledger_tests {
    use super::*;
    use crate::github::ledger_tests::Git;

    #[test]
    fn private_adoption_repeats_exactly_and_refuses_state_conflicts() {
        let key = "e".repeat(64);
        let identity = json!({"work":"fixture","version":1,"source_archive_sha256":"a".repeat(64)});
        let run = json!({"kind":KIND,"phase":"prepared","key":key,"execution_backend":"local-codex","published_source":identity});
        let operation = "f".repeat(64);
        let plan_path = format!("whole-paper/{key}/plan.json");
        let files = BTreeMap::from([
            (format!("jobs/{key}.json"), packed(&run)),
            (plan_path.clone(), b"saved original plan".to_vec()),
            (
                format!("paper-sources/{operation}/whole-paper-audit.json"),
                b"saved audit".to_vec(),
            ),
        ]);
        let mut git = Git::new(&BTreeMap::new());
        let state = git.objects.clone();
        let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
        ledger.adopt_prepared(&run, &files).unwrap();
        assert_eq!(state.lock().unwrap().files(), files);
        ledger.adopt_prepared(&run, &files).unwrap();
        assert_eq!(state.lock().unwrap().files(), files);
        let mut changed = files.clone();
        changed.insert(plan_path, b"replacement plan".to_vec());
        assert!(ledger.adopt_prepared(&run, &changed).is_err());
        assert_eq!(state.lock().unwrap().files(), files);

        let other = json!({"kind":KIND,"phase":"awaiting_preparation","key":"a".repeat(64),"published_source":identity});
        let other_files =
            BTreeMap::from([(format!("jobs/{}.json", s(&other["key"])), packed(&other))]);
        let mut git = Git::new(&other_files);
        let state = git.objects.clone();
        assert!(Ledger::new(&mut git, "production-state")
            .unwrap()
            .adopt_prepared(&run, &files)
            .is_err());
        assert_eq!(state.lock().unwrap().files(), other_files);
    }
}

#[cfg(test)]
mod template_tests {
    use super::*;

    /// Only the saved statement check is consulted by the template builder.
    struct Checks(Option<Value>);
    impl Checkpoints for Checks {
        fn get(&mut self, _: &str) -> Result<Option<Value>> {
            unreachable!()
        }
        fn jobs(&mut self) -> Result<Vec<Value>> {
            unreachable!()
        }
        fn create(&mut self, _: &Value) -> Result<()> {
            unreachable!()
        }
        fn save(&mut self, _: &Value) -> Result<()> {
            unreachable!()
        }
        fn bytes(&mut self, _: &str) -> Result<Option<Vec<u8>>> {
            unreachable!()
        }
        fn preserve(&mut self, _: &Value, _: &str, _: &[u8]) -> Result<()> {
            unreachable!()
        }
        fn prepared_check(&mut self, _: &str) -> Result<Option<Value>> {
            Ok(self.0.clone())
        }
    }

    fn handoff() -> Handoff {
        use crate::whole_paper::tests::{audit, fixture, proposal};
        let plan = fixture();
        let output = serde_json::to_vec(&proposal(&plan)).unwrap();
        let review = serde_json::to_vec(&audit(&plan, &output)).unwrap();
        source::validate(&plan, &output, &review).unwrap()
    }

    #[test]
    fn template_carries_the_audited_fields_role_status_and_statement_check() {
        let handoff = handoff();
        let candidate = &handoff.candidates[0];
        let environment =
            json!({"lean_toolchain":"leanprover/lean4:v4.35.0","mathlib_revision":"5".repeat(40)});
        let digest = "d".repeat(64);
        let target = json!({"sha256":digest,"environment":environment});

        let pending = template(
            &handoff,
            candidate,
            &candidate.intake,
            &target,
            &mut Checks(None),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            pending["schema"],
            "mathesis.formalization-target-template.v1"
        );
        assert_eq!(pending["role"], "main_result");
        assert_eq!(pending["status"], "awaiting_formalization");
        assert_eq!(pending["lean_check"], json!({"state":"pending"}));
        assert_eq!(pending["coverage"]["external"], "not_checked");
        let fields = pending["fields"].as_object().unwrap();
        assert_eq!(fields.len(), 9);
        for name in [
            "definitions",
            "quantifiers",
            "assumptions",
            "conclusions",
            "boundaries",
            "why_useful",
        ] {
            assert_eq!(fields[name], candidate.intake["brief"][name]);
        }
        assert_eq!(fields["prerequisites"], json!(candidate.prerequisites.text));

        let passed = json!({"schema":lean_check::SCHEMA,"state":"passed","checker":lean_check::CHECKER,
            "closed_prop_guard":true,"target_sha256":digest,"checked_at":"2026-12-04T00:00:00Z"});
        let checked = template(
            &handoff,
            candidate,
            &candidate.intake,
            &target,
            &mut Checks(Some(passed)),
        )
        .unwrap()
        .unwrap();
        assert_eq!(checked["lean_check"]["state"], "passed");
        assert_eq!(checked["lean_check"]["target_sha256"], digest);

        let failed = json!({"schema":lean_check::SCHEMA,"state":"failed","target_sha256":digest});
        assert!(template(
            &handoff,
            candidate,
            &candidate.intake,
            &target,
            &mut Checks(Some(failed))
        )
        .unwrap()
        .is_none());

        let mut open = candidate.intake.clone();
        open["kind"] = json!("open-question");
        assert!(template(&handoff, candidate, &open, &target, &mut Checks(None)).is_err());
    }
}
