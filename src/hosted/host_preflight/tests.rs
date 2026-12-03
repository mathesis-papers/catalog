use super::*;
use crate::github::State;
use std::io::Write;

struct Fixture {
    state: Value,
    config: Value,
    intent: Value,
    handoff: Vec<u8>,
    pack: Vec<u8>,
}

fn fixture() -> Fixture {
    let source = b"Original authored source, never regenerated.";
    let compressed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut archive = tar::Builder::new(compressed);
    let mut header = tar::Header::new_gnu();
    header.set_size(source.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    archive
        .append_data(&mut header, "book/note.md", source.as_slice())
        .unwrap();
    let pack = archive.into_inner().unwrap().finish().unwrap();
    let mut state = json!({"schema":"mathesis.cma-content.v1","key":"a".repeat(64),
        "phase":"needs_attention","blocked_stage":"source_restore","waiting_stage":"source_restore",
        "identity":{"paper":{"id":"original","repository":"mathesis-papers/original","version":3}},
        "source_archive_sha256":sha(&pack),"publication_base":"b".repeat(40),
        "agent_id":"original-agent","idempotency_key":"original-provider-key","request_serialized":"original opaque wire bytes",
        "last_error":{"reason":"citation immutable history differs","observed_at":"2026-12-03T02:24:49.171327Z"},
        "credit":{"keep":"original"}});
    let handoff = packed(
        &json!({"schema":"mathesis.cma-content-handoff.v1","identity":state["identity"],
        "archive_sha256":sha(&pack),"inventory":{"book/note.md":{"sha256":sha(source),"mode":"100644"}}}),
    );
    let image = format!("ghcr.io/example/renderer@sha256:{}", "c".repeat(64));
    let inputs: BTreeMap<_, _> = [
        "requirements.txt",
        "package.json",
        "package-lock.json",
        "theme/film/requirements.txt",
        "theme/film/setup.sh",
        "tools/fetch-fonts.sh",
        "theme/typst/fonts.sha256",
        "tools/install-tectonic.sh",
    ]
    .into_iter()
    .map(|name| (name, "d".repeat(64)))
    .collect();
    let stage = json!({"schema":"mathesis.saved-source-publisher-stage.v1","key":state["key"],"identity":state["identity"],
        "source_archive_sha256":sha(&pack),"source_revision":state["publication_base"],
        "template_commit":"e".repeat(40),"production_template_commit":"f".repeat(40),"template_manifest_sha256":"1".repeat(64),
        "stage_seal_sha256":"2".repeat(64),"stage_plan_sha256":"3".repeat(64),"toolchain_image":image,"renderer_inputs":inputs});
    let retained = json!({"paper.tex":{"sha256":"4".repeat(64),"mode":"100644"}});
    let marker = json!({"schema":"mathesis.saved-source-restore-recovery.v1","publisher_stage":stage,
        "previous_stage":"source_restore","resumed_at":"2026-12-02T01:53:17.901831Z","handoff_sha256":sha(&handoff),
        "checked_remote_revision":"5".repeat(40),"checked_remote_tree":"6".repeat(40),
        "retained_originals_sha256":sha(&packed(&retained)),"restored_source_inventory_sha256":"7".repeat(64)});
    let mut binding = stage.clone();
    binding["source_restore_recovery_sha256"] = json!(digest(&marker));
    state["source_restore_recovery"] = marker;
    state["source_template_adaptation"] = json!({"schema":"mathesis.saved-source-template-adaptation.v1","key":state["key"],"identity":state["identity"],
        "original_source_archive_sha256":sha(&pack),"consumed_source_archive_sha256":sha(&pack),"handoff_prefix":format!("sources/{}/",s(&state["key"])),
        "publisher_stage":binding,"retained_source_revision":stage["source_revision"],"template_commit":stage["template_commit"],
        "template_manifest_sha256":stage["template_manifest_sha256"],"retained_originals_scope":"original_git_source_at_import",
        "retained_originals":retained,"retained_originals_sha256":sha(&packed(&retained)),"source_inventory_sha256":"7".repeat(64),
        "checked_remote_revision":state["source_restore_recovery"]["checked_remote_revision"],
        "checked_remote_tree":state["source_restore_recovery"]["checked_remote_tree"]});
    state["build_recovery_history"] = json!([{"id":"consumed-build-grant","previous_stage":"host_build_or_publication",
        "source_archive_sha256":sha(&pack),"toolchain_image":image,"resumed_at":"2026-12-03T02:23:17.157291Z"}]);
    let config =
        json!({"toolchain_image":image,"template_commit":stage["production_template_commit"]});
    let intent = json!({"id":"explicit-host-preflight-repair","key":state["key"],"source_archive_sha256":sha(&pack),"toolchain_image":image,
        "source_restore_recovery_sha256":compact_digest(&state["source_restore_recovery"]),
        "source_template_adaptation_sha256":compact_digest(&state["source_template_adaptation"]),
        "failure_sha256":compact_digest(&state["last_error"]),"failure_observed_at":state["last_error"]["observed_at"],
        "previous_build_recovery_id":"consumed-build-grant"});
    Fixture {
        state,
        config,
        intent,
        handoff,
        pack,
    }
}

struct Memory {
    files: BTreeMap<String, Vec<u8>>,
    saves: usize,
    reads: usize,
    conflict: bool,
}
impl Memory {
    fn new(f: &Fixture) -> Self {
        let prefix = format!("sources/{}/", s(&f.state["key"]));
        Self {
            files: BTreeMap::from([
                (
                    format!("jobs/{}.json", s(&f.state["key"])),
                    packed(&f.state),
                ),
                (format!("{prefix}handoff.json"), f.handoff.clone()),
                (format!("{prefix}sources.tar.gz"), f.pack.clone()),
            ]),
            saves: 0,
            reads: 0,
            conflict: false,
        }
    }
}
impl Api for Memory {
    fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
        panic!("no provider or other remote mutation")
    }
    fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
        assert_eq!(name, "production-state");
        Ok(Some(json!({"private":true})))
    }
    fn state(&mut self, name: &str) -> Result<State> {
        assert_eq!(name, "production-state");
        self.reads += 1;
        Ok(State {
            branch: "main".into(),
            parent: "8".repeat(40),
            tree: "9".repeat(40),
            entries: self
                .files
                .iter()
                .map(|(p, b)| {
                    (
                        p.clone(),
                        json!({"path":p,"type":"blob","mode":"100644","sha":blob_sha(b)}),
                    )
                })
                .collect(),
        })
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        self.files
            .values()
            .find(|b| entry["sha"] == blob_sha(b))
            .cloned()
            .ok_or_else(|| Error::Invalid("unknown fixture blob".into()))
    }
    fn sync(
        &mut self,
        name: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        _: &str,
        _: Option<State>,
        _: &BTreeMap<String, String>,
    ) -> Result<Value> {
        assert_eq!(name, "production-state");
        self.saves += 1;
        assert_eq!(files.len(), 1);
        for path in files.keys() {
            assert!(path.starts_with("jobs/") && managed(path));
        }
        if self.conflict {
            return Err(Error::Conflict("original CAS failed".into()));
        }
        self.files.extend(files.clone());
        Ok(json!({"changed_paths":1}))
    }
}

#[test]
fn full_original_pack_and_sdk_migration_precede_preparation_and_one_cas() {
    let f = fixture();
    let mut api = Memory::new(&f);
    let mut state = f.state.clone();
    let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
    assert_eq!(ledger.get(s(&state["key"])).unwrap().unwrap(), state);
    let result = prepare_and_commit(
        &mut state,
        &f.config,
        &f.intent,
        &mut ledger,
        |candidate, _| {
            assert_eq!(candidate["phase"], "sources_saved");
            assert_eq!(
                candidate["source_restore_recovery"],
                f.state["source_restore_recovery"]
            );
            Ok("existing fresh stage and full tree preparation")
        },
    )
    .unwrap();
    assert_eq!(
        result,
        Some("existing fresh stage and full tree preparation")
    );
    assert_eq!(state["last_error"], f.state["last_error"]);
    assert_eq!(
        state["source_template_adaptation"],
        f.state["source_template_adaptation"]
    );
    assert_eq!(arr(&state[HISTORY]).len(), 1);
    drop(ledger);
    assert_eq!(api.saves, 1);
    let mut parked = state;
    parked["phase"] = json!("needs_attention");
    parked["blocked_stage"] = json!("source_restore");
    let mut renamed = f.intent.clone();
    renamed["id"] = json!("renamed-id");
    let reads = api.reads;
    let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
    assert!(prepare_and_commit(
        &mut parked,
        &f.config,
        &renamed,
        &mut ledger,
        |_, _| -> Result<()> { panic!("cannot retry consumed migration") }
    )
    .unwrap()
    .is_none());
    drop(ledger);
    assert_eq!(api.reads, reads);
    assert_eq!(api.saves, 1);
}

#[test]
fn preparation_failure_and_cas_conflict_keep_all_original_state_and_drop_scratch() {
    for conflict in [false, true] {
        let f = fixture();
        let mut api = Memory::new(&f);
        api.conflict = conflict;
        let mut state = f.state.clone();
        let parent = tempfile::tempdir().unwrap();
        let mut scratch = None;
        let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
        ledger.get(s(&state["key"])).unwrap();
        let result = prepare_and_commit(&mut state, &f.config, &f.intent, &mut ledger, |_, _| {
            if !conflict {
                return Err(Error::Invalid("exact current stage/tree failed".into()));
            }
            let temp = tempfile::tempdir_in(parent.path())?;
            scratch = Some(temp.path().to_path_buf());
            Ok(temp)
        });
        assert!(result.is_err());
        assert_eq!(state, f.state);
        drop(ledger);
        assert_eq!(api.saves, usize::from(conflict));
        if let Some(scratch) = scratch {
            assert!(!scratch.exists());
        }
        assert_eq!(
            api.files[&format!("jobs/{}.json", s(&state["key"]))],
            packed(&f.state)
        );
    }
}

#[test]
fn source_pack_handoff_inventory_and_native_scope_changes_cannot_reach_preparation() {
    let f = fixture();
    let mut pack = f.pack.clone();
    pack.push(0);
    assert!(candidate(&f.state, &f.config, &f.intent, &f.handoff, &pack).is_err());
    let mut handoff = f.handoff.clone();
    handoff.write_all(b" ").unwrap();
    assert!(candidate(&f.state, &f.config, &f.intent, &handoff, &f.pack).is_err());
    let mut receipt: Value = serde_json::from_slice(&f.handoff).unwrap();
    receipt["inventory"]["book/note.md"]["sha256"] = json!("0".repeat(64));
    let handoff = packed(&receipt);
    let mut state = f.state.clone();
    state["source_restore_recovery"]["handoff_sha256"] = json!(sha(&handoff));
    assert!(candidate(&state, &f.config, &f.intent, &handoff, &f.pack)
        .unwrap_err()
        .to_string()
        .contains("inventory differs"));
    let mut config = f.config.clone();
    config["template_commit"] = json!("0".repeat(40));
    assert!(candidate(&f.state, &config, &f.intent, &f.handoff, &f.pack).is_err());
    let mut state = f.state.clone();
    state["validated_handoff"] = json!({"new":"source"});
    assert!(candidate(&state, &f.config, &f.intent, &f.handoff, &f.pack).is_err());
}

#[test]
#[ignore = "caller-selected original private Bala state, raw handoff and archive; no writes, provider, QA or publication"]
fn actual_bala_original_source_pack_satisfies_only_the_finite_migration_candidate() {
    let root = PathBuf::from(
        std::env::var_os("MATHESIS_HOST_PREFLIGHT_INPUT").expect("original caller-selected inputs"),
    );
    let state = read(&root.join("state.json")).unwrap();
    assert_eq!(
        state["key"],
        "82f8e60db628e64bcf325401613d906da35ca229ae8202202eb0981776e9546b"
    );
    assert_eq!(
        state["source_archive_sha256"],
        "d001e411e9d778402604167b7d2c6ba3568a7c7c0f3188b7a70447369077f1eb"
    );
    let config = read(&root.join("production.json")).unwrap();
    let intent = read(&root.join("intent.json")).unwrap();
    let handoff = fs::read(root.join("handoff.json")).unwrap();
    let pack = fs::read(root.join("sources.tar.gz")).unwrap();
    let result = candidate(&state, &config, &intent, &handoff, &pack)
        .unwrap()
        .unwrap();
    assert_eq!(result["phase"], "sources_saved");
    assert_eq!(result[HISTORY][0]["original_failure"], state["last_error"]);
    let mut restored = result;
    restored.as_object_mut().unwrap().remove(HISTORY);
    restored["phase"] = state["phase"].clone();
    restored["blocked_stage"] = state["blocked_stage"].clone();
    assert_eq!(restored, state);
    // No Ledger, fresh-stage preflight, render or publication is exercised by
    // this read-only candidate check. Those remain mandatory after admission.
}
