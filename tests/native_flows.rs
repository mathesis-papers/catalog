use mathesis_catalog_control::{
    collection,
    common::*,
    content, curation, doi,
    github::{Api, Ledger, State},
    hosted, material_evidence, pages,
    provider::{self, Provider},
    publisher,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

#[path = "support/loopback.rs"]
mod loopback;

#[path = "native_flows/doi_version_label.rs"]
mod doi_version_label;
#[path = "native_flows/owner_guidance.rs"]
mod owner_guidance;
#[path = "native_flows/provider_recovery.rs"]
mod provider_recovery;
#[path = "native_flows/publication_citation.rs"]
mod publication_citation;
#[path = "native_flows/repository_naming.rs"]
mod repository_naming;

#[derive(Default)]
struct Git {
    files: BTreeMap<String, Vec<u8>>,
    modes: BTreeMap<String, String>,
    heads: BTreeMap<String, String>,
    calls: Vec<(String, String, Option<Value>)>,
    counter: u64,
    pages: BTreeMap<String, Value>,
}
impl Git {
    fn head(&self, repo: &str) -> String {
        self.heads.get(repo).cloned().unwrap_or("a".repeat(40))
    }
}
impl Api for Git {
    fn call(&mut self, m: &str, p: &str, b: Option<&Value>, _: bool) -> Result<Option<Value>> {
        self.calls.push((m.into(), p.into(), b.cloned()));
        if m == "GET" && p.starts_with("/repos/the-omega-institute/trureturing-requests/") {
            return self.pages.get(p).cloned().map(Some).ok_or_else(|| {
                Error::Invalid(format!("uncaptured canonical registration page: {p}"))
            });
        }
        if m == "POST" && p.ends_with("/blobs") {
            let content = unb64(s(&b.unwrap()["content"]))?;
            return Ok(Some(json!({"sha":blob_sha(&content)})));
        }

        Ok(Some(json!({"sha":"b".repeat(40)})))
    }
    fn repo(&mut self, n: &str, _: bool) -> Result<Option<Value>> {
        // Api::repo returns GitHub's repository object, including its provider
        // identity. These synthetic IDs do not authorize a repository rename.
        let id = u64::from_str_radix(&blob_sha(n.as_bytes())[..12], 16).unwrap();
        Ok(Some(
            json!({"id":id,"full_name":format!("{}/{n}", mathesis_catalog_control::github::ORG),
            "private":n=="production-state","archived":false,"default_branch":"main"}),
        ))
    }
    fn state(&mut self, n: &str) -> Result<State> {
        Ok(State {
            branch: "main".into(),
            parent: self.head(n),
            tree: "c".repeat(40),
            entries: self
                .files
                .iter()
                .filter_map(|(path, data)| {
                    path.strip_prefix(&format!("{n}/")).map(|p| {
                        (
                            p.into(),
                            json!({"path":p,"sha":blob_sha(data),"mode":self.modes.get(path).map(String::as_str).unwrap_or("100644"),"type":"blob"}),
                        )
                    })
                })
                .collect(),
        })
    }
    fn blob(&mut self, n: &str, e: &Value) -> Result<Vec<u8>> {
        self.files
            .get(&format!("{n}/{}", s(&e["path"])))
            .cloned()
            .ok_or_else(|| Error::Retryable("fake blob temporarily unavailable".into()))
    }
    fn sync(
        &mut self,
        n: &str,
        f: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        _: &str,
        state: Option<State>,
        modes: &BTreeMap<String, String>,
    ) -> Result<Value> {
        let before = self.head(n);
        if let Some(s) = state {
            ensure(s.parent == before, "optimistic ref fence")?;
        }
        let remove: Vec<_> = self
            .files
            .keys()
            .filter_map(|p| {
                p.strip_prefix(&format!("{n}/"))
                    .filter(|p| managed(p) && !f.contains_key(*p))
                    .map(str::to_owned)
            })
            .collect();
        for p in remove {
            self.files.remove(&format!("{n}/{p}"));
        }
        for (p, d) in f {
            ensure(managed(p), "unmanaged fake destination")?;
            self.files.insert(format!("{n}/{p}"), d.clone());
            if let Some(mode) = modes.get(p) {
                self.modes.insert(format!("{n}/{p}"), mode.clone());
            }
        }
        self.counter += 1;
        let after = format!("{:040x}", self.counter);
        self.heads.insert(n.into(), after.clone());
        Ok(json!({"before":before,"after":after,"changed_paths":f.len()}))
    }
}
#[derive(Default)]
struct Cma {
    requests: Vec<(String, String, Vec<u8>, String)>,
    uncertain: bool,
    ready: bool,
    file_error: bool,
    files: BTreeMap<String, Vec<u8>>,
}
impl Provider for Cma {
    fn call(
        &mut self,
        origin: &str,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        key: Option<&str>,
        _: bool,
    ) -> Result<Option<Value>> {
        if method == "POST" && path == "/api/v1/agents" {
            self.requests.push((
                origin.into(),
                path.into(),
                body.unwrap().to_vec(),
                key.unwrap().into(),
            ));
            if self.uncertain {
                self.uncertain = false;
                return Err(Error::Uncertain("lost create response".into()));
            }
            return Ok(Some(json!({"id":"original-operation"})));
        }
        if path.starts_with("/api/v1/workspaces/") {
            return Ok(Some(
                json!({"sandbox_id":"original-sandbox","status":"ready"}),
            ));
        }
        if path.starts_with("/api/v1/sandboxes/") {
            return Ok(Some(json!({"status":"active"})));
        }
        if path.starts_with("/api/v1/agent-lifecycle/") {
            return Ok(Some(
                json!({"status":"succeeded","agent_id":"original-agent"}),
            ));
        }
        Ok(Some(
            json!({"sandbox":{"id":"original-sandbox"},"status":"running","worktree":{"path":"/home/original/worktree"},"first_message":{"state":if self.ready{"completed"}else{"running"}}}),
        ))
    }
    fn file(&mut self, _: &Value, path: &str) -> Result<Vec<u8>> {
        if self.file_error {
            return Err(Error::Retryable("transient source read".into()));
        }
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| Error::Retryable("file not yet visible".into()))
    }
}
fn legacy_state() -> Value {
    json!({"schema":"mathesis.cma-content.v1","key":"a".repeat(64),"phase":"intent","idempotency_key":"original-opaque-key","identity":{"paper":{"id":"original-work"}},"request":{"name":"original name","workspace_id":"original-workspace","initial_message":"original bootstrap Python remains opaque saved data"},"unknown_future_field":{"receipt":"retained"}})
}

// Synthetic inspector output only. These tests exercise retention/bindings;
// they do not stand in for a renderer run or actual visual acceptance.
fn material_qa_fixture(temp: &Path) -> (std::path::PathBuf, std::path::PathBuf, Value) {
    let root = temp.join("controls");
    let run = temp.join("run");
    let paper = temp.join("paper");
    std::fs::create_dir_all(&paper).unwrap();
    write(
        &root.join("production.json"),
        &json!({"toolchain_image":format!("example.invalid/renderer@sha256:{}", "e".repeat(64))}),
    )
    .unwrap();
    let state = json!({"key":"a".repeat(64),"phase":"sources_saved",
        "identity":{"paper":{"id":"fixture","version":2,"repository":"mathesis-papers/fixture"},"template_commit":"b".repeat(40)},
        "catalog_commit":"c".repeat(40),"paper_commit":"d".repeat(40),
        "source_archive_sha256":"e".repeat(64),"request":{"opaque":"original provider request"},
        "build_receipt":{"historical":true},"products":{"story":"published"},
        "published_commit":"f".repeat(40),"credit":{"original":"retained"},"unknown_future_field":{"keep":true}});
    write(&run.join("envelope.json"), &json!({"identity":state["identity"],"repository_path":paper,"run_path":run,"hosted_job":material_evidence::job_binding(&state)})).unwrap();
    let sources = json!({"story.md":{"sha256":sha(b"exact fixture source"),"mode":"100644"}});
    let pdf = sha(b"fixture slide bytes");
    let film = sha(b"fixture film bytes");
    write(&run.join("source-sha256.json"), &sources).unwrap();
    write(
        &run.join("site-sha256.json"),
        &json!({"slides/en.pdf":pdf,"films/main.mp4":film}),
    )
    .unwrap();
    write(&run.join("checkpoint.json"), &json!({"state":"local_checks_passed","source_sha256":digest(&sources),"completed_checks":[{"name":"Inspect PDFs, slides and video","finished_at":"fixture"}]})).unwrap();
    // Larger than the former two-MiB tail: the entire valid report must survive.
    write(&run.join("qa/browser.json"), &json!({"schema":"mathesis.paper-browser-check.v1","results":[{"fixture":true}],"padding":"x".repeat(2*1024*1024+20)})).unwrap();
    write(&run.join("qa/pdfs.json"), &json!({"schema":"mathesis.paper-pdf-check.v1","status":"complete","artifacts":[{"path":"_site/slides/en.pdf","sha256":pdf,"pages":1,"contacts":[{"file":"pdf-1-contact-1.png","pages":[1]}]}],"visual_review":"inspection still required"})).unwrap();
    write(&run.join("qa/videos.json"), &json!({"schema":"mathesis.paper-video-check.v1","status":"complete","artifacts":[{"path":"_site/films/main.mp4","sha256":film,"contact":"film-1-contact.png","shots":[{"file":"film-1-1.png"}]}],"visual_review":"inspection still required"})).unwrap();
    atomic(
        &run.join("qa/pdf-1-contact-1.png"),
        b"fixture slide contact sheet",
    )
    .unwrap();
    atomic(
        &run.join("qa/film-1-contact.png"),
        b"fixture film contact sheet",
    )
    .unwrap();
    atomic(
        &run.join("qa/film-1-1.png"),
        b"raw frame must not be exported",
    )
    .unwrap();
    atomic(
        &run.join("qa/reading-en-1280.png"),
        b"reading raster must not be exported",
    )
    .unwrap();
    atomic(
        &run.join("operator-checks.log"),
        b"original renderer output",
    )
    .unwrap();
    (root, run, state)
}

fn fixture_visual_review(receipt: &Value) -> Value {
    let products: Value = object(&receipt["binding"]["product_sha256"]).unwrap().iter()
        .map(|(path, hash)| (path.clone(), json!({"sha256":hash,"status":"accepted","notes":"Synthetic review fixture, not actual visual QA."}))).collect();
    let contacts: Value = object(&receipt["binding"]["contact_sheets"])
        .unwrap()
        .iter()
        .map(|(path, row)| (path.clone(), row["sha256"].clone()))
        .collect();
    json!({"schema":"mathesis.material-visual-review.v1","binding_sha256":receipt["binding_sha256"],
        "status":"accepted","reviewer":"synthetic test reviewer","reviewed_at":"2026-11-30T10:00:00Z",
        "notes":"Synthetic complete inspection fixture.","products":products,"contact_sha256":contacts})
}

#[test]
fn material_failure_retains_full_reports_and_only_referenced_contact_sheets() {
    let temp = tempfile::tempdir().unwrap();
    let (root, run, mut state) = material_qa_fixture(temp.path());
    let original = state.clone();
    let browser = std::fs::read(run.join("qa/browser.json")).unwrap();
    let mut git = Git::default();
    let legacy = format!(
        "production-state/checks/{}/operator-checks.log",
        s(&state["key"])
    );
    git.files
        .insert(legacy.clone(), b"historical failure".to_vec());
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    ledger.get(s(&state["key"])).unwrap();
    hosted::record_build_failure(&root, &mut ledger, &mut state, &run).unwrap();
    assert_eq!(
        state["latest_checks"]["receipt"]["evidence_status"],
        "complete"
    );
    assert_eq!(
        state["latest_checks"]["receipt"]["build_validation"],
        "not_revalidated"
    );
    assert_eq!(
        state["latest_checks"]["receipt"]["visual_review"]["status"],
        "pending"
    );
    let first = state["latest_checks"].clone();
    let first_path = format!("production-state/{}qa/browser.json", s(&first["prefix"]));
    assert_eq!(
        ledger
            .api
            .blob(
                "production-state",
                &json!({"path":first_path.strip_prefix("production-state/").unwrap()})
            )
            .unwrap(),
        browser
    );
    for name in [
        "identity",
        "request",
        "source_archive_sha256",
        "build_receipt",
        "products",
        "published_commit",
        "credit",
        "unknown_future_field",
    ] {
        assert_eq!(state[name], original[name], "historical field: {name}");
    }
    // Immutable prior captures survive retries, while latest_checks advances.
    atomic(&run.join("operator-checks.log"), b"second renderer attempt").unwrap();
    hosted::record_build_failure(&root, &mut ledger, &mut state, &run).unwrap();
    assert_ne!(state["latest_checks"]["prefix"], first["prefix"]);
    let second = state["latest_checks"].clone();
    hosted::record_build_failure(&root, &mut ledger, &mut state, &run).unwrap();
    assert_eq!(state["latest_checks"], second);
    drop(ledger);
    assert_eq!(git.files[&first_path], browser);
    assert_eq!(git.files[&legacy], b"historical failure");
    assert!(
        !git.files.keys().any(|p| p.ends_with(".png")),
        "pictures must not enter Git ledger"
    );
    let exported = read(&run.join("qa-receipt/latest.json")).unwrap();
    let record = s(&exported["record"]);
    assert_eq!(
        std::fs::read(run.join("qa-receipt").join(record).join("qa/browser.json")).unwrap(),
        browser
    );
    let contacts = object(&exported["receipt"]["binding"]["contact_sheets"]).unwrap();
    assert_eq!(contacts.len(), 2);
    for row in contacts.values() {
        let bytes = std::fs::read(run.join("qa-receipt").join(s(&row["export_path"]))).unwrap();
        assert_eq!(sha(&bytes), row["sha256"]);
    }
    assert_eq!(
        std::fs::read_dir(run.join("qa-receipt/contacts"))
            .unwrap()
            .count(),
        2
    );
}

#[test]
fn visual_acceptance_requires_exact_source_image_product_and_contact_bindings() {
    let temp = tempfile::tempdir().unwrap();
    let (root, run, state) = material_qa_fixture(temp.path());
    let pending = material_evidence::capture(&root, &run, Some(&state), true).unwrap();
    assert_eq!(pending.receipt["visual_review"]["status"], "pending");
    let review = fixture_visual_review(&pending.receipt);
    write(&run.join("qa/visual-review.json"), &review).unwrap();
    assert_eq!(
        material_evidence::capture(&root, &run, Some(&state), true)
            .unwrap()
            .receipt["visual_review"]["status"],
        "accepted"
    );
    assert_eq!(
        material_evidence::capture(&root, &run, Some(&state), false)
            .unwrap()
            .receipt["visual_review"]["status"],
        "unverified"
    );
    // Even a fresh binding cannot cover an omitted/wrong per-product outcome.
    let mut omitted = review.clone();
    omitted["products"]
        .as_object_mut()
        .unwrap()
        .remove("_site/slides/en.pdf");
    write(&run.join("qa/visual-review.json"), &omitted).unwrap();
    assert_eq!(
        material_evidence::capture(&root, &run, Some(&state), true)
            .unwrap()
            .receipt["visual_review"]["status"],
        "unverified"
    );
    write(&run.join("qa/visual-review.json"), &review).unwrap();
    atomic(
        &run.join("qa/film-1-contact.png"),
        b"different contact sheet",
    )
    .unwrap();
    let changed = material_evidence::capture(&root, &run, Some(&state), true).unwrap();
    assert_eq!(changed.receipt["visual_review"]["status"], "unverified");
    assert_ne!(
        pending.receipt["binding_sha256"],
        changed.receipt["binding_sha256"]
    );
    atomic(
        &run.join("qa/film-1-contact.png"),
        b"fixture film contact sheet",
    )
    .unwrap();
    let sources = json!({"story.md":{"sha256":sha(b"changed source"),"mode":"100644"}});
    write(&run.join("source-sha256.json"), &sources).unwrap();
    let mut checkpoint = read(&run.join("checkpoint.json")).unwrap();
    checkpoint["source_sha256"] = json!(digest(&sources));
    write(&run.join("checkpoint.json"), &checkpoint).unwrap();
    let changed = material_evidence::capture(&root, &run, Some(&state), true).unwrap();
    assert_eq!(changed.receipt["evidence_status"], "complete");
    assert_eq!(changed.receipt["visual_review"]["status"], "unverified");
    write(
        &run.join("qa/visual-review.json"),
        &fixture_visual_review(&changed.receipt),
    )
    .unwrap();
    write(
        &root.join("production.json"),
        &json!({"toolchain_image":"changed pinned image"}),
    )
    .unwrap();
    assert_eq!(
        material_evidence::capture(&root, &run, Some(&state), true)
            .unwrap()
            .receipt["visual_review"]["status"],
        "unverified"
    );
    let mut pdfs = read(&run.join("qa/pdfs.json")).unwrap();
    pdfs["artifacts"][0]["sha256"] = json!(sha(b"different PDF"));
    write(&run.join("qa/pdfs.json"), &pdfs).unwrap();
    assert_eq!(
        material_evidence::capture(&root, &run, Some(&state), true)
            .unwrap()
            .receipt["evidence_status"],
        "partial"
    );
}

#[test]
fn interrupted_material_inspection_keeps_partial_invalid_and_absent_evidence_explicit() {
    let temp = tempfile::tempdir().unwrap();
    let (root, run, mut state) = material_qa_fixture(temp.path());
    let failure =
        json!({"stage":"Inspect PDFs, slides and video","reason":"interrupted actual check"});
    write(&run.join("checkpoint.json"), &json!({"state":"needs_attention","active_check":{"name":"Inspect PDFs, slides and video"},"last_failure":failure})).unwrap();
    std::fs::remove_file(run.join("qa/videos.json")).unwrap();
    let mut pdfs = read(&run.join("qa/pdfs.json")).unwrap();
    pdfs["status"] = json!("partial");
    write(&run.join("qa/pdfs.json"), &pdfs).unwrap();
    let mut git = Git::default();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    ledger.get(s(&state["key"])).unwrap();
    hosted::record_build_failure(&root, &mut ledger, &mut state, &run).unwrap();
    assert_eq!(state["last_failure"], failure);
    assert_eq!(
        state["latest_checks"]["receipt"]["evidence_status"],
        "partial"
    );
    assert_eq!(
        state["latest_checks"]["receipt"]["files"]["qa/videos.json"]["status"],
        "absent"
    );
    assert_eq!(
        state["latest_checks"]["receipt"]["binding"]["contact_sheets"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
    let mut checkpoint = read(&run.join("checkpoint.json")).unwrap();
    checkpoint.as_object_mut().unwrap().remove("last_failure");
    write(&run.join("checkpoint.json"), &checkpoint).unwrap();
    hosted::record_build_failure(&root, &mut ledger, &mut state, &run).unwrap();
    assert_eq!(state["last_failure"]["type"], "InterruptedCheck");
    atomic(&run.join("checkpoint.json"), b"{unfinished JSON").unwrap();
    atomic(
        &run.join("site-sha256.json"),
        &vec![b' '; 8 * 1024 * 1024 + 1],
    )
    .unwrap();
    atomic(
        &run.join("operator-checks.log"),
        &vec![b'x'; 2 * 1024 * 1024 + 1],
    )
    .unwrap();
    let evidence = material_evidence::capture(&root, &run, Some(&state), false).unwrap();
    assert_eq!(evidence.reports["checkpoint.json"], b"{unfinished JSON");
    assert_eq!(
        evidence.receipt["files"]["checkpoint.json"]["status"],
        "invalid_json"
    );
    assert_eq!(
        evidence.receipt["files"]["site-sha256.json"]["status"],
        "unavailable"
    );
    assert!(!evidence.reports.contains_key("site-sha256.json"));
    assert_eq!(
        evidence.receipt["files"]["operator-checks.log"]["status"],
        "truncated_log"
    );
    // Malformed QA must not replace the saved failure with a JSON parse error.
    hosted::record_build_failure(&root, &mut ledger, &mut state, &run).unwrap();
    assert_eq!(state["last_failure"]["type"], "InterruptedCheck");
}

#[test]
fn material_report_paths_and_symlinks_never_become_export_authority() {
    let temp = tempfile::tempdir().unwrap();
    let (root, run, mut state) = material_qa_fixture(temp.path());
    let secret = temp.path().join("private-input");
    atomic(&secret, b"private prompt must never be retained").unwrap();
    std::fs::remove_file(run.join("qa/pdf-1-contact-1.png")).unwrap();
    std::os::unix::fs::symlink(&secret, run.join("qa/pdf-1-contact-1.png")).unwrap();
    std::fs::remove_file(run.join("qa/browser.json")).unwrap();
    std::os::unix::fs::symlink(&secret, run.join("qa/browser.json")).unwrap();
    let mut videos = read(&run.join("qa/videos.json")).unwrap();
    videos["artifacts"][0]["contact"] = json!("../../private-input");
    videos["artifacts"][0]["path"] = json!("../private-input");
    write(&run.join("qa/videos.json"), &videos).unwrap();
    let evidence = material_evidence::capture(&root, &run, Some(&state), false).unwrap();
    assert_eq!(evidence.receipt["evidence_status"], "partial");
    assert!(!evidence.reports.contains_key("qa/browser.json"));
    evidence.export(&run).unwrap();
    assert!(!run.join("qa-receipt/contacts").exists());
    std::fs::remove_dir_all(run.join("qa-receipt")).unwrap();
    std::os::unix::fs::symlink(temp.path().join("paper"), run.join("qa-receipt")).unwrap();
    assert!(evidence.export(&run).is_err());
    let failure = json!({"stage":"publication","reason":"original publication failure"});
    write(
        &run.join("checkpoint.json"),
        &json!({"state":"needs_attention","last_failure":failure}),
    )
    .unwrap();
    let mut git = Git::default();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    ledger.get(s(&state["key"])).unwrap();
    hosted::record_build_failure(&root, &mut ledger, &mut state, &run).unwrap();
    assert_eq!(state["last_failure"], failure);
    assert_eq!(state["latest_checks"]["export"]["status"], "failed");
    assert_eq!(
        std::fs::read(&secret).unwrap(),
        b"private prompt must never be retained"
    );
    assert!(!temp.path().join("paper/latest.json").exists());
}

#[test]
fn early_product_inspection_failure_replaces_stale_reports_with_partial_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let (root, run, state) = material_qa_fixture(temp.path());
    // The missing site manifest fails before invoking any external PDF/media tool.
    // Previously the old complete reports remained in place on this path.
    assert!(mathesis_catalog_control::products::inspect(
        &temp.path().join("paper"),
        &run.join("qa")
    )
    .is_err());
    let evidence = material_evidence::capture(&root, &run, Some(&state), false).unwrap();
    assert_eq!(evidence.receipt["evidence_status"], "partial");
    assert!(object(&evidence.receipt["binding"]["contact_sheets"])
        .unwrap()
        .is_empty());
    assert_eq!(
        read(&run.join("qa/pdfs.json")).unwrap()["status"],
        "partial"
    );
    assert!(arr(&read(&run.join("qa/videos.json")).unwrap()["artifacts"]).is_empty());
    assert!(!temp.path().join("paper/qa").exists());
}

#[test]
fn pre_qa_failure_without_material_reports_still_keeps_the_interrupted_check() {
    let temp = tempfile::tempdir().unwrap();
    let run = temp.path().join("run");
    write(&run.join("checkpoint.json"), &json!({"state":"rebuilding_products","active_check":{"name":"paper check","started_at":"fixture"}})).unwrap();
    let mut state = legacy_state();
    let mut git = Git::default();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    ledger.get(s(&state["key"])).unwrap();
    hosted::record_build_failure(temp.path(), &mut ledger, &mut state, &run).unwrap();
    assert_eq!(state["last_failure"]["type"], "InterruptedCheck");
    assert_eq!(state["last_failure"]["stage"], "paper check");
    assert_eq!(
        state["latest_checks"]["receipt"]["files"]["qa/browser.json"]["status"],
        "absent"
    );
    assert_eq!(state["request"], legacy_state()["request"]);
}

#[test]
fn caller_records_visual_review_from_immutable_ledger_after_runner_teardown() {
    let temp = tempfile::tempdir().unwrap();
    let (root, run, mut state) = material_qa_fixture(temp.path());
    let original_state = state.clone();
    let checked = material_evidence::capture(&root, &run, Some(&state), true).unwrap();
    let unchecked = material_evidence::capture(&root, &run, Some(&state), false).unwrap();
    let record = digest(&checked.inventory());
    let unchecked_record = digest(&unchecked.inventory());
    let prefix = format!("checks/{}/{record}/", s(&state["key"]));
    let unchecked_prefix = format!("checks/{}/{unchecked_record}/", s(&state["key"]));
    let review = fixture_visual_review(&checked.receipt);
    let original_receipt = checked.reports["receipt.json"].clone();
    let mut git = Git::default();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    ledger.get(s(&state["key"])).unwrap();
    state["latest_checks"] = json!({"receipt":unchecked.receipt,"prefix":unchecked_prefix,"sha256":unchecked.inventory()});
    ledger
        .put(
            &state,
            checked
                .reports
                .into_iter()
                .map(|(n, b)| (format!("{prefix}{n}"), b))
                .collect(),
        )
        .unwrap();
    ledger
        .put(
            &state,
            unchecked
                .reports
                .into_iter()
                .map(|(n, b)| (format!("{unchecked_prefix}{n}"), b))
                .collect(),
        )
        .unwrap();
    std::fs::remove_dir_all(&run).unwrap();
    std::fs::remove_dir_all(temp.path().join("paper")).unwrap();
    let mut stale = review.clone();
    stale["binding_sha256"] = json!("0".repeat(64));
    assert!(material_evidence::record_review(&mut ledger, &mut state, &record, &stale).is_err());
    let current = state["latest_checks"].clone();
    state["latest_checks"]["receipt"]["binding_sha256"] = json!("0".repeat(64));
    assert!(material_evidence::record_review(&mut ledger, &mut state, &record, &review).is_err());
    state["latest_checks"] = current;
    assert!(
        material_evidence::record_review(&mut ledger, &mut state, "../another-job", &review)
            .is_err()
    );
    assert!(
        material_evidence::record_review(&mut ledger, &mut state, &unchecked_record, &review)
            .is_err()
    );
    material_evidence::record_review(&mut ledger, &mut state, &record, &review).unwrap();
    assert_eq!(
        state["latest_checks"]["receipt"]["visual_review"]["status"],
        "accepted"
    );
    assert_eq!(state["latest_checks"]["receipt"]["reviewed_record"], prefix);
    for (name, value) in object(&original_state).unwrap() {
        assert_eq!(
            &state[name], value,
            "review changed unrelated job field: {name}"
        );
    }
    assert_eq!(
        ledger
            .get_bytes(&format!("{prefix}receipt.json"))
            .unwrap()
            .unwrap(),
        original_receipt
    );
    let saved_review_path = format!(
        "{}qa/visual-review.json",
        s(&state["latest_checks"]["prefix"])
    );
    assert_eq!(
        ledger.get_bytes(&saved_review_path).unwrap().unwrap(),
        packed(&review)
    );
    drop(ledger);
    assert!(!git.files.keys().any(|p| p.ends_with(".png")));
    // A ledger copy with altered report bytes cannot certify the old selector.
    git.files.insert(
        format!("production-state/{prefix}site-sha256.json"),
        b"{}".to_vec(),
    );
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    ledger.get(s(&state["key"])).unwrap();
    assert!(material_evidence::record_review(&mut ledger, &mut state, &record, &review).is_err());
}

// This is an opt-in replay of private, immutable production-state artifacts,
// not a fabricated renderer/publication acceptance test. See RUST_CONTROLS.md.
#[test]
#[ignore = "requires the actual saved Morken ledger/source artifacts and admitted native template"]
fn actual_saved_legacy_handoff_reaches_native_reconcile_without_authoring() {
    actual_saved_replay(
        "morken-failed-job.json",
        "d1c947fd0799424cdda6c2a5eb55f1cb5cd10db2",
        "e92fff68a59ba15ec1f8b994a4739084f39205de2df717a809e76d31895d0ee4",
        "129947afa12f5b3e0d2243c09f90a92f673bc58ff236472015a0f0bcca1ae47c",
    );
}
#[test]
#[ignore = "requires the actual operator-validated Delgado production artifacts and admitted native template"]
fn actual_validated_legacy_handoff_keeps_native_controls_and_original_pin_receipt() {
    actual_saved_replay(
        "delgado-failed-job.json",
        "0473bd91a3b9f22067ce351422a9d63198b63709",
        "096f242a0f3b1985efa83b5adebb9622ab0a9380dd5f7f42bb28290a0d80afd4",
        "a1c14f212cb80e41f6f9a68b5f047252a087aa462d01d9231ad0f5ed46868763",
    );
}
#[test]
#[ignore = "reads the real previously published Morken products and GitHub Pages receipt anonymously"]
fn actual_existing_issue60_publication_passes_native_anonymous_readback() {
    let artifacts = std::path::PathBuf::from(
        std::env::var("MATHESIS_SAVED_RECOVERY_DIR").expect("saved production artifacts"),
    );
    let key = "e92fff68a59ba15ec1f8b994a4739084f39205de2df717a809e76d31895d0ee4";
    let bytes = std::fs::read(artifacts.join(format!("jobs/{key}.json"))).unwrap();
    assert_eq!(blob_sha(&bytes), "20ee6a12d33a2921bc295c32706e89a9c630e29e");
    let original: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        original["published_commit"],
        "e7fdf0bd02e7b124a738fbe9b4d925804b81b308"
    );
    let mut git = Git::default();
    git.files
        .insert(format!("production-state/jobs/{key}.json"), bytes);
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    let mut state = ledger.get(key).unwrap().unwrap();
    // The production HTTP client reads the actual Pages run, complete manifest,
    // bilingual HTML, audience/notes PDFs and MP4. Only the ledger is local.
    assert!(hosted::readback(
        &mut ledger,
        &mut state,
        &mathesis_catalog_control::github::Http::new().unwrap()
    )
    .unwrap());
    assert_eq!(state["pages_receipt"]["run_id"], 45957916647u64);
    for name in [
        "identity",
        "request",
        "idempotency_key",
        "lifecycle_id",
        "agent_id",
        "source_archive_sha256",
        "expected_manifest",
        "publication_intent",
        "build_receipt",
    ] {
        assert_eq!(
            state[name], original[name],
            "readback changed original {name}"
        );
    }
    println!("actual historical issue60 readback: published_commit={}; Pages run={}; real bilingual HTML, two PDFs and MP4 passed; no external state written", s(&state["published_commit"]), state["pages_receipt"]["run_id"]);
}
fn actual_saved_replay(job_file: &str, job_blob: &str, expected_key: &str, archive_sha: &str) {
    let artifacts = std::path::PathBuf::from(
        std::env::var("MATHESIS_SAVED_RECOVERY_DIR").expect("saved production artifacts"),
    );
    let template = std::path::PathBuf::from(
        std::env::var("MATHESIS_RECOVERY_TEMPLATE").expect("exact native template checkout"),
    );
    let pin = cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap();
    let original = read(&artifacts.join(job_file)).unwrap();
    let key = s(&original["key"]);
    assert_eq!(key, expected_key);
    assert_eq!(
        blob_sha(&std::fs::read(artifacts.join(job_file)).unwrap()),
        job_blob
    );
    let handoff_path = format!("sources/{key}/handoff.json");
    let pack_path = format!("sources/{key}/sources.tar.gz");
    let pack = std::fs::read(artifacts.join(&pack_path)).unwrap();
    assert_eq!(sha(&pack), archive_sha);
    let saved = provider::unpack(&pack).unwrap();
    assert!(String::from_utf8_lossy(&saved["site.toml"].0).contains("scripts/site.py"));
    let body = provider::request_bytes(&original).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("controls");
    let workspace = temp.path().join("workspace");
    let catalog = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut config = read(&catalog.join("production.json")).unwrap();
    config["template_commit"] = json!(pin);
    // Replay the inventory version actually admitted with this saved job.
    // In particular, Delgado v2 must not become today's different v5 paper.
    let frozen_projection = temp.path().join("original-projection");
    provider::restore_projection(&original["input_packet"], &frozen_projection).unwrap();
    let work = read(&frozen_projection.join("paper.json")).unwrap()["work"].clone();
    let work_id = s(&work["work"]);
    write(&root.join("works.json"), &json!({"works":[work]})).unwrap();
    write(
        &root.join("repositories.json"),
        &json!({work_id:work["repository_name"]}),
    )
    .unwrap();
    write(&root.join("production.json"), &config).unwrap();
    atomic(
        &root.join("skills/mathesis-paper-production/SKILL.md"),
        &std::fs::read(catalog.join("skills/mathesis-paper-production/SKILL.md")).unwrap(),
    )
    .unwrap();
    let mut git = Git::default();
    git.files.insert(
        format!("production-state/jobs/{key}.json"),
        std::fs::read(artifacts.join(job_file)).unwrap(),
    );
    git.files.insert(
        format!("production-state/{handoff_path}"),
        std::fs::read(artifacts.join(&handoff_path)).unwrap(),
    );
    git.files
        .insert(format!("production-state/{pack_path}"), pack.clone());
    if let Some(prefix) = original["validated_handoff"]["prefix"].as_str() {
        for name in ["archive-manifest.json", "handoff.json", "sources.tar.gz"] {
            git.files.insert(
                format!("production-state/{prefix}{name}"),
                std::fs::read(artifacts.join(format!("{prefix}{name}"))).unwrap(),
            );
        }
    }
    // Reuse the exact source snapshot; cloning only the template's local object
    // store avoids another remote template checkout/cache during the rehearsal.
    let template_dest = workspace.join("templates").join(&pin);
    std::fs::create_dir_all(template_dest.parent().unwrap()).unwrap();
    run(
        &[
            "git".into(),
            "clone".into(),
            "--shared".into(),
            template.to_string_lossy().into_owned(),
            template_dest.to_string_lossy().into_owned(),
        ],
        None,
    )
    .unwrap();
    run(
        &[
            "git".into(),
            "remote".into(),
            "set-url".into(),
            "origin".into(),
            "https://github.com/mathesis-papers/paper-template.git".into(),
        ],
        Some(&template_dest),
    )
    .unwrap();
    let mut cma = Cma::default();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    let result = hosted::reconcile(
        &root,
        &workspace,
        &config,
        &mut ledger,
        &mut cma,
        &BTreeMap::new(),
        None,
    )
    .unwrap();
    assert_eq!(result["state"], "ready_for_host_qa", "{result}");
    let state = ledger.get(key).unwrap().unwrap();
    assert_eq!(state["phase"], "sources_saved");
    for (name, value) in original.as_object().unwrap() {
        if !["phase", "blocked_stage", "build_recovery_history"].contains(&name.as_str()) {
            assert_eq!(&state[name], value, "original field changed: {name}");
        }
    }
    assert!(
        arr(&state["build_recovery_history"]).starts_with(arr(&original["build_recovery_history"]))
    );
    assert_eq!(provider::request_bytes(&state).unwrap(), body);
    assert!(cma.requests.is_empty());
    assert_eq!(ledger.get_bytes(&pack_path).unwrap().unwrap(), pack);
    let repo = Path::new(s(&result["repository"]));
    let run_dir = Path::new(s(&result["run"]));
    let env = read(&run_dir.join("envelope.json")).unwrap();
    assert_eq!(env["identity"]["template_commit"], pin);
    assert_eq!(state["identity"], original["identity"]);
    assert_eq!(state["source_template_adaptation"]["template_commit"], pin);
    assert_eq!(
        state["source_template_adaptation"]["consumed_source_archive_sha256"],
        sha(&pack)
    );
    for (name, (bytes, _)) in &saved {
        if name.starts_with("books/")
            || name.starts_with("manuscript/")
            || [
                "paper.pdf",
                "paper.json",
                "formalization/nodes.json",
                ".mathesis/generated.json",
            ]
            .contains(&name.as_str())
        {
            assert_eq!(
                &std::fs::read(repo.join(name)).unwrap(),
                bytes,
                "saved bytes changed: {name}"
            );
        }
    }
    let source = Path::new(s(&env["source_repository_path"]));
    let history = content::tracked_tree(source).unwrap();
    let mut history_count = 0;
    for (name, (bytes, mode)) in history {
        if name.starts_with("versions/") {
            history_count += 1;
            assert_eq!(
                std::fs::read(repo.join(&name)).unwrap(),
                bytes,
                "history changed: {name}"
            );
            assert_eq!(
                mathesis_catalog_control::common::mode(&repo.join(&name)).unwrap(),
                mode
            );
        }
    }
    assert!(history_count > 0);
    let site: toml::Value =
        toml::from_str(&std::fs::read_to_string(repo.join("site.toml")).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(&site["site"]["post_build"]).unwrap(),
        read(&template.join("docs/layer-mathesis/site-hook.json")).unwrap()
    );
    assert!(repo.join("docs/layer-mathesis/mathesis").is_file());
    assert!(!repo.join("docs/layer-mathesis/scripts/paper.py").exists());
    let managed = read(&template.join("template.d/mathesis.manifest.json")).unwrap();
    for (name, row) in object(&managed["files"]).unwrap() {
        assert_eq!(
            sha(&std::fs::read(repo.join(name)).unwrap()),
            row["sha256"],
            "native control changed: {name}"
        );
        assert_eq!(
            mode(&repo.join(name)).unwrap(),
            row["mode"],
            "native mode changed: {name}"
        );
    }
    content::paper(repo, &["check", "--layout-only"]).unwrap();
    // A fully rehashed alteration must still fail against the original frozen
    // paper, including when the real operator-approved import path is used.
    let before_negative = content::source_inventory(repo).unwrap();
    let mut altered = saved.clone();
    altered.get_mut("paper.pdf").unwrap().0.push(0);
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    for (name, (bytes, mode)) in &altered {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(if mode == "100755" { 0o755 } else { 0o644 });
        if mode == "120000" {
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header
                .set_link_name(std::str::from_utf8(bytes).unwrap())
                .unwrap();
        }
        header.set_cksum();
        tar.append_data(
            &mut header,
            name,
            if mode == "120000" {
                &[][..]
            } else {
                bytes.as_slice()
            },
        )
        .unwrap();
    }
    let bad_pack = tar.into_inner().unwrap().finish().unwrap();
    let mut bad_handoff = read(&artifacts.join(&handoff_path)).unwrap();
    bad_handoff["archive_sha256"] = json!(sha(&bad_pack));
    bad_handoff["inventory"]["paper.pdf"]["sha256"] = json!(sha(&altered["paper.pdf"].0));
    let error = provider::import_sources(
        &bad_handoff,
        &bad_pack,
        &state,
        repo,
        run_dir,
        true,
        original["validated_handoff"].is_object(),
        None,
        None,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("frozen source or managed template changed: paper.pdf"),
        "{error}"
    );
    assert_eq!(content::source_inventory(repo).unwrap(), before_negative);
    println!("actual saved recovery: key={key}; native_template={pin}; frozen/book bytes and {history_count} history files preserved; provider creates=0; rendering/publication not attempted");
}
#[test]
fn historical_serial_compact_pretty_and_request_wire_remain_distinct() {
    let f: Value = serde_json::from_str(include_str!("fixtures/legacy-wire.json")).unwrap();
    assert_eq!(
        legacy_json(&f["source_identity"], true, false),
        s(&f["serial_json"])
    );
    assert_eq!(digest(&f["source_identity"]), s(&f["serial_digest"]));
    assert_eq!(
        compact_digest(&f["source_identity"]),
        s(&f["compact_digest"])
    );
    let state = json!({"request":f["request"],"request_serialized":f["request_serialized"]});
    assert_eq!(
        provider::request_bytes(&state).unwrap(),
        s(&f["request_serialized"]).as_bytes()
    );
    assert_ne!(
        digest(&f["source_identity"]),
        compact_digest(&f["source_identity"])
    );
}
#[test]
fn uncertain_legacy_create_preserves_body_key_origin_unknown_fields_and_receipt() {
    let mut state = legacy_state();
    let original = provider::request_bytes(&state).unwrap();
    let mut cma = Cma {
        uncertain: true,
        ready: true,
        ..Default::default()
    };
    let mut saved = Vec::new();
    assert!(provider::reconcile(
        &mut cma,
        &mut state,
        &mut |s| {
            saved.push(s.clone());
            Ok(())
        },
        None
    )
    .is_err());
    assert_eq!(state["phase"], "intent");
    assert_eq!(saved[0]["phase"], "intent");
    provider::reconcile(
        &mut cma,
        &mut state,
        &mut |s| {
            saved.push(s.clone());
            Ok(())
        },
        None,
    )
    .unwrap();
    assert_eq!(cma.requests.len(), 2);
    assert!(cma
        .requests
        .iter()
        .all(|(origin, _, body, key)| origin == provider::LEGACY
            && body == &original
            && key == "original-opaque-key"));
    assert_eq!(state["lifecycle_id"], "original-operation");
    assert_eq!(state["agent_id"], "original-agent");
    assert_eq!(state["phase"], "sources_ready");
    assert_eq!(state["unknown_future_field"]["receipt"], "retained");
}
#[test]
fn five_unknown_legacy_intents_never_infer_nonadmission_or_allocate_new_identity() {
    for n in 0..5 {
        let mut state = legacy_state();
        state["idempotency_key"] = json!(format!("legacy-{n}"));
        struct Missing;
        impl Provider for Missing {
            fn call(
                &mut self,
                _: &str,
                method: &str,
                path: &str,
                _: Option<&[u8]>,
                _: Option<&str>,
                _: bool,
            ) -> Result<Option<Value>> {
                if path.contains("workspaces") {
                    Ok(Some(json!({"sandbox_id":"sandbox","status":"ready"})))
                } else if path.contains("sandboxes") {
                    Ok(Some(json!({"status":"active"})))
                } else {
                    Err(Error::Http {
                        service: "CMA".into(),
                        method: method.into(),
                        path: path.into(),
                        status: 404,
                        code: None,
                        field: None,
                        diagnostic: String::new(),
                    })
                }
            }
        }
        let original = state.clone();
        assert!(provider::reconcile(&mut Missing, &mut state, &mut |_| Ok(()), None).is_err());
        assert_eq!(state["request"], original["request"]);
        assert_eq!(state["idempotency_key"], original["idempotency_key"]);
        assert_eq!(state["phase"], "intent");
        assert_eq!(provider::origin(&state), provider::LEGACY);
    }
}
#[test]
fn private_ledger_preserves_unknowns_and_refuses_concurrent_checkpoint_and_source_rewrite() {
    let mut git = Git::default();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    let mut state = legacy_state();
    assert!(ledger.get(s(&state["key"])).unwrap().is_none());
    let source = BTreeMap::from([(
        "sources/exact/handoff.json".into(),
        b"original opaque bytes".to_vec(),
    )]);
    ledger.put(&state, source.clone()).unwrap();
    state["phase"] = json!("provisioning");
    ledger.save(&state).unwrap();
    let got = ledger.get(s(&state["key"])).unwrap().unwrap();
    assert_eq!(got, state);
    assert!(ledger
        .put(
            &state,
            BTreeMap::from([("sources/exact/handoff.json".into(), b"rewritten".to_vec())])
        )
        .is_err());
    let key = s(&state["key"]);
    let mut newer = state.clone();
    newer["other_operator"] = json!(true);
    let f = BTreeMap::from([(format!("jobs/{key}.json"), packed(&newer))]);
    ledger
        .api
        .sync(
            "production-state",
            &f,
            &|p| f.contains_key(p),
            "other operator",
            None,
            &BTreeMap::new(),
        )
        .unwrap();
    assert!(ledger.save(&state).is_err());
}
#[test]
fn bounded_queue_cutoff_accounts_for_open_closed_and_skips_new_arrivals_without_false_snapshot() {
    let issues=(1..=203).map(|n|json!({"number":n,"state":if n%2==0{"closed"}else{"open"},"title":format!("Request {n}"),"body":"Source exact text"})).collect::<Vec<_>>();
    let mut calls = 0;
    let (got, observation) = curation::fetch_with(&mut |path| {
        calls += 1;
        if path.contains("direction=desc") {
            return Ok(json!([issues[199]]));
        }
        let page = path
            .rsplit("page=")
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        Ok(json!(issues
            [(page - 1) * 100..issues.len().min(page * 100)]
            .to_vec()))
    })
    .unwrap();
    assert_eq!(got.len(), 200);
    assert_eq!(observation["created_id_cutoff"], 200);
    assert!(s(&observation["consistency"]).contains("edits may occur"));
    assert!(calls <= 4);
    let inventory =
        curation::inventory(&got, &json!({"targets":{}}), &Default::default(), None).unwrap();
    assert_eq!(inventory.len(), 200);
    assert_eq!(
        inventory
            .iter()
            .filter(|r| r["state"] == "historical")
            .count(),
        100
    );
    assert!(inventory
        .iter()
        .filter(|r| r["state"] == "preparing")
        .all(|r| arr(&r["gaps"]).iter().any(|g| g["code"] == "source_audit")));
}
#[test]
fn duplicate_queue_page_refuses_partial_inventory() {
    let first = (1..=100).map(|n| json!({"number":n})).collect::<Vec<_>>();
    assert!(
        curation::fetch_with(&mut |p| Ok(if p.contains("direction=desc") {
            json!([{"number":200}])
        } else {
            json!(first)
        }))
        .is_err()
    );
}
#[test]
fn saved_proposal_readback_retries_without_provider_authoring_or_losing_bytes() {
    let http = struct_fetch::Fail;
    let record = json!({"request":1,"source_digest":"b".repeat(64),"state":"preparing","request_kind":"formalization","title":"Exact candidate"});
    let mut state = legacy_state();
    state["kind"] = json!(curation::KIND);
    state["phase"] = json!("sources_ready");
    state["agent_id"] = json!("original-agent");
    state["worktree_path"] = json!("/home/original/worktree");
    state["identity"] = json!({"stage":"audit","input":record});
    state["proposal"] = json!({"sources":{"source.txt":{"url":format!("https://raw.githubusercontent.com/org/repo/{}/source.txt","a".repeat(40)),"sha256":"d".repeat(64)}}});
    let audit = json!({"request":1,"source_digest":"b".repeat(64),"reviewer_operation":"a".repeat(64),"disposition":"supported"});
    let bytes = packed(&audit);
    let path = format!("target-sources/{}/audit.json", "a".repeat(64));
    state["output_saved"] = json!(true);
    state["output_digest"] = json!(sha(&bytes));
    let mut git = Git::default();
    git.files.insert(
        format!("production-state/jobs/{}.json", "a".repeat(64)),
        packed(&state),
    );
    git.files
        .insert(format!("production-state/{path}"), bytes.clone());
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    let mut cma = Cma::default();
    curation::reconcile(
        &[record],
        &mut ledger,
        &mut cma,
        "original-workspace",
        6,
        &"a".repeat(40),
        None,
        &http,
        None,
    )
    .unwrap();
    let actual = ledger.get(&"a".repeat(64)).unwrap().unwrap();
    assert_eq!(actual["phase"], "sources_ready");
    assert_eq!(actual["output_digest"], sha(&bytes));
    assert_eq!(actual["waiting_stage"], "saved_source_readback");
    assert!(cma.requests.is_empty());
    assert_eq!(ledger.get_bytes(&path).unwrap().unwrap(), bytes);
}
#[test]
fn curation_fills_free_shared_capacity_in_one_run() {
    let http = struct_fetch::Fail;
    let records = (1..=4)
        .map(|n| json!({"request":n,"source_digest":format!("{n:x}").repeat(64).chars().take(64).collect::<String>(),"state":"preparing","request_kind":"formalization","title":format!("Candidate {n}")}))
        .collect::<Vec<_>>();
    let mut git = Git::default();
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    let mut cma = Cma::default();
    let result = curation::reconcile(
        &records,
        &mut ledger,
        &mut cma,
        "original-workspace",
        2,
        &"a".repeat(40),
        None,
        &http,
        None,
    )
    .unwrap();
    // Two free slots admit two proposal operations, never more.
    assert_eq!(result["admitted"], 2);
    assert_eq!(cma.requests.len(), 2);
    let jobs = ledger.jobs().unwrap();
    assert_eq!(
        jobs.iter().filter(|j| j["kind"] == curation::KIND).count(),
        2
    );
    // A second run with every slot occupied admits nothing new.
    let again = curation::reconcile(
        &records,
        &mut ledger,
        &mut cma,
        "original-workspace",
        2,
        &"a".repeat(40),
        None,
        &http,
        None,
    )
    .unwrap();
    assert_eq!(again["admitted"], 0);
    assert_eq!(cma.requests.len(), 2);
}
mod struct_fetch {
    use super::*;
    pub struct Fail;
    impl doi::Fetch for Fail {
        fn fetch(&self, _: &str, _: usize) -> Result<Vec<u8>> {
            Err(Error::Retryable("source server unavailable".into()))
        }
    }
}
#[test]
fn maintenance_open_closed_unmerged_and_merged_have_distinct_actions() {
    let base = json!({"html_url":"https://github.com/mathesis-papers/contribute/pull/1","number":1,"state":"open","merged_at":null});
    assert_eq!(curation::maintenance_outcome(&base)["state"], "open");
    let mut closed = base.clone();
    closed["state"] = json!("closed");
    assert_eq!(
        curation::maintenance_outcome(&closed)["state"],
        "closed_unmerged"
    );
    closed["merged_at"] = json!("2026-11-30T00:00:00Z");
    assert_eq!(curation::maintenance_outcome(&closed)["state"], "merged");
}
#[test]
fn generated_controls_and_new_bootstrap_have_no_python_runtime() {
    let generated = collection::deployment_files();
    assert!(generated.keys().all(|n| !n.ends_with(".py")));
    let workflow = String::from_utf8(generated[".github/workflows/pages.yml"].clone()).unwrap();
    assert!(workflow.contains("deploy-pages"));
    assert!(!workflow.contains("python"));
    let lock: Value =
        serde_json::from_slice(&generated[".mathesis/catalog-control.lock.json"]).unwrap();
    full_sha(s(&lock["revision"])).unwrap();
    let identity = json!({"paper":{"id":"example","version":1,"title":"Example","repository":"mathesis-papers/example"},"template_commit":"a".repeat(40),"allow_request_registration":false});
    let bootstrap = provider::bootstrap(
        &identity,
        &"b".repeat(40),
        &"c".repeat(40),
        &"d".repeat(64),
        None,
    )
    .unwrap();
    assert!(bootstrap.contains("cargo run --locked"));
    assert!(bootstrap.contains("export MATHESIS_LAYER_CONTROL=\"$PWD/mathesis-content/"));
    assert!(!bootstrap.contains("bootstrap Python"));
    assert!(!bootstrap.contains("import serial_content"));
}

#[test]
fn prepared_legacy_book_uses_pinned_native_control_without_rewriting_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("saved legacy paper");
    let template = tmp.path().join("admitted template");
    let legacy = repo.join("docs/layer-mathesis");
    atomic(&legacy.join("paper.py"), b"legacy bytes, never executed").unwrap();
    atomic(
        &repo.join(".mathesis/book.json"),
        b"{\"book\":\"original\"}",
    )
    .unwrap();
    let control = template.join("docs/layer-mathesis/mathesis");
    atomic(&control, b"native control supplied by pinned template").unwrap();
    let before = files(&repo, &[]).unwrap();
    let selected = content::authored_workspace(
        tmp.path(),
        &json!({"id":"original"}),
        &template,
        &repo,
        &tmp.path().join("run"),
        None,
    )
    .unwrap();
    assert_eq!(selected, repo);
    let args = content::paper_args_at(&selected, &["check"], Some(&template)).unwrap();
    assert_eq!(
        args,
        vec![
            control.to_string_lossy(),
            "--root".into(),
            repo.to_string_lossy(),
            "--layer-assets".into(),
            legacy.to_string_lossy(),
            "check".into()
        ]
    );
    assert_eq!(files(&repo, &[]).unwrap(), before);
    // A native paper keeps its own reviewed controls; the adapter is for legacy assets.
    atomic(&legacy.join("mathesis"), b"installed native control").unwrap();
    let args = content::paper_args_at(&repo, &["help"], Some(&template)).unwrap();
    assert_eq!(args.len(), 4);
    assert_eq!(Path::new(&args[0]), legacy.join("mathesis"));
}
#[test]
fn sealed_stage_rejects_tampering_before_any_authenticated_effect() {
    let temp = tempfile::tempdir().unwrap();
    let stage = temp.path().join("stage");
    std::fs::create_dir_all(&stage).unwrap();
    write(&stage.join("plan.json"), &json!({"work":"exact"})).unwrap();
    write(
        &stage.join("seal.json"),
        &publisher::seal_files(&stage).unwrap(),
    )
    .unwrap();
    write(&stage.join("plan.json"), &json!({"work":"changed"})).unwrap();
    let mut git = Git::default();
    assert!(publisher::apply(&mut git, temp.path(), &stage, &mut json!({})).is_err());
    assert!(git.calls.is_empty());
}

// Exercise the admitted SDK's actual emitter/checker, rather than copying its
// generated path list into a fixture. One existing public record is sufficient
// to reproduce the consumer-format failure; no corpus or Lean build is needed.
fn sdk_projection_fixture(snapshot: &Path, output: &Path) -> Value {
    use std::io::{Read, Write};
    let catalog = Path::new(env!("CARGO_MANIFEST_DIR"));
    let works = read(&catalog.join("works.json")).unwrap();
    let work = arr(&works["works"])
        .iter()
        .find(|w| w["work"] == "a320043-square-values-refutation")
        .unwrap();
    let nodes = read(&catalog.join("nodes.json")).unwrap();
    let node = arr(&nodes["nodes"])
        .iter()
        .find(|n| n["work"] == work["work"] && n["target_digest"].is_null())
        .unwrap()
        .clone();
    let mut row = work.clone();
    row["id"] = work["work"].clone();
    row["revision"] = json!(work["current_version"].to_string());
    row["lean"] = work["lean_source"].clone();
    let proof = json!({"claim":node["claim"],"version":node["version"],"state":node["proof_state"],"target_digest":null,"next_step":node["next_step"],"proofs":[]});
    let served_node = node.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let (stop, stopped) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || loop {
        if stopped
            .recv_timeout(std::time::Duration::from_millis(5))
            .is_ok()
        {
            break;
        }
        let (mut stream, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
            Err(e) => panic!("{e}"),
        };
        loopback::blocking_reader(&stream, std::time::Duration::from_secs(5)).unwrap();
        let mut headers = Vec::new();
        let mut byte = [0; 1];
        while !headers.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            headers.push(byte[0]);
            assert!(headers.len() < 16384);
        }
        let request = String::from_utf8(headers).unwrap();
        let path = request.split_whitespace().nth(1).unwrap();
        let value = if path.starts_with("/api/v1/collected-papers?") {
            json!({"items":[row],"next_before":null})
        } else if path.starts_with(&format!(
            "/api/v1/collected-papers/{}/proofs?",
            s(&row["id"])
        )) {
            json!([proof])
        } else if path.starts_with("/api/v1/formalizations/opportunities?")
            && path.contains("status=unverified")
        {
            json!({"items":[served_node],"next_before":null})
        } else if path.starts_with("/api/v1/leaderboard") {
            json!([])
        } else if path == "/api/v1/formalization-requests" {
            json!({"requests":[],"paper_targets":[]})
        } else {
            assert!(
                [
                    "/api/v1/papers?",
                    "/api/v1/formalizations/opportunities?",
                    "/api/v1/research-problems?"
                ]
                .iter()
                .any(|p| path.starts_with(p)),
                "unexpected fixture route: {path}"
            );
            json!({"items":[],"next_before":null})
        };
        let bytes = packed(&value);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        )
        .unwrap();
        stream.write_all(&bytes).unwrap();
    });
    let binary = std::env::var("MATHESIS_CATALOG_BINARY").unwrap_or("mathesis-catalog".into());
    let captured = std::process::Command::new(&binary)
        .args([
            "snapshot",
            "--api-base",
            &format!("http://{address}"),
            "--output",
        ])
        .arg(snapshot)
        .output();
    stop.send(()).unwrap();
    server.join().unwrap();
    let captured = captured.unwrap();
    assert!(
        captured.status.success(),
        "{}",
        String::from_utf8_lossy(&captured.stderr)
    );
    assert_eq!(
        read(&snapshot.join("snapshot.json")).unwrap()["collected_works"],
        1
    );
    assert_eq!(
        read(&snapshot.join("snapshot.json")).unwrap()["directory_nodes"],
        1
    );
    run(
        &[
            binary.clone(),
            "render".into(),
            "--snapshot".into(),
            snapshot.to_string_lossy().into_owned(),
            "--output".into(),
            output.to_string_lossy().into_owned(),
            "--organization".into(),
            "mathesis-papers".into(),
        ],
        None,
    )
    .unwrap();
    run(
        &[
            binary,
            "check".into(),
            "--output".into(),
            output.to_string_lossy().into_owned(),
        ],
        None,
    )
    .unwrap();
    node
}

#[test]
fn admitted_sdk_projection_passes_publication_guards_and_retires_only_owned_paths() {
    // Reuse the test transport/remote snapshot, but exercise Api's REAL sync
    // implementation (Git's simpler sync fake cannot prove the deletion fence).
    struct ProjectionGit(Git);
    impl Api for ProjectionGit {
        fn call(
            &mut self,
            m: &str,
            p: &str,
            b: Option<&Value>,
            missing: bool,
        ) -> Result<Option<Value>> {
            self.0.call(m, p, b, missing)
        }
        fn repo(&mut self, n: &str, missing: bool) -> Result<Option<Value>> {
            self.0.repo(n, missing)
        }
        fn state(&mut self, n: &str) -> Result<State> {
            self.0.state(n)
        }
        fn blob(&mut self, n: &str, e: &Value) -> Result<Vec<u8>> {
            self.0.blob(n, e)
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let stage = temp.path().join("stage");
    let output = stage.join("output");
    let node = sdk_projection_fixture(&stage.join("snapshot"), &output);
    let formal_root = output.join("formalization");
    // This is the same shared guard executed immediately after SDK check by
    // prepare, and again by sealed apply before any destination is written.
    let formal = publisher::formalization_files(&formal_root).unwrap();
    let manifest = read(&formal_root.join(".mathesis/generated.json")).unwrap();
    for (p, bytes) in &formal {
        if p != ".mathesis/generated.json" {
            assert_eq!(
                manifest["sha256"][p],
                sha(bytes),
                "SDK artifact binding: {p}"
            );
        }
    }
    assert_eq!(
        read(&formal_root.join("index/nodes.json")).unwrap()["nodes"][0]["statement"],
        node["statement"]
    );
    assert!(formal.keys().any(|p| p.starts_with("tools/projection/")));
    let mut config = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("publisher.json")).unwrap();
    config["repository_aliases"] = json!({});
    write(&source.join("publisher.json"), &config).unwrap();
    write(&source.join("repositories.json"), &json!({})).unwrap();
    write(&source.join("publish.json"), &json!([])).unwrap();
    write(&stage.join("plan.json"), &json!({"original_mapping":{},"mapping":{},"new_works":[],"collection_works":[],"allow_list":[],"config":config})).unwrap();
    let mut git = ProjectionGit(Git::default());
    for name in ["publisher.json", "repositories.json", "publish.json"] {
        git.0.files.insert(
            format!("catalog/{name}"),
            std::fs::read(source.join(name)).unwrap(),
        );
    }
    let retired = ["scripts/check.py", "scripts/build.py", "src/retired.py"];
    let unowned = [
        "human.md",
        ".github/workflows/human.yml",
        "tools/human.rs",
        "tools/projection/src/human.rs",
        "tools/projection/src/lib.rs.candidate",
        "tools/projection/target/debug/cache",
        "target/debug/cache",
        ".lake/build/cache",
        "candidates/target.json",
    ];
    for p in retired.iter().chain(unowned.iter()) {
        git.0
            .files
            .insert(format!("formalization/{p}"), b"existing bytes".to_vec());
    }
    // Even a freshly resealed stage must reject unowned destinations, caches,
    // candidate controls and new Python in the old managed script namespace.
    for p in unowned.iter().chain(retired.iter()).chain(
        [
            "tools/other/Cargo.toml",
            "tools/projection/src/candidate.rs",
            "scripts/new.py",
        ]
        .iter(),
    ) {
        atomic(&formal_root.join(p), b"must not publish").unwrap();
        assert!(publisher::formalization_files(&formal_root).is_err(), "{p}");
        write(
            &stage.join("seal.json"),
            &publisher::seal_files(&stage).unwrap(),
        )
        .unwrap();
        let error = publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap_err();
        assert!(
            error.to_string().contains("unmanaged formalization output"),
            "{p}: {error}"
        );
        assert!(git.0.calls.is_empty(), "authenticated effect for {p}");
        std::fs::remove_file(formal_root.join(p)).unwrap();
    }
    write(
        &stage.join("seal.json"),
        &publisher::seal_files(&stage).unwrap(),
    )
    .unwrap();
    publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap();
    let tree = git
        .0
        .calls
        .iter()
        .find(|(m, p, _)| m == "POST" && p == "/repos/mathesis-papers/formalization/git/trees")
        .unwrap()
        .2
        .as_ref()
        .unwrap();
    for p in formal.keys() {
        assert!(
            arr(&tree["tree"])
                .iter()
                .any(|r| r["path"] == *p && !r["sha"].is_null()),
            "missing generated path: {p}"
        );
    }
    for p in retired {
        assert!(
            arr(&tree["tree"])
                .iter()
                .any(|r| r["path"] == p && r["sha"].is_null()),
            "legacy path not retired: {p}"
        );
    }
    for p in unowned {
        assert!(
            arr(&tree["tree"]).iter().all(|r| r["path"] != p),
            "human/cache path changed: {p}"
        );
    }
    let update = git
        .0
        .calls
        .iter()
        .find(|(m, p, _)| {
            m == "PATCH" && p == "/repos/mathesis-papers/formalization/git/refs/heads/main"
        })
        .unwrap()
        .2
        .as_ref()
        .unwrap();
    assert_eq!(update["force"], false);
    assert_eq!(
        publisher::formalization_files(&formal_root).unwrap(),
        formal
    );
    println!(
        "admitted SDK composition: 1 genuine public work/node, {} generated files passed shared prepare/apply guard and real Git sync; {} legacy Python paths retired; {} unowned paths preserved; resealed invalid outputs refused before writes",
        formal.len(), retired.len(), unowned.len()
    );
}
#[test]
fn current_repository_mapping_is_preserved_even_when_titles_or_doi_change() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = read(&root.join("publisher.json")).unwrap();
    let mapping = read(&root.join("repositories.json")).unwrap();
    let works = read(&root.join("works.json")).unwrap();
    let allowed = read(&root.join("publish.json")).unwrap();
    let (selected, eligible) = publisher::select_works(&config, &allowed, &works["works"]).unwrap();
    let planned = publisher::plan_repositories(
        &mapping,
        &eligible,
        &selected,
        s(&config["repository_naming"]),
    )
    .unwrap();
    for (work, name) in object(&mapping).unwrap() {
        assert_eq!(&planned[work], name);
    }
    collection::validate_aliases(&planned, &config["repository_aliases"]).unwrap();
}
#[test]
fn exact_publication_tree_recovers_lost_receipt_and_refuses_human_change() {
    let mut git = Git::default();
    git.files
        .insert("example/paper.json".into(), b"exact".to_vec());
    let current = git.state("example").unwrap();
    let tree: Value = current
        .entries
        .iter()
        .map(|(n, r)| (n.clone(), json!({"sha":r["sha"],"mode":r["mode"]})))
        .collect();
    let mut state = json!({"key":"saved-key","phase":"sources_saved","identity":{"paper":{"repository":"mathesis-papers/example"}},"paper_commit":"0".repeat(40),"publication_intent":{"source_tree":tree,"manifest":{"work":"exact"}}});
    let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
    ledger.get("saved-key").unwrap();
    assert!(hosted::recover_publication(&mut ledger, &mut state).unwrap());
    assert_eq!(state["phase"], "publication_pending");
    state["publication_intent"]["source_tree"]["paper.json"]["sha"] = json!("b".repeat(40));
    assert!(hosted::recover_publication(&mut ledger, &mut state).is_err());
    assert_eq!(state["expected_manifest"]["work"], "exact");
}
#[test]
fn unsafe_archive_and_source_paths_cannot_escape_or_follow_secrets() {
    for n in [
        "../secret",
        "a/../b",
        "/absolute",
        "a//b",
        "a/.git/config",
        "a\\b",
        "a/./b",
    ] {
        assert!(safe_path(n).is_err(), "{n}");
    }
    let temp = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("/tmp", temp.path().join("linked")).unwrap();
    assert!(confined(temp.path(), "linked/secret").is_err());
}
#[test]
fn collection_alias_moves_only_navigation_without_rewriting_frozen_record() {
    let value = json!({"work":"exact","repository_url":"https://github.com/mathesis-papers/old","site_url":"https://papers.trureturing.org/old/","reading":{"zh":"https://papers.trureturing.org/old/zh/"},"source":"https://example.invalid/original"});
    let result = collection::relocate_materials(&value, "old", "new").unwrap();
    assert_eq!(
        result["reading"]["zh"],
        "https://papers.trureturing.org/new/zh/"
    );
    assert_eq!(result["source"], value["source"]);
    assert_eq!(value["site_url"], "https://papers.trureturing.org/old/");
}
#[test]
fn pages_checks_exact_artifact_before_one_post_and_never_retries_uncertain_deploy() {
    struct Fake {
        posts: usize,
        bad: bool,
    }
    impl pages::PagesApi for Fake {
        fn call(&mut self, m: &str, _: &str, _: Option<&Value>) -> Result<Value> {
            if m == "POST" {
                self.posts += 1;
                return Err(Error::Uncertain("lost deployment receipt".into()));
            }
            Ok(
                json!({"artifacts":[{"id":12,"name":"paper-1-1","expired":false,"workflow_run":{"id":1,"head_sha":if self.bad{"b".repeat(40)}else{"a".repeat(40)}}}]}),
            )
        }
        fn oidc(&mut self, _: &BTreeMap<String, String>) -> Result<String> {
            Ok("test-oidc-not-real".into())
        }
        fn pause(&mut self, _: u64) {}
    }
    let env = BTreeMap::from([
        ("GITHUB_REPOSITORY".into(), "mathesis-papers/example".into()),
        ("GITHUB_SHA".into(), "a".repeat(40)),
        ("GITHUB_RUN_ID".into(), "1".into()),
        ("ARTIFACT_ID".into(), "12".into()),
        ("ARTIFACT_NAME".into(), "paper-1-1".into()),
    ]);
    let mut fake = Fake {
        posts: 0,
        bad: true,
    };
    assert!(pages::deploy(&env, &mut fake).is_err());
    assert_eq!(fake.posts, 0);
    fake.bad = false;
    assert!(pages::deploy(&env, &mut fake).is_err());
    assert_eq!(fake.posts, 1);
}
#[test]
fn genuine_current_source_packet_stays_preparing_without_admission() {
    let issue: Value =
        serde_json::from_str(include_str!("fixtures/request-78/canonical-request.json")).unwrap();
    let p: Value = serde_json::from_str(include_str!("fixtures/request-78/proposal.json")).unwrap();
    let records =
        curation::inventory(&[issue], &json!({"targets":{}}), &Default::default(), None).unwrap();
    assert_eq!(records[0]["source_digest"], p["source_digest"]);
    assert_eq!(records[0]["state"], "preparing");
    assert!(records[0]["target"].is_null());
    let temp = tempfile::tempdir().unwrap();
    curation::stage(&p, temp.path()).unwrap();
    assert_eq!(
        std::fs::read(temp.path().join("request-78.lean")).unwrap(),
        s(&p["target"]["lean"]).as_bytes()
    );
    assert!(!temp.path().join("receipt.json").exists());
}

#[test]
fn navigation_hints_preserve_outer_destinations_and_never_promote_them_to_evidence() {
    let url = "http://example.invalid/?source=(https://zenodo.org/records/24406600)";
    for presentation in [
        url.to_owned(),
        format!("[{url}]({url})"),
        format!("[proof](<{url}> \"Exact locator\")"),
        format!("\n[source]: {url} \"Exact locator\""),
    ] {
        let refs = curation::references(&presentation);
        assert!(refs.contains(&url.to_owned()), "{presentation}: {refs:?}");
        assert!(!refs.contains(&"https://zenodo.org/records/24406600".to_owned()));
    }
    assert!(curation::references(&format!("custom+source:opaque({url})")).is_empty());
}

#[test]
fn whole_source_audit_refuses_rehashed_vacuous_partial_and_weakened_real_candidate() {
    let issue: Value =
        serde_json::from_str(include_str!("fixtures/request-78/canonical-request.json")).unwrap();
    let proposal: Value =
        serde_json::from_str(include_str!("fixtures/request-78/proposal.json")).unwrap();
    let audit: Value =
        serde_json::from_str(include_str!("fixtures/request-78/audit.json")).unwrap();
    let record = curation::inventory(&[issue], &json!({"targets":{}}), &Default::default(), None)
        .unwrap()
        .remove(0);
    let sources = BTreeMap::from([(
        "note.tex".into(),
        include_bytes!("fixtures/request-78/sources/note.tex").to_vec(),
    )]);
    assert_eq!(
        curation::validate(&record, &proposal, &audit, &sources).unwrap()["state"],
        "awaiting_pinned_elaboration_and_owner_review"
    );
    // These are explicit, source-specific negative review fixtures. The SDK
    // authenticates bindings/review structure; it is not an equivalence oracle.
    for (lean,reason) in [
        ("import Mathlib\ndef wishpool_target_prop : Prop := True\n","The exact Lemma 3 asks for a uniform quantitative bound over every positive dimension and every four unitaries; True removes all of those quantified mathematical conclusions."),
        ("import Mathlib\ndef wishpool_target_prop : Prop := ∀ g : Nat, g = 1 → (0 : Real) ≤ 1\n","Restricting g to one discards every higher-dimensional unitary family covered by the source's g ≥ 1 quantifier. The dimension-independent 1/144 correlation gap is also absent."),
        ("import Mathlib\ndef wishpool_target_prop : Prop := ∀ r : Real, 0 ≤ r → 0 ≤ r\n","The source explicitly requires a 1/144 lower bound for the deviation from its concrete four-by-four Gram matrix. Replacing that lower bound with nonnegativity loses the quantitative conclusion and its unitary hypotheses.")
    ] {
        let mut p=proposal.clone(); p["target"]["lean"]=json!(lean);p["target"]["target_digest"]=json!(sha(lean.as_bytes()));
        p["clauses"][0]["lean_fragment"]=json!(lean.lines().last().unwrap());
        let mut a=audit.clone();a["proposal_digest"]=json!(sha(&packed(&p)));a["disposition"]=json!("revise");a["clauses"][0]["verdict"]=json!("gap");a["clauses"][0]["conclusion"]=json!(reason);a["source_completeness_argument"]=json!(reason);a["omitted_source_clauses"]=json!([reason]);
        // All target/proposal/audit bindings are recomputed. Refusal comes from
        // the independently supplied whole-source objection, not stale hashes.
        assert_eq!(curation::validate(&record,&p,&a,&sources).unwrap()["state"],"requires_source_revision");
        assert!(curation::maintenance_files(&record,&p,&a,&sources,&json!({"targets":{},"environment":p["environment"]})).is_err());
    }
}

#[test]
fn publication_revalidation_reads_successful_container_receipt_without_writing_its_log() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("paper");
    let run = temp.path().join("run");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&run).unwrap();
    std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(&repo)
        .status()
        .unwrap();
    atomic(&repo.join("story.md"), b"Exact source").unwrap();
    let result = json!({"status":"prepared","summary":"Actual source fixture","visualization":{"decision":"not_useful","reason":"This fixture has no explanatory interaction."},"outputs":["story.md"],"checks":["fixture receipt"],"requests":[],"doi_observation":"not performed","remaining":[]});
    write(&run.join("result.json"), &result).unwrap();
    write(&repo.join("_site/mathesis-materials.json"),&json!({"reading":{"en":"https://papers.trureturing.org/example/en/","zh":"https://papers.trureturing.org/example/zh/"},"slides":[{"language":"en","pdf_url":"https://papers.trureturing.org/example/slides.pdf","notes_url":"https://papers.trureturing.org/example/notes.pdf"}],"visualizations":[]})).unwrap();
    let sources = content::source_inventory(&repo).unwrap();
    write(&run.join("source-sha256.json"), &sources).unwrap();
    write(
        &run.join("site-sha256.json"),
        &content::site_inventory(&repo).unwrap(),
    )
    .unwrap();
    let checkpoint = json!({"state":"local_checks_passed","source_sha256":digest(&sources),"visualization":result["visualization"],"completed_checks":[{"name":"Validate EPUB editions","finished_at":"fixture-complete"},{"name":"Inspect rendered pages","finished_at":"fixture-complete"},{"name":"Inspect PDFs, slides and video","finished_at":"fixture-complete"}]});
    write(&run.join("checkpoint.json"), &checkpoint).unwrap();
    atomic(&run.join("operator-checks.log"), b"Immutable renderer log").unwrap();
    std::fs::set_permissions(
        run.join("operator-checks.log"),
        std::fs::Permissions::from_mode(0o400),
    )
    .unwrap();
    assert_eq!(content::checked_run(&repo, &run).unwrap(), checkpoint);
    assert_eq!(
        std::fs::read(run.join("operator-checks.log")).unwrap(),
        b"Immutable renderer log"
    );
    assert_eq!(read(&run.join("checkpoint.json")).unwrap(), checkpoint);
    atomic(&repo.join("story.md"), b"Post-build tamper").unwrap();
    assert!(content::checked_run(&repo, &run).is_err());
}

#[test]
fn authenticated_transport_refuses_redirects_and_rejects_disguised_loopback_origins() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut headers = Vec::new();
        let mut byte = [0u8; 1];
        while stream.read_exact(&mut byte).is_ok() {
            headers.push(byte[0]);
            if headers.ends_with(b"\r\n\r\n") {
                break;
            }
            assert!(headers.len() < 16384);
        }
        assert!(String::from_utf8_lossy(&headers)
            .to_lowercase()
            .contains("authorization: bearer fixture-only"));
        stream.write_all(b"HTTP/1.1 302 Found\r\nLocation: https://example.invalid/never-forward-credential\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let error = mathesis_catalog_control::github::Http::new()
        .unwrap()
        .request(
            "fixture",
            "GET",
            &format!("http://{address}/source"),
            Some("fixture-only"),
            None,
            None,
            1024,
            false,
        )
        .unwrap_err();
    assert!(matches!(error, Error::Http { status: 302, .. }));
    server.join().unwrap();
    for url in [
        "http://127.0.0.1:80@evil.invalid/",
        "http://localhost:80/unsafe-path",
        "https://api.github.com?token=bad",
    ] {
        assert!(mathesis_catalog_control::github::Github::new("fixture-only".into(), url).is_err());
    }
}

#[test]
fn git_transaction_keeps_unowned_human_files_uses_original_parent_and_never_force_updates() {
    struct Transaction {
        calls: Vec<(String, String, Option<Value>)>,
    }
    impl Api for Transaction {
        fn call(&mut self, m: &str, p: &str, b: Option<&Value>, _: bool) -> Result<Option<Value>> {
            self.calls.push((m.into(), p.into(), b.cloned()));
            if p.ends_with("/blobs") {
                let content = unb64(s(&b.unwrap()["content"]))?;
                return Ok(Some(json!({"sha":blob_sha(&content)})));
            }
            Ok(Some(json!({"sha":"b".repeat(40)})))
        }
    }
    let old = State {
        branch: "main".into(),
        parent: "a".repeat(40),
        tree: "c".repeat(40),
        entries: BTreeMap::from([
            (
                "human.md".into(),
                json!({"sha":"d".repeat(40),"mode":"100644","type":"blob"}),
            ),
            (
                "owned.json".into(),
                json!({"sha":"e".repeat(40),"mode":"100644","type":"blob"}),
            ),
        ]),
    };
    let files = BTreeMap::from([("owned.json".into(), b"exact new source".to_vec())]);
    let mut tx = Transaction { calls: vec![] };
    tx.sync(
        "example",
        &files,
        &|p| p == "owned.json",
        "checked publication",
        Some(old),
        &BTreeMap::new(),
    )
    .unwrap();
    let tree = tx
        .calls
        .iter()
        .find(|(_, p, _)| p.ends_with("/trees"))
        .unwrap()
        .2
        .as_ref()
        .unwrap();
    assert!(arr(&tree["tree"]).iter().all(|r| r["path"] != "human.md"));
    let commit = tx
        .calls
        .iter()
        .find(|(_, p, _)| p.ends_with("/commits"))
        .unwrap()
        .2
        .as_ref()
        .unwrap();
    assert_eq!(commit["parents"], json!(["a".repeat(40)]));
    let update = tx
        .calls
        .iter()
        .find(|(m, _, _)| m == "PATCH")
        .unwrap()
        .2
        .as_ref()
        .unwrap();
    assert_eq!(update["force"], false);
}

#[test]
fn successive_collection_versions_preserve_original_bytes_and_ownership_without_adopting_human_files(
) {
    let original = BTreeMap::from([
        ("versions/v1/paper.pdf".into(), b"original v1 PDF".to_vec()),
        (
            "versions/v1/source.archive".into(),
            b"original v1 manuscript".to_vec(),
        ),
    ]);
    let marker: Value =
        serde_json::from_slice(&collection::ownership(&original, "example", &json!(1))).unwrap();
    let mut git = Git::default();
    for (n, d) in &original {
        git.files.insert(format!("example/{n}"), d.clone());
    }
    git.files.insert(
        "example/versions/v1/human-note.txt".into(),
        b"unrelated author's note".to_vec(),
    );
    let remote = git.state("example").unwrap();
    let mut second = BTreeMap::from([("versions/v2/paper.pdf".into(), b"actual v2 PDF".to_vec())]);
    let mut modes = BTreeMap::new();
    publisher::carry_collection_history(
        &mut git,
        "example",
        &remote.entries,
        &marker,
        &mut second,
        &mut modes,
    )
    .unwrap();
    for (n, d) in &original {
        assert_eq!(&second[n], d);
    }
    assert!(!second.contains_key("versions/v1/human-note.txt"));
    let second_marker: Value =
        serde_json::from_slice(&collection::ownership(&second, "example", &json!(2))).unwrap();
    for n in original.keys() {
        assert_eq!(second_marker["sha256"][n], marker["sha256"][n]);
        assert_eq!(second_marker["git_blobs"][n], marker["git_blobs"][n]);
    }
    for (n, d) in &second {
        git.files.insert(format!("example/{n}"), d.clone());
    }
    let remote = git.state("example").unwrap();
    let mut third = BTreeMap::from([("versions/v3/paper.pdf".into(), b"actual v3 PDF".to_vec())]);
    publisher::carry_collection_history(
        &mut git,
        "example",
        &remote.entries,
        &second_marker,
        &mut third,
        &mut modes,
    )
    .unwrap();
    assert_eq!(
        third["versions/v1/paper.pdf"],
        original["versions/v1/paper.pdf"]
    );
    assert_eq!(
        third["versions/v2/paper.pdf"],
        second["versions/v2/paper.pdf"]
    );
    assert!(!third.contains_key("versions/v1/human-note.txt"));
    let mut tampered = remote.entries;
    tampered.get_mut("versions/v1/paper.pdf").unwrap()["sha"] = json!("0".repeat(40));
    assert!(publisher::carry_collection_history(
        &mut git,
        "example",
        &tampered,
        &second_marker,
        &mut BTreeMap::new(),
        &mut BTreeMap::new()
    )
    .is_err());
}

#[derive(Default)]
struct PublicationFetch(BTreeMap<String, Vec<u8>>);
impl doi::Fetch for PublicationFetch {
    fn fetch(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
        let data = self
            .0
            .get(url)
            .ok_or_else(|| Error::Retryable(format!("unpublished: {url}")))?;
        ensure(data.len() <= cap, "fixture response too large")?;
        Ok(data.clone())
    }
}
fn publication_paper(work: &str, repo: &str, version: u64, pdf: &[u8], source: &[u8]) -> Value {
    json!({"source_identity":"Mathesis public projection","work":{"work":work,"repository_name":repo,"current_version":version,"publication":"public","title":work,"doi":null},"files":{"pdf":{"path":"paper.pdf","sha256":sha(pdf),"matches_public":true},"source":{"path":"source.archive","sha256":sha(source),"matches_public":true}}})
}

#[test]
fn ordinary_book_alias_adaptation_preserves_registration_and_frozen_credit() {
    for recorded_repo in ["original", "canonical"] {
        for configured_repo in [recorded_repo, "canonical"] {
            for base in ["original", "canonical"] {
                let paper = packed(
                    &json!({"work":{"work":"example","repository_name":recorded_repo,"current_version":2,"doi":"10.1234/original","authors":[{"name":"Original author"}]}}),
                );
                let prefix = b"Original source, authors, DOI and credit\n";
                let original = BTreeMap::from([
                    ("paper.json".into(), paper.clone()),
                    (".mathesis/generated.json".into(), packed(&json!({"sha256":{"paper.json":sha(&paper),"README.md":sha(prefix)}}))),
                    ("README.md".into(), [prefix.as_slice(), collection::FRONT.as_bytes(), b"Read https://papers.trureturing.org/original/\n"].concat()),
                    ("site.toml".into(), format!("[site]\nrepo = \"mathesis-papers/{configured_repo}\"\nbase_url = \"https://papers.trureturing.org/{base}/\"\n[books]\norder = [\"original-book\"]\n").into_bytes()),
                    ("versions/v2/publication/paper.json".into(),paper.clone()),
                    (".mathesis/collection-history.json".into(),packed(&json!({"source_commit":"a".repeat(40),"sha256":{"versions/v2/publication/paper.json":sha(&paper)}}))),
                ]);
                let adapted = collection::relocate_book(
                    &original,
                    "original",
                    "canonical",
                    &format!("mathesis-papers/{configured_repo}"),
                )
                .unwrap();
                for name in [
                    "versions/v2/publication/paper.json",
                    ".mathesis/collection-history.json",
                ] {
                    assert_eq!(adapted[name], original[name]);
                }
                let mut current: Value = serde_json::from_slice(&adapted["paper.json"]).unwrap();
                assert_eq!(current["work"]["repository_name"], "canonical");
                current["work"]["repository_name"] = json!(recorded_repo);
                assert_eq!(current, serde_json::from_slice::<Value>(&paper).unwrap());
                let mut marker: Value =
                    serde_json::from_slice(&adapted[".mathesis/generated.json"]).unwrap();
                assert_eq!(marker["sha256"]["paper.json"], sha(&adapted["paper.json"]));
                marker["sha256"]["paper.json"] = json!(sha(&paper));
                assert_eq!(
                    marker,
                    serde_json::from_slice::<Value>(&original[".mathesis/generated.json"]).unwrap()
                );
                assert_eq!(
                    collection::front_prefix(&adapted["README.md"]).unwrap(),
                    prefix
                );
                let site: toml::Value =
                    toml::from_str(std::str::from_utf8(&adapted["site.toml"]).unwrap()).unwrap();
                assert_eq!(
                    site["site"]["repo"].as_str(),
                    Some(format!("mathesis-papers/{configured_repo}").as_str())
                );
                assert_eq!(
                    site["site"]["base_url"].as_str(),
                    Some("https://papers.trureturing.org/canonical/")
                );
                assert_eq!(site["books"]["order"][0].as_str(), Some("original-book"));
                assert_eq!(
                    collection::relocate_book(
                        &adapted,
                        "original",
                        "canonical",
                        &format!("mathesis-papers/{configured_repo}")
                    )
                    .unwrap(),
                    adapted
                );
                let mut foreign = original.clone();
                // An expected address in a comment cannot authorize a foreign table value.
                foreign.insert("site.toml".into(), format!("[site]\n# repo = \"mathesis-papers/{recorded_repo}\"\nrepo = \"other/foreign\"\nbase_url = \"https://papers.trureturing.org/{base}/\"\n").into_bytes());
                assert!(collection::relocate_book(
                    &foreign,
                    "original",
                    "canonical",
                    &format!("mathesis-papers/{configured_repo}")
                )
                .is_err());
                let mut edited = original.clone();
                edited.get_mut("paper.json").unwrap().push(b' ');
                assert!(collection::relocate_book(
                    &edited,
                    "original",
                    "canonical",
                    &format!("mathesis-papers/{configured_repo}")
                )
                .is_err());
                let mut edited = original.clone();
                edited.get_mut("README.md").unwrap()[0] = b'X';
                assert!(collection::relocate_book(
                    &edited,
                    "original",
                    "canonical",
                    &format!("mathesis-papers/{configured_repo}")
                )
                .is_err());
            }
        }
    }
}

#[test]
fn ordinary_publication_preserves_historical_products_and_requires_exact_current_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let stage = tmp.path().join("stage");
    let output = stage.join("output");
    let mut git = Git::default();
    let mut mapping = json!({});
    let mut works = vec![];
    let mut public = PublicationFetch::default();
    // No-alias authored book, renamed authored book, and pending collection.
    // Include a non-incident version pair to exercise the class invariant.
    for (work, repo, version, pending) in [
        ("theta", "theta", 3, false),
        ("hexagon", "doi-hexagon", 5, false),
        ("okada", "doi-okada", 3, true),
        ("another", "another", 7, false),
    ] {
        mapping[work] = json!(repo);
        let pdf = format!("%PDF-current {work} {version}").into_bytes();
        let archive = format!("current source {work} {version}").into_bytes();
        let paper = publication_paper(work, repo, version, &pdf, &archive);
        works.push(paper["work"].clone());
        let projection = output.join("papers").join(repo);
        write(&projection.join("paper.json"), &paper).unwrap();
        atomic(&projection.join("paper.pdf"), &pdf).unwrap();
        atomic(&projection.join("source.archive"), &archive).unwrap();
        let old_pdf = format!("%PDF-original {work}").into_bytes();
        let old_source = format!("original source {work}").into_bytes();
        let old = publication_paper(work, repo, 2, &old_pdf, &old_source);
        let site = format!("https://papers.trureturing.org/{repo}/");
        let manifest = json!({"schema":"mathesis.materials.v1","work":work,"version":2,"repository_url":format!("https://github.com/mathesis-papers/{repo}"),"site_url":site,"reading":{"en":format!("{site}en/")},"slides":[],"videos":[],"visualizations":[]});
        let mut root = BTreeMap::from([
            ("paper.json".into(), packed(&old)),
            ("paper.pdf".into(), old_pdf),
            ("source.archive".into(), old_source),
            (".mathesis/generated.json".into(), packed(&json!({}))),
            (
                "books/original-reading.md".into(),
                b"Original explanation and credit".to_vec(),
            ),
            (
                "slides/original.pdf".into(),
                b"%PDF-original slides".to_vec(),
            ),
            (
                "provider-receipt.json".into(),
                b"immutable original receipt and operation key".to_vec(),
            ),
            ("versions/v1/paper.pdf".into(), b"%PDF-original v1".to_vec()),
            (
                format!("versions/v{version}/paper.json"),
                packed(&json!({"old_independent_projection":"retain original identity and paths"})),
            ),
        ]);
        if pending {
            root.insert(
                collection::MARKER.into(),
                collection::ownership(&root, work, &json!(2)),
            );
        } else {
            root.insert(
                ".mathesis/book.json".into(),
                packed(&json!({"work":work,"version":2,"book":work})),
            );
            root.insert(".mathesis/collection-history.json".into(),packed(&json!({"schema":"mathesis.collection-history.v1","work":work,"source_commit":"a".repeat(40),"sha256":root.iter().filter(|(n,_)|n.starts_with("versions/")).map(|(n,b)|(n.clone(),json!(sha(b)))).collect::<serde_json::Map<_,_>>() })));
        }
        for (name, data) in root {
            git.files.insert(format!("{repo}/{name}"), data);
        }
        public.0.insert(
            site.clone(),
            b"<!doctype html><html>Original material landing".to_vec(),
        );
        public
            .0
            .insert(format!("{site}mathesis-materials.json"), packed(&manifest));
        public
            .0
            .insert(format!("{site}en/"), b"<html>Original reading".to_vec());
        // This empty current row is the SDK's existing policy for old products.
        write(
            &output
                .join("catalog/materials")
                .join(work)
                .join("materials.json"),
            &json!({"reading":{},"slides":[],"videos":[],"visualizations":[]}),
        )
        .unwrap();
    }
    publisher::material_downloads(
        &mapping,
        &works
            .iter()
            .map(|w| (s(&w["work"]).into(), w.clone()))
            .collect(),
        &stage.join("materials"),
        &json!({}),
        &source.join("materials"),
        &public,
    )
    .unwrap();
    assert!(
        !stage.join("materials").exists(),
        "old readings must never enter SDK current inputs"
    );
    let config = json!({"book_works":works.iter().map(|w|w["work"].clone()).collect::<Vec<_>>(),"repository_aliases":{}});
    for (name, value) in [
        ("repositories.json", mapping.clone()),
        ("publish.json", json!([])),
        ("publisher.json", config.clone()),
    ] {
        write(&source.join(name), &value).unwrap();
        git.files.insert(format!("catalog/{name}"), packed(&value));
    }
    write(&stage.join("plan.json"),&json!({"original_mapping":mapping,"mapping":mapping,"allow_list":[],"config":config,"new_works":[],"collection_works":[]})).unwrap();
    write(&output.join("catalog/repositories.json"), &mapping).unwrap();
    write(&output.join("catalog/works.json"), &json!({"works":works})).unwrap();
    write(
        &output.join("catalog/snapshot.json"),
        &json!({"time":"2026-11-30T00:00:00Z"}),
    )
    .unwrap();
    let index = object(&mapping)
        .unwrap()
        .values()
        .map(|r| {
            format!(
                "<a href=\"https://papers.trureturing.org/{}/\">Reading and materials</a>",
                s(r)
            )
        })
        .collect::<Vec<_>>()
        .join("");
    atomic(&output.join("site/index.html"), index.as_bytes()).unwrap();
    atomic(&output.join("site/CNAME"), b"papers.trureturing.org\n").unwrap();
    atomic(&output.join("profile/README.md"), b"profile").unwrap();
    atomic(&stage.join("checklist.md"), b"existing checklist").unwrap();
    write(
        &output.join("formalization/snapshot.json"),
        &json!({"schema":"mathesis.formalization-repository.v1"}),
    )
    .unwrap();
    write(
        &output.join("formalization/.mathesis/generated.json"),
        &json!({}),
    )
    .unwrap();
    let inventory = publisher::factory(
        &output,
        &mapping,
        &BTreeMap::new(),
        &works.iter().map(|w| s(&w["work"]).into()).collect(),
    )
    .unwrap();
    assert!(arr(&inventory["entries"])
        .iter()
        .all(|r| arr(&r["reading_languages"]).is_empty()
            && r["historical_materials"]["version"] == 2));
    let displayed = std::fs::read_to_string(output.join("site/index.html")).unwrap();
    assert_eq!(
        displayed
            .matches("Historical materials (version 2)")
            .count(),
        4
    );
    assert_eq!(displayed.matches("current materials pending").count(), 4);
    let feed_name = mathesis_catalog_control::paper_targets::FEED;
    let feed_url = format!("https://papers.trureturing.org/{feed_name}");
    let feed = include_bytes!("fixtures/paper-targets/feed.json");
    atomic(&stage.join("output/site").join(feed_name), feed).unwrap();
    atomic(&stage.join("output/catalog").join(feed_name), feed).unwrap();
    let before = git.files.clone();
    write(
        &stage.join("seal.json"),
        &publisher::seal_files(&stage).unwrap(),
    )
    .unwrap();
    publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap();
    for (path, data) in &before {
        if path.starts_with("catalog/")
            || path.ends_with(collection::MARKER)
            || path.ends_with("collection-history.json")
        {
            continue;
        }
        assert_eq!(&git.files[path], data, "old bytes changed: {path}");
    }
    // Publish only to the in-memory readback transport. No external effects.
    for (path, data) in &git.files {
        public.0.insert(
            format!(
                "https://raw.githubusercontent.com/mathesis-papers/{}/main/{}",
                path.split_once('/').unwrap().0,
                path.split_once('/').unwrap().1
            ),
            data.clone(),
        );
    }
    for row in arr(&inventory["entries"]) {
        let repo = s(&mapping[s(&row["work"])]);
        for name in ["paper.json", "paper.pdf", "source.archive"] {
            let path = format!("{}{name}", s(&row["manuscript_path"]));
            public.0.insert(
                format!("{}{path}", s(&row["site_url"])),
                git.files[&format!("{repo}/{path}")].clone(),
            );
        }
    }
    let verified = publisher::verify(&stage, &public).unwrap();
    assert_eq!(verified["passed"], 4, "{verified}");
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["paper_targets_feed_ok"],
        false
    );
    public.0.insert(feed_url.clone(), feed.to_vec());
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["paper_targets_feed_ok"],
        true
    );
    public
        .0
        .insert(feed_url.clone(), b"stale projection".to_vec());
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["paper_targets_feed_ok"],
        false
    );
    public.0.insert(feed_url, feed.to_vec());
    assert!(arr(&verified["entries"])
        .iter()
        .all(|r| r["current_materials"] == "pending" && arr(&r["reading_languages"]).is_empty()));
    let url = "https://raw.githubusercontent.com/mathesis-papers/theta/main/versions/v3/publication/paper.pdf";
    let exact = public.0.remove(url).unwrap();
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["passed"],
        3,
        "missing snapshot cannot pass"
    );
    public
        .0
        .insert(url.into(), b"%PDF-old relabelled as new".to_vec());
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["passed"],
        3,
        "wrong current bytes cannot pass"
    );
    public.0.insert(url.into(), exact);
    let url = "https://papers.trureturing.org/theta/mathesis-materials.json";
    let exact = public.0[url].clone();
    let mut forged: Value = serde_json::from_slice(&exact).unwrap();
    forged["version"] = json!(3);
    public.0.insert(url.into(), packed(&forged));
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["passed"],
        3,
        "old reading cannot be certified as new"
    );
    public.0.insert(url.into(), exact);
    let deployed_url =
        "https://papers.trureturing.org/theta/versions/v3/publication/source.archive";
    let deployed = public.0.remove(deployed_url).unwrap();
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["passed"],
        3,
        "Git publication without deployed source must fail"
    );
    public.0.insert(deployed_url.into(), deployed);
    let stable = git.files.clone();
    publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap();
    assert_eq!(
        git.files, stable,
        "retry changed history or original products"
    );
    // When current materials really arrive, their own manuscript must match
    // the current snapshot as well. A new root mismatch must remain visible.
    let mut current_inventory = inventory.clone();
    let row = current_inventory["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["work"] == "another")
        .unwrap();
    row["historical_materials"] = Value::Null;
    let current_site = "https://papers.trureturing.org/another/";
    let mut manifest: Value =
        serde_json::from_slice(&public.0[&format!("{current_site}mathesis-materials.json")])
            .unwrap();
    manifest["version"] = json!(7);
    public.0.insert(
        format!("{current_site}mathesis-materials.json"),
        packed(&manifest),
    );
    write(&stage.join("materials/another.json"), &manifest).unwrap();
    write(&stage.join("factory/factory.json"), &current_inventory).unwrap();
    for name in ["paper.json", "paper.pdf", "source.archive"] {
        public.0.insert(
            format!("https://raw.githubusercontent.com/mathesis-papers/another/main/{name}"),
            std::fs::read(output.join("papers/another").join(name)).unwrap(),
        );
    }
    let current = publisher::verify(&stage, &public).unwrap();
    assert_eq!(current["passed"], 4, "{current}");
    assert_eq!(
        arr(&current["entries"])
            .iter()
            .find(|r| r["work"] == "another")
            .unwrap()["reading_languages"],
        json!(["en"])
    );
    let root_paper_url =
        "https://raw.githubusercontent.com/mathesis-papers/another/main/paper.json";
    let root_source_url =
        "https://raw.githubusercontent.com/mathesis-papers/another/main/source.archive";
    let original_paper = public.0[root_paper_url].clone();
    let original_source = public.0.remove(root_source_url).unwrap();
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["passed"],
        3,
        "declared archive download must exist"
    );
    let mut legacy: Value = serde_json::from_slice(&original_paper).unwrap();
    legacy["files"]["source"]["path"] = json!("manuscript/");
    public.0.insert(root_paper_url.into(), packed(&legacy));
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["passed"],
        4,
        "directory-only legacy source still requires exact current published archive"
    );
    legacy["files"]["source"]["sha256"] = json!("0".repeat(64));
    public.0.insert(root_paper_url.into(), packed(&legacy));
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["passed"],
        3,
        "legacy source identity mismatch must fail"
    );
    public.0.insert(root_paper_url.into(), original_paper);
    public.0.insert(root_source_url.into(), original_source);
    public.0.insert(
        "https://raw.githubusercontent.com/mathesis-papers/another/main/source.archive".into(),
        b"wrong newly published source".to_vec(),
    );
    assert_eq!(
        publisher::verify(&stage, &public).unwrap()["passed"],
        3,
        "a new root source mismatch must fail"
    );
    git.files.insert(
        "theta/versions/v3/publication/paper.pdf".into(),
        b"tampered snapshot".to_vec(),
    );
    let remote = git.state("theta").unwrap();
    assert!(publisher::publication_snapshot(
        &mut git,
        "theta",
        &remote,
        &output.join("papers/theta")
    )
    .is_err());
}

// Optional read-only incident replay. Capture exact public inputs and render
// the three-work subset with the admitted SDK; ordinary CI uses the hermetic
// class regression above. All publish/deploy effects here stay in memory.
#[test]
#[ignore = "requires captured incident inputs and the admitted SDK output"]
fn actual_three_current_publications_keep_original_source_and_product_identity() {
    let inputs = std::path::PathBuf::from(
        std::env::var("MATHESIS_CURRENT_PUBLICATION_INPUTS").expect("captured inputs"),
    );
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let stage = tmp.path().join("stage");
    let output = stage.join("output");
    collection::copy_tree(&inputs.join("output"), &output).unwrap();
    let template = std::path::PathBuf::from(
        std::env::var("MATHESIS_NATIVE_TEMPLATE").expect("admitted native template checkout"),
    );
    run(
        &[
            "git".into(),
            "clone".into(),
            "--shared".into(),
            template.to_string_lossy().into_owned(),
            stage.join("template").to_string_lossy().into_owned(),
        ],
        None,
    )
    .unwrap();
    let mapping = read(&inputs.join("mapping.json")).unwrap();
    let mut git = Git::default();
    let mut public = PublicationFetch::default();
    for (url, path) in object(&read(&inputs.join("urls.json")).unwrap()).unwrap() {
        public
            .0
            .insert(url.clone(), std::fs::read(inputs.join(s(path))).unwrap());
    }
    let mut details = BTreeMap::new();
    let works = read(&output.join("catalog/works.json")).unwrap();
    for (work, repo) in object(&mapping).unwrap() {
        let captured = inputs.join(work);
        let provenance = read(&captured.join("provenance.json")).unwrap();
        git.heads
            .insert(s(repo).into(), s(&provenance["old_commit"]).into());
        for (name, data) in files(&captured.join("old"), &[]).unwrap() {
            git.files.insert(format!("{}/{name}", s(repo)), data);
        }
        details.insert(work.clone(), read(&captured.join("detail.json")).unwrap());
        let incident = read(&captured.join("factory-row.json")).unwrap();
        let current = read(&output.join("papers").join(s(repo)).join("paper.json")).unwrap();
        assert_eq!(current["work"]["current_version"], incident["version"]);
        for kind in ["pdf", "source"] {
            assert_eq!(
                current["files"][kind]["sha256"],
                incident["files"][kind]["sha256"]
            );
        }
        // Reuse the production legacy source adapter and check the roundtrip.
        let legacy = tmp.path().join("legacy").join(s(repo));
        collection::legacy_projection(&output.join("papers").join(s(repo)), &legacy).unwrap();
        assert_eq!(
            std::fs::read(legacy.join("manuscript/original-source.archive")).unwrap(),
            std::fs::read(captured.join("source.archive")).unwrap()
        );
        assert_eq!(
            read(&legacy.join("paper.json")).unwrap()["work"],
            current["work"]
        );
    }
    publisher::material_downloads(
        &mapping,
        &arr(&works["works"])
            .iter()
            .map(|w| (s(&w["work"]).into(), w.clone()))
            .collect(),
        &stage.join("materials"),
        &json!({}),
        &source.join("materials"),
        &public,
    )
    .unwrap();
    assert!(!stage.join("materials").exists());
    let mut config = read(&inputs.join("plan.json")).unwrap()["config"].clone();
    let mut aliases = json!({});
    for work in object(&mapping).unwrap().keys() {
        if !config["repository_aliases"][work].is_null() {
            aliases[work] = config["repository_aliases"][work].clone();
        }
    }
    config["repository_aliases"] = aliases;
    config["book_works"] = json!(object(&mapping).unwrap().keys().collect::<Vec<_>>());
    for (name, value) in [
        ("publisher.json", config.clone()),
        ("repositories.json", mapping.clone()),
        ("publish.json", json!([])),
    ] {
        write(&source.join(name), &value).unwrap();
        git.files.insert(format!("catalog/{name}"), packed(&value));
    }
    write(&stage.join("plan.json"),&json!({"original_mapping":mapping,"mapping":mapping,"allow_list":[],"config":config,"new_works":[],"collection_works":[]})).unwrap();
    atomic(
        &stage.join("checklist.md"),
        b"Existing checklist, no new authoring",
    )
    .unwrap();
    let inventory = publisher::factory(
        &output,
        &mapping,
        &details,
        &object(&mapping).unwrap().keys().cloned().collect(),
    )
    .unwrap();
    assert!(arr(&inventory["entries"])
        .iter()
        .all(|r| r["historical_materials"]["version"] == 2
            && arr(&r["reading_languages"]).is_empty()));
    write(
        &stage.join("seal.json"),
        &publisher::seal_files(&stage).unwrap(),
    )
    .unwrap();
    // Public old state still fails: the current snapshots have not been deployed.
    assert_eq!(publisher::verify(&stage, &public).unwrap()["passed"], 0);
    let before = git.files.clone();
    publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap();
    let manifest = read(&template.join("template.d/mathesis.manifest.json")).unwrap();
    let mut runtime_paths: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    for (work, repo) in object(&mapping).unwrap() {
        let old_manifest = inputs
            .join(work)
            .join("old/template.d/mathesis.manifest.json");
        if old_manifest.is_file() {
            let old = read(&old_manifest).unwrap();
            runtime_paths.insert(
                s(repo).into(),
                object(&old["files"])
                    .unwrap()
                    .keys()
                    .chain(object(&manifest["files"]).unwrap().keys())
                    .cloned()
                    .chain([
                        "site.toml".into(),
                        "README.md".into(),
                        "template.d/mathesis.toml".into(),
                        "template.d/mathesis.manifest.json".into(),
                    ])
                    .collect(),
            );
            for (name, row) in object(&manifest["files"]).unwrap() {
                assert_eq!(
                    sha(&git.files[&format!("{}/{name}", s(repo))]),
                    row["sha256"]
                );
                assert_eq!(
                    git.modes
                        .get(&format!("{}/{name}", s(repo)))
                        .map(String::as_str)
                        .unwrap_or("100644"),
                    s(&row["mode"])
                );
            }
            for name in object(&old["files"]).unwrap().keys() {
                if manifest["files"][name].is_null() {
                    assert!(!git.files.contains_key(&format!("{}/{name}", s(repo))));
                }
            }
        }
    }
    for (path, data) in &before {
        if path.starts_with("catalog/")
            || path.ends_with(collection::MARKER)
            || path.ends_with("collection-history.json")
        {
            continue;
        }
        let (repo, name) = path.split_once('/').unwrap();
        if runtime_paths
            .get(repo)
            .is_some_and(|paths| paths.contains(name))
        {
            if name == "README.md" {
                assert_eq!(
                    collection::front_prefix(data).unwrap(),
                    collection::front_prefix(&git.files[path]).unwrap()
                );
            }
            continue;
        }
        assert_eq!(&git.files[path], data, "actual original changed: {path}");
    }
    // Reuse each actual legacy publishing contract to stage the new snapshot:
    // existing book history emission or the pending collection's site copy.
    for (work, repo) in object(&mapping).unwrap() {
        let rehearsal = tmp.path().join("staged").join(s(repo));
        for (path, data) in &git.files {
            if let Some(name) = path.strip_prefix(&format!("{}/", s(repo))) {
                put_file(
                    &rehearsal.join(name),
                    data,
                    git.modes.get(path).map(String::as_str).unwrap_or("100644"),
                )
                .unwrap();
            }
        }
        let rendered = tmp.path().join("published").join(s(repo));
        if rehearsal.join(".mathesis/book.json").is_file() {
            let args = content::paper_args_at(
                &rehearsal,
                &[
                    "history",
                    "--work",
                    work,
                    "--out",
                    rendered.to_str().unwrap(),
                ],
                Some(&template),
            )
            .unwrap();
            let operator = std::process::Command::new(&args[0])
                .args(&args[1..])
                .output()
                .unwrap();
            assert!(
                operator.status.success(),
                "{}",
                String::from_utf8_lossy(&operator.stderr)
            );
            assert!(
                serde_json::from_slice::<Value>(&operator.stdout)
                    .unwrap()
                    .as_object()
                    .unwrap()
                    .len()
                    > 3
            );
            // Exercise the actual generated Pages -> external tbook -> configured
            // argv -> identity-checked Rust site caller, using renderer manifest
            // and product bytes as data (no TeX/browser/film builds).
            // A manifest with the real selected book is sufficient for empty
            // optional media; identity and history remain strict in Rust.
            let selected = read(&rehearsal.join(".mathesis/book.json")).unwrap()["book"].clone();
            atomic(
                &rendered.join(format!("{}/index.html", s(&selected))),
                b"<!doctype html><html><body>Existing book landing</body></html>",
            )
            .unwrap();
            write(&rendered.join("manifest.json"), &json!({"schema":"trureturing-books.site.v1","site":{"repo":format!("mathesis-papers/{}",s(repo))},"books":[{"slug":selected,"editions":[],"files":[],"media":{"viz":[],"films":[]}}]})).unwrap();
            let post = std::process::Command::new("python3").args(["-B", "-c", "from pathlib import Path; from tbook import config,site; import sys; site.post_build(config.load_site(),Path(sys.argv[1]))"]).arg(&rendered).current_dir(&rehearsal).env("PYTHONPATH",rehearsal.join("tools")).env("TBOOK_ROOT",&rehearsal).output().unwrap();
            assert!(
                post.status.success(),
                "{}",
                String::from_utf8_lossy(&post.stderr)
            );
            assert!(rendered.join("mathesis-materials.json").is_file());
            assert!(!rehearsal
                .join("docs/layer-mathesis/scripts/site.py")
                .exists());
            let wrong_runtime = std::process::Command::new("bash")
                .arg(rehearsal.join("docs/layer-mathesis/mathesis"))
                .arg("runtime-identity")
                .env("MATHESIS_LAYER_BIN", "/usr/bin/true")
                .env("MATHESIS_LAYER_NO_BUILD", "1")
                .output()
                .unwrap();
            assert!(!wrong_runtime.status.success());
            assert!(String::from_utf8_lossy(&wrong_runtime.stderr)
                .contains("does not match installed Rust sources"));
        } else {
            collection::copy_tree(&rehearsal.join("site"), &rendered).unwrap();
        }
        let version = read(&inputs.join(work).join("factory-row.json")).unwrap()["version"].clone();
        for name in ["paper.json", "paper.pdf", "source.archive"] {
            let path = format!("versions/v{version}/publication/{name}");
            assert_eq!(
                std::fs::read(rendered.join(&path)).unwrap(),
                git.files[&format!("{}/{path}", s(repo))]
            );
        }
    }
    for row in arr(&inventory["entries"]) {
        let repo = s(&mapping[s(&row["work"])]);
        for name in ["paper.json", "paper.pdf", "source.archive"] {
            let path = format!("{}{name}", s(&row["manuscript_path"]));
            let data = git.files[&format!("{repo}/{path}")].clone();
            public.0.insert(
                format!("https://raw.githubusercontent.com/mathesis-papers/{repo}/main/{path}"),
                data.clone(),
            );
            public
                .0
                .insert(format!("{}{path}", s(&row["site_url"])), data);
        }
    }
    let verified = publisher::verify(&stage, &public).unwrap();
    assert_eq!(verified["passed"], 3, "{verified}");
    let stable = git.files.clone();
    publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap();
    assert_eq!(git.files, stable);
    // Reconcile genuine legacy customizations with their correct owner, without
    // publishing partial migration output or rewriting the original bytes.
    let incident_repo = "aks2610-twin-free-theta-separation";
    for case in [
        "custom_hook",
        "edited_legacy_runtime",
        "edited_legacy_mode",
        "unknown_layer_file",
        "custom_layer_claim",
        "custom_layer_comment",
        "missing_managed_file",
        "custom_workflow",
    ] {
        let mut original = Git::default();
        for (name, data) in files(&inputs.join(incident_repo).join("old"), &[]).unwrap() {
            original
                .files
                .insert(format!("{incident_repo}/{name}"), data);
        }
        let path = |name: &str| format!("{incident_repo}/{name}");
        match case {
            "custom_hook" => {
                let text = String::from_utf8(original.files[&path("site.toml")].clone()).unwrap();
                let custom = regex::Regex::new(r"(?m)^post_build = .*\n")
                    .unwrap()
                    .replace(&text, "post_build = [\"python3\", \"custom-hook.py\"]\n");
                original
                    .files
                    .insert(path("site.toml"), custom.as_bytes().to_vec());
            }
            "edited_legacy_runtime" => original
                .files
                .get_mut(&path("docs/layer-mathesis/scripts/site.py"))
                .unwrap()
                .extend_from_slice(b"\n# original human edit\n"),
            "edited_legacy_mode" => {
                original
                    .modes
                    .insert(path("docs/layer-mathesis/scripts/site.py"), "100755".into());
            }
            "unknown_layer_file" => {
                original.files.insert(
                    path("docs/layer-mathesis/local-policy.py"),
                    b"print('custom owner policy')".to_vec(),
                );
            }
            "custom_layer_claim" => original
                .files
                .get_mut(&path("template.d/mathesis.toml"))
                .unwrap()
                .extend_from_slice(b"\nowned = [\"docs/layer-mathesis/scripts/site.py\"]\n"),
            "custom_layer_comment" => original
                .files
                .get_mut(&path("template.d/mathesis.toml"))
                .unwrap()
                .extend_from_slice(b"\n# preserve this owner's integration note\n"),
            "missing_managed_file" => {
                original
                    .files
                    .remove(&path("docs/layer-mathesis/site-hook.json"));
            }
            "custom_workflow" => {
                original.files.insert(
                    path(".github/workflows/custom.yml"),
                    b"run: python3 docs/layer-mathesis/scripts/paper.py check\n".to_vec(),
                );
            }
            _ => unreachable!(),
        }
        let saved = original.files.clone();
        let saved_modes = original.modes.clone();
        let remote = original.state(incident_repo).unwrap();
        let result = mathesis_catalog_control::book_runtime::plan(
            &mut original,
            incident_repo,
            &remote,
            &template,
            &BTreeMap::new(),
        );
        assert!(result.is_err(), "customization accepted: {case}");
        assert_eq!(original.files, saved, "customization discarded: {case}");
        assert_eq!(original.modes, saved_modes, "custom mode discarded: {case}");
        assert!(original.calls.is_empty());
        println!(
            "native book failure closed: {case}: {}",
            result.err().unwrap().to_string().lines().next().unwrap()
        );
    }
    // A same-version book with a modified launcher is data for the ownership
    // check. Only the admitted template's launcher may run during planning.
    let launcher = format!("{incident_repo}/docs/layer-mathesis/mathesis");
    let saved_launcher = git.files[&launcher].clone();
    git.files
        .insert(launcher.clone(), b"#!/usr/bin/env bash\nexit 97\n".to_vec());
    let remote = git.state(incident_repo).unwrap();
    let error = mathesis_catalog_control::book_runtime::plan(
        &mut git,
        incident_repo,
        &remote,
        &template,
        &BTreeMap::new(),
    )
    .err()
    .unwrap();
    assert!(
        error
            .to_string()
            .contains("installed native file differs: docs/layer-mathesis/mathesis"),
        "{error}"
    );
    git.files.insert(launcher, saved_launcher);
    let site_path = format!("{incident_repo}/site.toml");
    let saved_site = git.files[&site_path].clone();
    let text = String::from_utf8(saved_site.clone()).unwrap();
    let custom = regex::Regex::new(r"(?m)^post_build = .*\n")
        .unwrap()
        .replace(&text, "post_build = [\"custom-book-owner\"]\n");
    git.files
        .insert(site_path.clone(), custom.as_bytes().to_vec());
    let unchanged = git.files.clone();
    let calls = git.calls.len();
    assert!(publisher::apply(&mut git, &source, &stage, &mut json!({})).is_err());
    assert_eq!(
        git.files, unchanged,
        "custom hook triggered partial publication"
    );
    assert!(
        git.calls[calls..]
            .iter()
            .all(|(method, _, _)| method == "GET"),
        "custom hook triggered a remote mutation"
    );
    git.files.insert(site_path, saved_site);
    println!("Actual aks/hexagon native layer + pending Okada source/factory/apply/readback replays passed: v3/v5/v3 snapshots exact; original source, book, request, receipt and product bytes retained; old v2 material identities stay historical. Generated tbook site hooks and native operator history ran with matching runtime identity; no legacy Mathesis Python runtime. Applied/deployed snapshots exist only in the in-memory test transport; external writes=0.");
}

#[test]
fn book_runtime_requires_ownership_and_preserves_unrelated_collection_hooks() {
    let mut git = Git::default();
    let remote = git.state("pending").unwrap();
    let unrelated = Path::new("/no-template-needed-for-plain-collections");
    assert!(mathesis_catalog_control::book_runtime::plan(
        &mut git,
        "pending",
        &remote,
        unrelated,
        &BTreeMap::new()
    )
    .unwrap()
    .files
    .is_empty());
    git.files.insert(
        "pending/site.toml".into(),
        b"[site]\npost_build = ['custom-site-owner']\n".to_vec(),
    );
    let remote = git.state("pending").unwrap();
    assert!(mathesis_catalog_control::book_runtime::plan(
        &mut git,
        "pending",
        &remote,
        unrelated,
        &BTreeMap::new()
    )
    .unwrap()
    .files
    .is_empty());
    git.files.insert(
        "pending/site.toml".into(),
        b"[site]\npost_build = ['python3','docs/layer-mathesis/scripts/site.py']\n".to_vec(),
    );
    let before = git.files.clone();
    let remote = git.state("pending").unwrap();
    let error = mathesis_catalog_control::book_runtime::plan(
        &mut git,
        "pending",
        &remote,
        unrelated,
        &BTreeMap::new(),
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("orphan Mathesis site hook"));
    assert_eq!(git.files, before);
    assert!(git.calls.is_empty());
    let config: Value = serde_json::from_str(include_str!("../publisher.json")).unwrap();
    let mappings: Value = serde_json::from_str(include_str!("../repositories.json")).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for w in arr(&config["book_works"]) {
        assert!(seen.insert(s(w)));
        assert!(
            mappings[s(w)].is_string(),
            "configured book has no repository: {w}"
        );
    }
}

#[test]
#[ignore = "requires captured aks/hexagon inputs and admitted native template; permits one cold runtime build"]
fn actual_native_runtime_reused_across_consumers_and_retry() {
    let inputs =
        std::path::PathBuf::from(std::env::var("MATHESIS_CURRENT_PUBLICATION_INPUTS").unwrap());
    let tmp = tempfile::tempdir().unwrap();
    let template = tmp.path().join("template");
    run(
        &[
            "git".into(),
            "clone".into(),
            "--shared".into(),
            std::env::var("MATHESIS_NATIVE_TEMPLATE").unwrap(),
            template.to_string_lossy().into_owned(),
        ],
        None,
    )
    .unwrap();
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap(),
        "d4dbffed13e867a6e67e938689ee159f477b47c8"
    );
    let mut git = Git::default();
    let books = [
        "aks2610-twin-free-theta-separation",
        "hexagon-perp-line-counterexamples",
    ];
    for book in books {
        for (name, bytes) in files(&inputs.join(book).join("old"), &[]).unwrap() {
            git.files.insert(format!("{book}/{name}"), bytes);
        }
    }
    let original = git.files.clone();
    for round in ["first-use", "same-version-retry"] {
        // Same lifetime as publisher::apply: a new selection on retry, shared
        // by distinct consumers, with fresh projections/checks on every plan.
        let mut runtime = mathesis_catalog_control::book_runtime::Runtime::default();
        let start = std::time::Instant::now();
        let stable = git.files.clone();
        for book in books {
            let remote = git.state(book).unwrap();
            let update = mathesis_catalog_control::book_runtime::plan_with_runtime(
                &mut git,
                book,
                &remote,
                &template,
                &BTreeMap::new(),
                &mut runtime,
            )
            .unwrap();
            git.sync(
                book,
                &update.files,
                &|n| update.managed.contains(n),
                "local native reuse replay",
                Some(remote),
                &update.modes,
            )
            .unwrap();
            for (path, bytes) in &stable {
                if let Some(name) = path.strip_prefix(&format!("{book}/")) {
                    if !update.managed.contains(name) {
                        assert_eq!(&git.files[path], bytes, "original changed: {path}");
                    }
                }
            }
            assert_eq!(
                collection::front_prefix(&original[&format!("{book}/README.md")]).unwrap(),
                collection::front_prefix(&git.files[&format!("{book}/README.md")]).unwrap()
            );
        }
        if round == "same-version-retry" {
            assert_eq!(git.files, stable, "retry changed original/native bytes");
        }
        println!(
            "actual native reuse {round}: consumers=2 elapsed_ms={} external_writes=0",
            start.elapsed().as_millis()
        );
    }
    if std::env::var_os("MATHESIS_LAYER_BIN")
        .filter(|p| !p.is_empty())
        .is_none()
    {
        let cache = template.join(".cache/mathesis-layer");
        let entries = std::fs::read_dir(&cache)
            .unwrap()
            .collect::<std::io::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(entries.len(), 1, "multiple runtime identities were built");
        let identity = entries[0].file_name().into_string().unwrap();
        let binary = entries[0].path().join("target/release/mathesis-layer");
        assert_eq!(
            cmd(&[binary.to_str().unwrap(), "runtime-identity"], None).unwrap(),
            identity
        );
        println!(
            "actual reused source_identity={identity} executable_sha256={}",
            sha(&std::fs::read(binary).unwrap())
        );
    }
    assert!(git.calls.is_empty());
}

#[test]
#[ignore = "requires captured 0.5.0 Chen book and admitted native template/runtime"]
fn actual_v050_book_uses_existing_v060_and_native_migrations_without_content_rewrite() {
    let original = std::path::PathBuf::from(
        std::env::var("MATHESIS_V050_BOOK")
            .expect("captured Chen repository at eb60a9fadf7b683db08319f342748b1693994c05"),
    );
    let template = std::path::PathBuf::from(std::env::var("MATHESIS_NATIVE_TEMPLATE").unwrap());
    let repo = "10.5281-zenodo.23957559";
    let mut git = Git::default();
    git.heads.insert(
        repo.into(),
        "eb60a9fadf7b683db08319f342748b1693994c05".into(),
    );
    for (name, data) in files(&original, &[]).unwrap() {
        git.modes.insert(
            format!("{repo}/{name}"),
            mode(&original.join(&name)).unwrap(),
        );
        git.files.insert(format!("{repo}/{name}"), data);
    }
    let remote = git.state(repo).unwrap();
    let before = git.files.clone();
    let updated = mathesis_catalog_control::book_runtime::plan(
        &mut git,
        repo,
        &remote,
        &template,
        &BTreeMap::new(),
    )
    .unwrap();
    let mut allowed = updated.managed.clone();
    allowed.extend(updated.files.keys().cloned());
    git.sync(
        repo,
        &updated.files,
        &|n| updated.managed.contains(n),
        "local-only native layer rehearsal",
        Some(remote),
        &updated.modes,
    )
    .unwrap();
    for (path, bytes) in &before {
        if !allowed.contains(path.strip_prefix(&format!("{repo}/")).unwrap()) {
            assert_eq!(
                &git.files[path], bytes,
                "original Chen bytes changed: {path}"
            );
        }
    }
    assert_eq!(
        collection::front_prefix(&before[&format!("{repo}/README.md")]).unwrap(),
        collection::front_prefix(&git.files[&format!("{repo}/README.md")]).unwrap()
    );
    assert_eq!(
        git.files
            [&format!("{repo}/books/chen-chen-step-m-eulerian-parity-positivity/films/.gitkeep")],
        b""
    );
    let remote = git.state(repo).unwrap();
    let retry = mathesis_catalog_control::book_runtime::plan(
        &mut git,
        repo,
        &remote,
        &template,
        &BTreeMap::new(),
    )
    .unwrap();
    let stable = git.files.clone();
    git.sync(
        repo,
        &retry.files,
        &|n| retry.managed.contains(n),
        "native retry",
        Some(remote),
        &retry.modes,
    )
    .unwrap();
    assert_eq!(git.files, stable);
    println!("Actual Chen 0.5.0 -> 0.8.0 passed: existing v0.6.0 adds empty films/.gitkeep; frozen/content/history/pin/credit bytes unchanged; native retry stable; external writes=0.");
}

/// Exact public source trees are inputs; every API mutation stays in memory.
/// The admitted template donor is reused, without a new checkout or media build.
#[test]
#[ignore = "requires the five exact current public trees and candidate native runtime"]
fn actual_registration_class_survives_two_ordinary_publisher_passes() {
    let inputs = std::path::PathBuf::from(std::env::var("MATHESIS_REGISTRATION_INPUTS").unwrap());
    let template = std::path::PathBuf::from(std::env::var("MATHESIS_NATIVE_TEMPLATE").unwrap());
    let controls = Path::new(env!("CARGO_MANIFEST_DIR"));
    let admitted = read(&controls.join("publisher.json")).unwrap();
    let admitted_mapping = read(&controls.join("repositories.json")).unwrap();
    let pin = s(&admitted["template_commit"]);
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap(),
        pin
    );
    let cases = [
        (
            "a320",
            "a320043-square-values-refutation",
            "359bdd4dce56600bc6b17c4f1f3554589a2dcee7",
        ),
        (
            "chen",
            "10.5281-zenodo.23957559",
            "115b3ed1444597bec895ffc3c5930b8f5c00d156",
        ),
        (
            "renamed",
            "10.5281-zenodo.23919065",
            "e004e025f955a8b2814181cdafdcb37546cc89bb",
        ),
        (
            "direct",
            "abbott-2019-sequential-weak-pointer-bound",
            "1092f28846d10a0e1f4cdf238d7faec3f80e31f6",
        ),
        (
            "unbadged",
            "aks2610-twin-free-theta-separation",
            "4db7f57270490d59d8399d0711bb2df09fae1e65",
        ),
    ];
    let registrations: Value =
        serde_json::from_str(include_str!("fixtures/registrations/current-class.json")).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let stage = tmp.path().join("stage");
    let output = stage.join("output");
    std::fs::create_dir_all(&stage).unwrap();
    std::os::unix::fs::symlink(&template, stage.join("template")).unwrap();
    let mut git = Git::default();
    git.pages = object(&registrations["pages"])
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut mapping = json!({});
    let mut aliases = json!({});
    let mut works = vec![];
    for (label, repo, commit) in cases {
        let captured = inputs.join(label);
        let provenance = read(&inputs.join(format!("{label}.json"))).unwrap();
        assert_eq!(provenance["repository"], format!("mathesis-papers/{repo}"));
        assert_eq!(provenance["commit"], commit);
        let paper = read(&captured.join("paper.json")).unwrap();
        let work = s(&paper["work"]["work"]);
        assert_eq!(admitted_mapping[work], repo);
        assert!(arr(&admitted["book_works"]).contains(&json!(work)));
        mapping[work] = json!(repo);
        if !admitted["repository_aliases"][work].is_null() {
            assert!(
                paper["work"]["repository_name"] == repo
                    || arr(&admitted["repository_aliases"][work])
                        .contains(&paper["work"]["repository_name"])
            );
            aliases[work] = admitted["repository_aliases"][work].clone();
        }
        git.heads.insert(repo.into(), commit.into());
        for (name, bytes) in files(&captured, &[]).unwrap() {
            git.modes.insert(
                format!("{repo}/{name}"),
                mode(&captured.join(&name)).unwrap(),
            );
            git.files.insert(format!("{repo}/{name}"), bytes);
        }
        let installed: toml::Value = toml::from_str(
            &std::fs::read_to_string(captured.join("template.d/mathesis.toml")).unwrap(),
        )
        .unwrap();
        assert_eq!(installed["template"]["version"].as_str(), Some("0.8.0"));
        // This native baseline retains a v2 book while its current manuscript
        // is already published at v3. Reuse that frozen projection unchanged.
        let publication_version = if label == "unbadged" {
            json!(3)
        } else {
            paper["work"]["current_version"].clone()
        };
        let publication = captured.join(format!("versions/v{publication_version}/publication"));
        let current = read(&publication.join("paper.json")).unwrap();
        assert_eq!(current["work"]["repository_name"], repo);
        works.push(current["work"].clone());
        for name in ["paper.json", "paper.pdf", "source.archive"] {
            atomic(
                &output.join("papers").join(repo).join(name),
                &std::fs::read(publication.join(name)).unwrap(),
            )
            .unwrap();
        }
    }
    let config = json!({"template_commit":pin,"book_works":works.iter().map(|w|w["work"].clone()).collect::<Vec<_>>(),"repository_aliases":aliases});
    for (name, value) in [
        ("publisher.json", config.clone()),
        ("repositories.json", mapping.clone()),
        ("publish.json", json!([])),
    ] {
        write(&source.join(name), &value).unwrap();
        git.files.insert(format!("catalog/{name}"), packed(&value));
    }
    write(&stage.join("plan.json"), &json!({"original_mapping":mapping,"mapping":mapping,"allow_list":[],"config":config,"new_works":[],"collection_works":[]})).unwrap();
    write(&output.join("catalog/repositories.json"), &mapping).unwrap();
    write(&output.join("catalog/works.json"), &json!({"works":works})).unwrap();
    atomic(&output.join("site/CNAME"), b"papers.trureturing.org\n").unwrap();
    atomic(&output.join("profile/README.md"), b"local replay profile").unwrap();
    atomic(&stage.join("checklist.md"), b"existing checklist").unwrap();
    write(
        &output.join("formalization/snapshot.json"),
        &json!({"schema":"mathesis.formalization-repository.v1"}),
    )
    .unwrap();
    write(
        &output.join("formalization/.mathesis/generated.json"),
        &json!({}),
    )
    .unwrap();
    write(
        &stage.join("seal.json"),
        &publisher::seal_files(&stage).unwrap(),
    )
    .unwrap();
    let before = git.files.clone();
    publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap();
    let current = read(&template.join("template.d/mathesis.manifest.json")).unwrap();
    for (label, repo, _) in cases {
        let captured = inputs.join(label);
        let old = read(&captured.join("template.d/mathesis.manifest.json")).unwrap();
        let allowed: std::collections::BTreeSet<_> = object(&old["files"])
            .unwrap()
            .keys()
            .chain(object(&current["files"]).unwrap().keys())
            .map(String::as_str)
            .chain([
                "site.toml",
                "README.md",
                "template.d/mathesis.toml",
                "template.d/mathesis.manifest.json",
            ])
            .collect();
        for (path, bytes) in &before {
            if let Some(name) = path.strip_prefix(&format!("{repo}/")) {
                if !allowed.contains(name) {
                    assert_eq!(
                        &git.files[path], bytes,
                        "original source/credit/history changed: {path}"
                    );
                }
            }
        }
        assert_eq!(
            collection::front_prefix(&before[&format!("{repo}/README.md")]).unwrap(),
            collection::front_prefix(&git.files[&format!("{repo}/README.md")]).unwrap()
        );
        for (name, row) in object(&current["files"]).unwrap() {
            assert_eq!(sha(&git.files[&format!("{repo}/{name}")]), row["sha256"]);
            assert_eq!(git.modes[&format!("{repo}/{name}")], row["mode"]);
        }
        let root = tmp.path().join("consumers").join(label);
        for (path, bytes) in &git.files {
            if let Some(name) = path.strip_prefix(&format!("{repo}/")) {
                put_file(
                    &root.join(name),
                    bytes,
                    &git.modes.get(path).cloned().unwrap_or("100644".into()),
                )
                .unwrap();
            }
        }
        let site: toml::Value =
            toml::from_str(&std::fs::read_to_string(root.join("site.toml")).unwrap()).unwrap();
        let expected_registration =
            s(&read(&inputs.join(format!("{label}.json"))).unwrap()["registration"][0]).to_owned();
        assert_eq!(
            site["site"]["repo"].as_str(),
            Some(expected_registration.as_str())
        );
        // Invoke the actual external registration checker independently for each
        // edition. Only its GET transport is replaced with exact captured docs.
        let checker = r#"import json, sys
from tbook import config, model, requests
fixture = json.load(open(sys.argv[1]))
requests._api = lambda p: fixture['pages']['/repos/the-omega-institute/trureturing-requests' + p]
site = config.load_site()
editions = [ed for book in config.load_books() for ed in model.load_book_models(book).values()]
for lang in ['en', 'zh']:
    selected = [ed for ed in editions if ed.lang == lang]
    issues = requests.check(selected, site)
    assert not issues, [i.message for i in issues]
    print(lang, 'actual tbook registrations:', sum(1 for _ in requests.entries(selected)))
"#;
        let checked = std::process::Command::new("python3")
            .args(["-c", checker])
            .arg(controls.join("tests/fixtures/registrations/current-class.json"))
            .env("PYTHONPATH", template.join("tools"))
            .env("TBOOK_ROOT", &root)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env_remove("TBOOK_REPO")
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            checked.status.success(),
            "{}",
            String::from_utf8_lossy(&checked.stderr)
        );
        print!("{}", String::from_utf8_lossy(&checked.stdout));
        let paper = read(&root.join("paper.json")).unwrap();
        let book = read(&root.join(".mathesis/book.json")).unwrap();
        let slug = s(&book["book"]);
        let out = tmp.path().join("sites").join(label);
        write(&out.join("manifest.json"), &json!({"schema":"trureturing-books.site.v1","site":{"repo":expected_registration},"books":[{"slug":slug,"editions":[{"lang":"zh","html":format!("{slug}/zh/")},{"lang":"en","html":format!("{slug}/en/")}],"files":[],"media":{"viz":[],"films":[]}}]})).unwrap();
        for path in [
            format!("{slug}/index.html"),
            format!("{slug}/zh/index.html"),
            format!("{slug}/en/index.html"),
        ] {
            atomic(
                &out.join(path),
                b"Existing book output interface; no rendering in this replay",
            )
            .unwrap();
        }
        let check = || {
            cmd(
                &[
                    "bash",
                    root.join("docs/layer-mathesis/mathesis").to_str().unwrap(),
                    "--root",
                    root.to_str().unwrap(),
                    "site",
                    "--strict",
                    "--out",
                    out.to_str().unwrap(),
                ],
                Some(&root),
            )
        };
        check().unwrap();
        check().unwrap();
        let materials = read(&out.join("mathesis-materials.json")).unwrap();
        assert_eq!(
            materials["repository_url"],
            format!("https://github.com/mathesis-papers/{repo}")
        );
        assert_eq!(
            materials["site_url"],
            format!("https://papers.trureturing.org/{repo}/")
        );
        assert_eq!(materials["work"], paper["work"]["work"]);
        assert_eq!(materials["version"], paper["work"]["current_version"]);
        assert_eq!(materials["doi"], paper["work"]["doi"]);
        let history = read(&root.join(".mathesis/collection-history.json")).unwrap();
        for (name, expected) in object(&history["sha256"]).unwrap() {
            assert_eq!(sha(&std::fs::read(out.join(name)).unwrap()), *expected);
        }
        assert_eq!(
            std::fs::read(out.join("paper.pdf")).unwrap(),
            before[&format!("{repo}/paper.pdf")]
        );
        if label == "chen" {
            assert_eq!(paper["files"]["source"]["path"], "manuscript/");
            assert!(paper["files"]["source"]["original_path"].is_null());
            assert!(!out.join("source.archive").exists());
            assert_eq!(
                paper["files"]["source"]["sha256"],
                "f84d29a7bc1570d7d681c23cd28833eb7f96acc428627fc4affd04629f158638"
            );
            assert_eq!(
                sha(&std::fs::read(out.join("paper.pdf")).unwrap()),
                "332a6641a91997beec7ab6360a0779fbce5133d7dcc8517bbce4490154b79aff"
            );
        }
        if label != "unbadged" {
            let alias = root.join(format!(
                "versions/v{}/publication/paper.json",
                paper["work"]["current_version"]
            ));
            let original = std::fs::read(&alias).unwrap();
            atomic(&alias, &[original.as_slice(), b" "].concat()).unwrap();
            assert!(check().is_err(), "unhashed publication alias accepted");
            atomic(&alias, &original).unwrap();
            check().unwrap();
        }
        println!("actual native consumer {label}: repo={repo}; native 0.8.0 -> 0.8.0 at {pin}; canonical materials; all frozen/source/history/pin/credit bytes unchanged; native site repeatable; no rendering or external mutation");
    }
    let stable = git.files.clone();
    publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap();
    assert_eq!(
        git.files, stable,
        "ordinary publisher retry changed installed bytes"
    );
    // Identity gaps are read-only failures before any configuration rewrite.
    let chen_repo = "10.5281-zenodo.23957559";
    let mapping_path = format!("{chen_repo}/.mathesis/book.json");
    let original_mapping = git.files[&mapping_path].clone();
    for field in ["work", "version"] {
        let mut mapping: Value = serde_json::from_slice(&original_mapping).unwrap();
        mapping[field] = if field == "work" {
            json!("foreign-work")
        } else {
            json!(999)
        };
        git.files.insert(mapping_path.clone(), packed(&mapping));
        let remote = git.state(chen_repo).unwrap();
        let saved = [
            "paper.json",
            ".mathesis/generated.json",
            "site.toml",
            "README.md",
        ]
        .map(|n| (n.to_owned(), git.files[&format!("{chen_repo}/{n}")].clone()))
        .into_iter()
        .collect();
        let unchanged = git.files.clone();
        assert!(mathesis_catalog_control::registration::relocate(
            &mut git,
            chen_repo,
            &remote,
            &template,
            &saved,
            "chen-chen-step-m-eulerian-parity-positivity",
            mathesis_catalog_control::registration::AliasNavigation {
                aliases: &[json!("chen-chen-step-m-eulerian-parity-positivity")],
                provider_id: None,
                lookup: &mut |_| panic!("legacy pair needs no extra alias navigation"),
            },
        )
        .is_err());
        assert_eq!(git.files, unchanged);
    }
    git.files.insert(mapping_path, original_mapping);
    // A customized installed file remains an ordinary updater conflict.
    let repo = cases[0].1;
    git.files
        .get_mut(&format!("{repo}/docs/layer-mathesis/native/src/paper.rs"))
        .unwrap()
        .push(b' ');
    let customized = git.files.clone();
    assert!(publisher::apply(&mut git, &source, &stage, &mut json!({})).is_err());
    assert_eq!(
        git.files, customized,
        "failed ownership preview changed book bytes"
    );
    assert!(git
        .calls
        .iter()
        .all(|(method, path, _)| !path.contains("trureturing-requests") || method == "GET"));
    println!("ordinary native publisher replay: consumers=5; retries stable; foreign work/version and custom managed edit rejected; original canonical request queue untouched; external writes=0");
}

#[test]
fn ordinary_apply_refreshes_owned_book_guides_without_scientific_revision() {
    use std::io::Read;
    let mut bytes = vec![];
    flate2::read::GzDecoder::new(include_bytes!("fixtures/owned-guidance.json.gz").as_slice())
        .read_to_end(&mut bytes)
        .unwrap();
    let fixture: Value = serde_json::from_slice(&bytes).unwrap();
    let row = &fixture["hanna"];
    let repo = "hanna-a381355";
    let mut git = Git::default();
    for (n, b) in object(&row["files"]).unwrap() {
        // Runtime migration has its own native tests. This caller fixture
        // retains the real authored/scientific tree without layer machinery.
        if n.starts_with(".github/workflows/layer-mathesis-") {
            continue;
        }
        git.files
            .insert(format!("{repo}/{n}"), unb64(s(b)).unwrap());
    }
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    let stage = tmp.path().join("stage");
    let output = stage.join("output");
    let projection = output.join("papers").join(repo);
    for n in ["paper.json", "paper.pdf", "source.archive"] {
        atomic(
            &projection.join(n),
            &git.files[&format!("{repo}/versions/v2/publication/{n}")],
        )
        .unwrap();
    }
    atomic(
        &projection.join("README.md"),
        format!(
            "# Current metadata ignored\n{}",
            mathesis_catalog_control::guidance::SECTION
        )
        .as_bytes(),
    )
    .unwrap();
    atomic(
        &projection.join("CONTRIBUTING.md"),
        mathesis_catalog_control::guidance::CONTRIBUTING,
    )
    .unwrap();
    let hashes: Value = ["README.md", "CONTRIBUTING.md"]
        .iter()
        .map(|n| {
            (
                n.to_string(),
                json!(sha(&std::fs::read(projection.join(n)).unwrap())),
            )
        })
        .collect();
    write(
        &projection.join(".mathesis/generated.json"),
        &json!({"generated_paths":["README.md","CONTRIBUTING.md"],"sha256":hashes}),
    )
    .unwrap();
    let mapping = json!({repo:repo});
    let config = json!({"book_works":[repo],"repository_aliases":{}});
    for (n, v) in [
        ("publisher.json", config.clone()),
        ("repositories.json", mapping.clone()),
        ("publish.json", json!([])),
    ] {
        write(&source.join(n), &v).unwrap();
        git.files.insert(format!("catalog/{n}"), packed(&v));
    }
    write(&stage.join("plan.json"),&json!({"original_mapping":mapping,"mapping":mapping,"allow_list":[],"config":config,"new_works":[],"collection_works":[]})).unwrap();
    write(&output.join("catalog/repositories.json"), &mapping).unwrap();
    atomic(&output.join("site/CNAME"), b"papers.trureturing.org\n").unwrap();
    atomic(&output.join("profile/README.md"), b"profile").unwrap();
    atomic(&stage.join("checklist.md"), b"checklist").unwrap();
    write(
        &output.join("formalization/snapshot.json"),
        &json!({"schema":"mathesis.formalization-repository.v1"}),
    )
    .unwrap();
    write(
        &output.join("formalization/.mathesis/generated.json"),
        &json!({}),
    )
    .unwrap();
    write(
        &stage.join("seal.json"),
        &publisher::seal_files(&stage).unwrap(),
    )
    .unwrap();
    let before = git.files.clone();
    let mut receipts = json!({});
    publisher::apply(&mut git, &source, &stage, &mut receipts).unwrap();
    assert_eq!(
        git.files[&format!("{repo}/CONTRIBUTING.md")],
        mathesis_catalog_control::guidance::CONTRIBUTING
    );
    for (path, data) in &before {
        if let Some(n) = path.strip_prefix(&format!("{repo}/")) {
            if ![
                "README.md",
                "CONTRIBUTING.md",
                ".mathesis/generated.json",
                ".mathesis/collection-history.json",
            ]
            .contains(&n)
            {
                assert_eq!(&git.files[path], data, "{n}");
            }
        }
    }
    assert!(receipts[repo]["after"].is_string());
    let stable = git.files.clone();
    publisher::apply(&mut git, &source, &stage, &mut json!({})).unwrap();
    assert_eq!(git.files, stable);
}
