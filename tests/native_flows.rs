use mathesis_catalog_control::{
    collection,
    common::*,
    content, curation, doi,
    github::{Api, Ledger, State},
    hosted, pages,
    provider::{self, Provider},
    publisher,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
struct Git {
    files: BTreeMap<String, Vec<u8>>,
    heads: BTreeMap<String, String>,
    calls: Vec<(String, String, Option<Value>)>,
    counter: u64,
}
impl Git {
    fn head(&self, repo: &str) -> String {
        self.heads.get(repo).cloned().unwrap_or("a".repeat(40))
    }
}
impl Api for Git {
    fn call(&mut self, m: &str, p: &str, b: Option<&Value>, _: bool) -> Result<Option<Value>> {
        self.calls.push((m.into(), p.into(), b.cloned()));
        Ok(Some(json!({"sha":"b".repeat(40)})))
    }
    fn repo(&mut self, n: &str, _: bool) -> Result<Option<Value>> {
        Ok(Some(
            json!({"private":n=="production-state","default_branch":"main"}),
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
                            json!({"path":p,"sha":blob_sha(data),"mode":"100644","type":"blob"}),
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
        _: &BTreeMap<String, String>,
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
    )
    .unwrap();
    let actual = ledger.get(&"a".repeat(64)).unwrap().unwrap();
    assert_eq!(actual["phase"], "sources_ready");
    assert_eq!(actual["output_digest"], sha(&bytes));
    assert_eq!(actual["waiting_stage"], "saved_source_readback");
    assert!(cma.requests.is_empty());
    assert_eq!(ledger.get_bytes(&path).unwrap().unwrap(), bytes);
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
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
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
