//! Bounded export of the existing material QA receipts. Pictures belong in the
//! caller's artifact, not in paper sources or a second Git ledger.
use crate::{common::*, github::Ledger};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

const JSON_LIMIT: usize = 8 * 1024 * 1024;
const LOG_LIMIT: usize = 2 * 1024 * 1024;
const CONTACT_LIMIT: usize = 8 * 1024 * 1024;
const CONTACT_TOTAL: usize = 64 * 1024 * 1024;
const REPORTS: [&str; 6] = [
    "checkpoint.json",
    "qa/browser.json",
    "qa/pdfs.json",
    "qa/videos.json",
    "source-sha256.json",
    "site-sha256.json",
];

pub struct Evidence {
    pub receipt: Value,
    /// Only these bytes enter the existing checks/<key>/<digest>/ ledger.
    pub reports: BTreeMap<String, Vec<u8>>,
    contacts: BTreeMap<String, Vec<u8>>,
}

fn regular(run: &Path, name: &str, cap: usize, log: bool) -> Result<Option<(Vec<u8>, u64)>> {
    let path = confined(run, name)?;
    let metadata = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure(metadata.is_file(), "evidence is not a regular file")?;
    let bytes = if log {
        tail(&path, cap)?
    } else {
        read_cap(&path, cap)?
    };
    ensure(
        log || bytes.len() as u64 == metadata.len(),
        "evidence changed while reading",
    )?;
    Ok(Some((bytes, metadata.len())))
}

/// Copy only original operation/archive identity, never provider packets/prompts.
pub fn job_binding(state: &Value) -> Value {
    json!({"key":state["key"],"identity":state["identity"],
        "agent_id":state["agent_id"],"idempotency_key":state["idempotency_key"],
        "catalog_commit":state["catalog_commit"],"paper_commit":state["paper_commit"],
        "source_archive_sha256":state["source_archive_sha256"],
        "validated_handoff":state["validated_handoff"]})
}

pub fn capture(root: &Path, run: &Path, state: Option<&Value>, checked: bool) -> Result<Evidence> {
    ensure(
        fs::symlink_metadata(run)?.is_dir(),
        "material run must be a directory, not a symlink",
    )?;
    let mut reports = BTreeMap::new();
    let mut values = BTreeMap::new();
    let mut files = json!({});
    let mut complete = true;
    for name in REPORTS.into_iter().chain([
        "source-template-adaptation.json",
        "native-runtime.json",
        "native-runtime-check.json",
        "qa/visual-review.json",
        "operator-checks.log",
    ]) {
        let log = name == "operator-checks.log";
        match regular(run, name, if log { LOG_LIMIT } else { JSON_LIMIT }, log) {
            Ok(Some((bytes, original))) => {
                let parsed = if log {
                    Ok(Value::Null)
                } else {
                    serde_json::from_slice::<Value>(&bytes)
                };
                let valid = parsed.as_ref().is_ok_and(|v| log || v.is_object());
                let status = if !valid {
                    "invalid_json"
                } else if bytes.len() as u64 != original {
                    "truncated_log"
                } else {
                    "complete"
                };
                files[name] = json!({"status":status,"bytes":bytes.len(),"original_bytes":original,"sha256":sha(&bytes)});
                if REPORTS.contains(&name) && !valid {
                    complete = false;
                }
                if let Ok(value) = parsed {
                    values.insert(name.to_owned(), value);
                }
                reports.insert(name.to_owned(), bytes);
            }
            Ok(None) => {
                files[name] = json!({"status":"absent"});
                complete &= !REPORTS.contains(&name);
            }
            Err(e) => {
                // JSON is omitted whole on bounds/read/path errors, never tailed.
                files[name] = json!({"status":"unavailable","reason":e.to_string()});
                complete &= !REPORTS.contains(&name);
            }
        }
    }
    let get = |name: &str| values.get(name).cloned().unwrap_or(Value::Null);
    let checkpoint = get("checkpoint.json");
    let sources = get("source-sha256.json");
    let site = get("site-sha256.json");
    let browser = get("qa/browser.json");
    let mut products = json!({});
    let mut contacts = BTreeMap::new();
    let mut sheets = json!({});
    let mut issues = Vec::new();
    let mut contact_bytes = 0;
    for (name, schema) in [
        ("qa/pdfs.json", "mathesis.paper-pdf-check.v1"),
        ("qa/videos.json", "mathesis.paper-video-check.v1"),
    ] {
        let report = get(name);
        if report["schema"] != schema || report["status"] != "complete" {
            complete = false;
        }
        for product in arr(&report["artifacts"]) {
            let path = s(&product["path"]);
            // A report path is data: look up its digest in the saved manifest;
            // never open a path supplied by a product report.
            let relative = path.strip_prefix("_site/").unwrap_or("");
            let bound = safe_path(relative).is_ok()
                && matches(r"^[a-f0-9]{64}$", s(&product["sha256"]))
                && site[relative] == product["sha256"];
            if !bound || products.get(path).is_some() {
                complete = false;
                issues.push(format!(
                    "product is absent, duplicated or differs from site inventory: {path}"
                ));
            } else {
                products[path] = product["sha256"].clone();
            }
            let names: Vec<_> = if name == "qa/pdfs.json" {
                arr(&product["contacts"])
                    .iter()
                    .map(|c| s(&c["file"]).to_owned())
                    .collect()
            } else {
                vec![s(&product["contact"]).to_owned()]
            };
            if name == "qa/pdfs.json"
                && relative.split('/').any(|p| p == "slides")
                && !Path::new(relative)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .contains("notes")
                && names.is_empty()
            {
                complete = false;
                issues.push(format!("slide contact sheets absent: {path}"));
            }
            for name in names {
                // These are exactly the native products.rs contact-sheet names.
                // No other report-derived filename can grant filesystem access.
                if !matches(
                    r"^(pdf-[1-9][0-9]*-contact-[1-9][0-9]*|film-[1-9][0-9]*-contact)\.png$",
                    &name,
                ) {
                    complete = false;
                    issues.push("invalid native contact-sheet name".into());
                    continue;
                }
                let name = format!("qa/{name}");
                if sheets.get(&name).is_some() {
                    complete = false;
                    issues.push("duplicate contact-sheet reference".into());
                    continue;
                }
                let result = if contacts.len() >= 64 {
                    Err(Error::Invalid("contact-sheet count exceeds 64".into()))
                } else {
                    regular(run, &name, CONTACT_LIMIT, false)
                };
                match result {
                    Ok(Some((bytes, _))) if contact_bytes + bytes.len() <= CONTACT_TOTAL => {
                        let hash = sha(&bytes);
                        sheets[&name] = json!({"status":"complete","sha256":hash,"bytes":bytes.len(),"product":path,"export_path":format!("contacts/{hash}.png")});
                        contact_bytes += bytes.len();
                        contacts.insert(name, bytes);
                    }
                    other => {
                        complete = false;
                        let reason = match other {
                            Ok(None) => "contact sheet absent".into(),
                            Ok(Some(_)) => "contact sheets exceed 64 MiB".into(),
                            Err(e) => e.to_string(),
                        };
                        sheets[&name] =
                            json!({"status":"unavailable","reason":reason,"product":path});
                    }
                }
            }
        }
    }
    complete &= !arr(&get("qa/pdfs.json")["artifacts"]).is_empty()
        && browser["schema"] == "mathesis.paper-browser-check.v1";
    let env = regular(run, "envelope.json", JSON_LIMIT, false)
        .ok()
        .flatten()
        .and_then(|(b, _)| serde_json::from_slice::<Value>(&b).ok())
        .unwrap_or(Value::Null);
    let config = read(&root.join("production.json")).unwrap_or(Value::Null);
    let job = state
        .map(job_binding)
        .unwrap_or_else(|| env["hosted_job"].clone());
    let binding = json!({"run":run,"identity":env["identity"],"job":job,
        "catalog_commit":env!("MATHESIS_CATALOG_CONTROL_REVISION"),
        "toolchain_image":config["toolchain_image"],
        "source_inventory_sha256":if sources.is_object(){json!(digest(&sources))}else{Value::Null},
        "site_inventory_sha256":if site.is_object(){json!(digest(&site))}else{Value::Null},
        "product_sha256":products,"contact_sheets":sheets,
        "report_sha256":{"browser":files["qa/browser.json"]["sha256"],"pdfs":files["qa/pdfs.json"]["sha256"],"videos":files["qa/videos.json"]["sha256"]}});
    complete &= sources.is_object()
        && checkpoint["source_sha256"] == binding["source_inventory_sha256"]
        && env["identity"].is_object()
        && config["toolchain_image"].is_string();
    let binding_hash = digest(&binding);
    let review = get("qa/visual-review.json");
    let visual = if files["qa/visual-review.json"]["status"] == "absent" {
        json!({"status":"pending","reason":"actual human/model inspection required"})
    } else {
        match validate_review(&review, &binding_hash, &products, &sheets) {
            Ok(()) if complete && checked => review,
            Ok(()) => {
                json!({"status":"unverified","reason":"current checked_run and complete evidence required","submitted_review":review})
            }
            Err(e) => json!({"status":"unverified","reason":e.to_string()}),
        }
    };
    let receipt = json!({"schema":"mathesis.material-qa-receipt.v1",
        "evidence_status":if complete{"complete"}else{"partial"},
        "build_validation":if checked{"passed"}else{"not_revalidated"},
        "binding":binding,"binding_sha256":binding_hash,"files":files,"issues":issues,
        "visual_review":visual});
    reports.insert("receipt.json".into(), packed(&receipt));
    Ok(Evidence {
        receipt,
        reports,
        contacts,
    })
}

fn validate_review(review: &Value, binding: &str, products: &Value, sheets: &Value) -> Result<()> {
    ensure(
        review["schema"] == "mathesis.material-visual-review.v1"
            && review["binding_sha256"] == binding
            && matches!(s(&review["status"]), "accepted" | "changes_required")
            && !s(&review["reviewer"]).trim().is_empty()
            && chrono::DateTime::parse_from_rfc3339(s(&review["reviewed_at"])).is_ok()
            && !s(&review["notes"]).trim().is_empty(),
        "visual review is incomplete or bound to another source/run/product inventory",
    )?;
    let outcomes = object(&review["products"])?;
    ensure(
        outcomes.len() == object(products)?.len(),
        "visual review omits products",
    )?;
    for (path, hash) in object(products)? {
        let outcome = &review["products"][path];
        ensure(
            outcome["sha256"] == *hash
                && matches!(s(&outcome["status"]), "accepted" | "changes_required")
                && !s(&outcome["notes"]).trim().is_empty()
                && (review["status"] != "accepted" || outcome["status"] == "accepted"),
            "visual review omits or misbinds a product outcome",
        )?;
    }
    let expected: Value = object(sheets)?
        .iter()
        .map(|(n, v)| (n.clone(), v["sha256"].clone()))
        .collect();
    ensure(
        review["contact_sha256"] == expected,
        "visual review omits or misbinds contact sheets",
    )
}

/// Record the caller's inspection after runner teardown, using one immutable
/// receipt in the existing ledger. Report fields never grant filesystem access.
pub fn record_review(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    record: &str,
    review: &Value,
) -> Result<()> {
    ensure(
        matches(r"^[a-f0-9]{64}$", record),
        "invalid retained QA record",
    )?;
    let original = format!("checks/{}/{record}/", s(&state["key"]));
    let bytes = ledger
        .get_bytes(&format!("{original}receipt.json"))?
        .ok_or_else(|| Error::Invalid("retained QA receipt absent".into()))?;
    ensure(
        bytes.len() <= JSON_LIMIT,
        "retained QA receipt exceeds bound",
    )?;
    let mut receipt: Value = serde_json::from_slice(&bytes)?;
    ensure(
        receipt["schema"] == "mathesis.material-qa-receipt.v1"
            && receipt["binding"]["job"] == job_binding(state)
            && receipt["binding_sha256"] == state["latest_checks"]["receipt"]["binding_sha256"]
            && receipt["binding_sha256"] == digest(&receipt["binding"]),
        "retained QA receipt differs from the original job or current QA binding",
    )?;
    validate_review(
        review,
        s(&receipt["binding_sha256"]),
        &receipt["binding"]["product_sha256"],
        &receipt["binding"]["contact_sheets"],
    )?;
    ensure(
        review["status"] != "accepted"
            || (receipt["evidence_status"] == "complete"
                && receipt["build_validation"] == "passed"),
        "visual acceptance requires a complete receipt from the actual checked build",
    )?;
    let mut reports = BTreeMap::new();
    for name in REPORTS.into_iter().chain([
        "source-template-adaptation.json",
        "qa/visual-review.json",
        "operator-checks.log",
    ]) {
        let hash = s(&receipt["files"][name]["sha256"]);
        if hash.is_empty() {
            continue;
        }
        let bytes = ledger
            .get_bytes(&format!("{original}{name}"))?
            .ok_or_else(|| Error::Invalid("retained QA report absent".into()))?;
        let cap = if name == "operator-checks.log" {
            LOG_LIMIT
        } else {
            JSON_LIMIT
        };
        ensure(
            bytes.len() <= cap && sha(&bytes) == hash,
            "retained QA report differs from receipt",
        )?;
        reports.insert(name.to_owned(), bytes);
    }
    // Verify the immutable record selector, including its original receipt.
    reports.insert("receipt.json".into(), bytes);
    let inventory: Value = reports
        .iter()
        .map(|(n, b)| (n.clone(), json!(sha(b))))
        .collect();
    ensure(
        digest(&inventory) == record,
        "retained QA record inventory differs",
    )?;
    let review_bytes = packed(review);
    ensure(
        review_bytes.len() <= JSON_LIMIT,
        "visual review exceeds bound",
    )?;
    receipt["files"]["qa/visual-review.json"] = json!({"status":"complete","bytes":review_bytes.len(),"original_bytes":review_bytes.len(),"sha256":sha(&review_bytes)});
    receipt["visual_review"] = review.clone();
    receipt["reviewed_record"] = json!(original);
    reports.insert("qa/visual-review.json".into(), review_bytes);
    let receipt_bytes = packed(&receipt);
    ensure(
        receipt_bytes.len() <= JSON_LIMIT,
        "reviewed QA receipt exceeds bound",
    )?;
    reports.insert("receipt.json".into(), receipt_bytes);
    let inventory: Value = reports
        .iter()
        .map(|(n, b)| (n.clone(), json!(sha(b))))
        .collect();
    let prefix = format!("checks/{}/{}/", s(&state["key"]), digest(&inventory));
    state["latest_checks"] = json!({"prefix":prefix,"sha256":inventory,"receipt":receipt,
        "export":{"status":"use_retained_artifact","reviewed_record":original}});
    ledger.put(
        state,
        reports
            .into_iter()
            .map(|(n, b)| (format!("{prefix}{n}"), b))
            .collect(),
    )
}

impl Evidence {
    pub fn inventory(&self) -> Value {
        self.reports
            .iter()
            .map(|(n, d)| (n.clone(), json!(sha(d))))
            .collect()
    }

    /// Same JSON bytes as the ledger; only referenced contact sheets are added.
    pub fn export(&self, run: &Path) -> Result<()> {
        let run = run.canonicalize()?;
        let env = read(&confined(&run, "envelope.json")?)?;
        let paper = Path::new(s(&env["repository_path"])).canonicalize()?;
        ensure(
            !run.starts_with(paper),
            "material QA export must stay outside paper sources",
        )?;
        let dest = confined(&run, "qa-receipt")?;
        let record = digest(&self.inventory());
        for (name, bytes) in &self.reports {
            export_file(&dest, &format!("records/{record}/{name}"), bytes)?;
        }
        for bytes in self.contacts.values() {
            export_file(&dest, &format!("contacts/{}.png", sha(bytes)), bytes)?;
        }
        export_file(
            &dest,
            "latest.json",
            &packed(
                &json!({"record":format!("records/{record}/"),"sha256":self.inventory(),"receipt":self.receipt}),
            ),
        )
    }
}

fn export_file(root: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = confined(root, name)?;
    let tmp = format!("{name}.tmp");
    confined(root, &tmp)?;
    if let Ok(m) = fs::symlink_metadata(&path) {
        ensure(m.is_file(), "export destination is not a regular file")?;
    }
    atomic(&path, bytes)
}
