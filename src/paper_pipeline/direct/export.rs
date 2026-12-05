//! Export a prepared work into the reviewed bank (`prepared-batch/<work>.json`).
//!
//! Only entries whose pinned Lean check passed for the exact current bytes,
//! whose independent audit matched, whose mechanical checks are clean and
//! whose reading validated are exported; everything else is listed under
//! `withheld` with its reasons. Byte spans and digests are computed here from
//! the exact source bytes, never taken from a model. The bank projection
//! (`whole::publication::bank`) re-verifies all of it before publication.
use super::*;
use crate::paper_pipeline::whole::publication::bank;

const CHECKER: &str = "mathesis.target-elaboration.v1";

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let mut all = vec!["git", "-C"];
    let path = repo.to_string_lossy();
    all.push(&path);
    all.extend(args);
    cmd(&all, None)
}

fn compact(v: &Value) -> Vec<u8> {
    serde_json::to_vec(&sorted(v)).expect("JSON value")
}

/// The source member most of a candidate's quotes come from.
fn main_member(quotes: &[Value]) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for q in quotes {
        *counts.entry(s(&q["member"])).or_default() += 1;
    }
    let best = counts.values().copied().max()?;
    // Ties resolve to the first member quoted.
    quotes
        .iter()
        .map(|q| s(&q["member"]))
        .find(|m| counts[m] == best)
        .map(str::to_owned)
}

pub fn export(cfg: &Config, w: &Value, dir: &Path) -> Result<Value> {
    let work = s(&w["work"]);
    if !dir.join("result.json").exists() || !dir.join("out/reading.json").exists() {
        return Ok(json!({"state": "not_ready"}));
    }
    let result = read(&dir.join("result.json"))?;
    let proposal_bytes = fs::read(dir.join("out/candidates.json"))?;
    let proposal: Value = serde_json::from_slice(&proposal_bytes)?;
    let cands: BTreeMap<&str, &Value> = arr(&proposal["candidates"])
        .iter()
        .map(|c| (s(&c["id"]), c))
        .collect();
    let audit_bytes = fs::read(dir.join("out/audit.json"))?;
    let audit_doc: Value = serde_json::from_slice(&audit_bytes)?;
    let audit: BTreeMap<&str, &Value> = arr(&audit_doc["candidates"])
        .iter()
        .map(|a| (s(&a["id"]), a))
        .collect();
    let reading_problems = validate::validate_reading(dir)?;
    let reading = read(&dir.join("out/reading.json"))?["entries"].clone();
    let checks = read(&dir.join("out/checks.json"))?;
    let problems = validate::validate(dir)?;
    let repo_dir = cfg.state.join("papers").join(s(&w["repository"]));
    let revision = git(&repo_dir, &["rev-parse", "HEAD"])?;
    let tree = git(&repo_dir, &["rev-parse", "HEAD^{tree}"])?;
    let version = w["current_version"]
        .as_u64()
        .ok_or_else(|| Error::Invalid(format!("{work} has no current version")))?;
    let archive = fs::read(repo_dir.join("source.archive"))?;
    ensure(
        sha(&archive) == s(&w["source"]["sha256"]),
        "paper archive differs from the current edition",
    )?;
    let whole_key = sha(&compact(
        &json!({"schema": bank::SCHEMA, "work": work, "version": version, "revision": revision}),
    ));
    let mut entries = Vec::new();
    let mut withheld = Vec::new();
    for row in arr(&result["candidates"]) {
        let id = s(&row["id"]);
        let c = cands
            .get(id)
            .ok_or_else(|| Error::Invalid(format!("result candidate {id} not proposed")))?;
        let check = &checks[id];
        let mut reasons = Vec::new();
        if check["state"] != "passed" {
            reasons.push("lean_check_not_passed".to_owned());
        }
        if audit.get(id).map(|a| &a["verdict"]) != Some(&json!("matches")) {
            reasons.push("audit_gap".to_owned());
        }
        if let Some(p) = problems.get(id).filter(|p| !p.is_empty()) {
            reasons.push(format!("mechanical:{}", p.join("; ")));
        }
        if !reading_problems.is_empty() || reading.get(id).is_none() {
            reasons.push("reading_invalid".to_owned());
        }
        let lean_path = dir.join(s(&c["lean_file"]));
        let lean = fs::read_to_string(&lean_path).unwrap_or_default();
        if sha(lean.as_bytes()) != s(&check["target_sha256"]) {
            reasons.push("lean_changed_after_check".to_owned());
        }
        let hold = |reasons: Vec<String>| json!({"candidate": id, "title": c["title"], "reasons": reasons});
        if !reasons.is_empty() {
            withheld.push(hold(reasons));
            continue;
        }
        let quotes = arr(&c["source"]);
        let member = main_member(quotes).ok_or_else(|| Error::Invalid("no source quote".into()))?;
        let rel = Path::new(&member)
            .strip_prefix("input/manuscript")
            .map_err(|_| Error::Invalid(format!("{id} quotes outside the manuscript")))?
            .to_path_buf();
        let data = fs::read(dir.join(&member))?;
        let versioned = Path::new(&format!("versions/v{version}/manuscript")).join(&rel);
        let path = if fs::read(repo_dir.join(&versioned)).is_ok_and(|b| b == data) {
            versioned
        } else {
            Path::new("manuscript").join(&rel)
        };
        if fs::read(repo_dir.join(&path)).ok().as_deref() != Some(&data[..]) {
            withheld.push(hold(vec!["source_member_drift".into()]));
            continue;
        }
        let mut spans = Vec::new();
        for (i, q) in quotes.iter().enumerate() {
            if s(&q["member"]) != member {
                continue;
            }
            let quote = s(&q["quote"]).as_bytes();
            let start = data
                .windows(quote.len().max(1))
                .position(|win| win == quote)
                .ok_or_else(|| {
                    Error::Invalid(format!("{id} quote {} not in source bytes", i + 1))
                })?;
            spans.push(format!(
                "quote_{}: bytes {start}..{} sha256 {}",
                i + 1,
                start + quote.len(),
                sha(quote)
            ));
        }
        let target_sha = s(&check["target_sha256"]).to_owned();
        let tid = format!(
            "direct-{}",
            &sha(&compact(
                &json!({"work": work, "version": version, "candidate": id,
                "target_sha256": target_sha})
            ))[..24]
        );
        let r = &reading[id];
        let role = s(&c["role"]);
        let fields: serde_json::Map<String, Value> = validate::FIELDS
            .iter()
            .map(|k| ((*k).to_owned(), c["fields"][*k].clone()))
            .collect();
        let a = audit[id];
        entries.push(json!({
            "id": tid, "candidate": id, "claims": c.get("claims").cloned().unwrap_or(json!([])),
            "kind": if role == "open_question" { "open-question" } else { "written-result" },
            "source": {"path": path.to_string_lossy(), "sha256": sha(&data), "bytes": data.len(),
                "locator": spans.join("; ")},
            "lean": lean, "target_sha256": target_sha,
            "environment": check["environment"],
            "lean_check": {"state": "passed", "checker": CHECKER, "target_sha256": target_sha,
                "closed_prop_guard": true, "checked_at": check["checked_at"]},
            "template": {"role": role,
                "status": if role == "open_question" { "open" } else { "awaiting_formalization" },
                "fields": fields},
            "reading": r["reading"],
            "selection": {"priority": r["priority"], "reason": r["reason"],
                "dependencies": r.get("dependencies").cloned().unwrap_or(json!([]))},
            "audit": {"verdict": "matches", "argument": a.get("argument").cloned().unwrap_or(json!(""))},
            "provenance": {"whole_key": whole_key,
                "child_key": sha(&compact(&json!({"whole_key": whole_key, "candidate": id}))),
                "whole_proposal_sha256": sha(&proposal_bytes),
                "whole_audit_sha256": sha(&audit_bytes),
                "proposal_sha256": sha(&compact(c)),
                "audit_sha256": sha(&compact(a))},
        }));
    }
    // Dependencies name candidates; keep exported ones, as target identities.
    let ids: BTreeMap<String, String> = entries
        .iter()
        .map(|e| (s(&e["candidate"]).to_owned(), s(&e["id"]).to_owned()))
        .collect();
    for e in &mut entries {
        let deps: Vec<Value> = arr(&e["selection"]["dependencies"])
            .iter()
            .filter_map(|d| {
                ids.get(s(d))
                    .map(|t| json!({"entry_id": s(d), "target_identity": t}))
            })
            .collect();
        e["selection"]["dependencies"] = json!(deps);
    }
    let names: Vec<Value> = arr(&w["authors"])
        .iter()
        .map(|a| a["name"].clone())
        .collect();
    let credit_keys = [
        "work",
        "current_version",
        "authors",
        "doi",
        "concept_doi",
        "license",
        "source",
    ];
    let credit: serde_json::Map<String, Value> = credit_keys
        .iter()
        .map(|k| ((*k).to_owned(), w.get(*k).cloned().unwrap_or(Value::Null)))
        .collect();
    let (exported, held) = (entries.len(), withheld.len());
    let doc = json!({
        "schema": bank::SCHEMA, "work": work, "version": version,
        "repository": {"name": format!("mathesis-papers/{}", s(&w["repository"])),
            "revision": revision, "tree": tree},
        "archive_sha256": sha(&archive),
        "authors": names,
        "prior_credit": legacy_json(&Value::Object(credit), true, false),
        "producer": {"method": "direct batch: producer with in-loop pinned Lean check, independent \
            auditor, one repair round on blocking issues, separate bilingual reading",
            "statement_check": CHECKER},
        "entries": entries,
        "withheld": withheld,
        "excluded": result.get("excluded").cloned().unwrap_or(json!([])),
    });
    save(
        &cfg.catalog.join(bank::DIR).join(format!("{work}.json")),
        &doc,
    )?;
    Ok(json!({"state": "exported", "entries": exported, "withheld": held}))
}
