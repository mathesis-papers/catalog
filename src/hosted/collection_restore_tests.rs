use super::*;

#[test]
fn collection_restore_records_checked_remote_and_preserves_original_host_history() {
    use crate::github::State;
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("authored");
    let run = temp.path().join("run");
    let projection = temp.path().join("projected");
    fs::create_dir(&repo).unwrap();
    run_git(&repo, &["init", "-q", "-b", "main"]).unwrap();
    let paper = json!({"work":{"work":"fixture","current_version":2},"files":{"source":{"path":"source.archive"}}});
    let mut original_files = BTreeMap::from([
        ("paper.json".into(), packed(&paper)),
        ("paper.pdf".into(), b"immutable paper".to_vec()),
        ("source.archive".into(), b"immutable source".to_vec()),
        (
            "formalization/nodes.json".into(),
            packed(&json!({"nodes":[{"id":"fixture","next_step":"old display"}]})),
        ),
        (
            "versions/v2/paper.pdf".into(),
            b"immutable history".to_vec(),
        ),
        (
            ".github/workflows/pages.yml".into(),
            b"old publisher".to_vec(),
        ),
    ]);
    original_files.insert(".mathesis/generated.json".into(), packed(&json!({"sha256":{"paper.json":sha(&original_files["paper.json"]),"paper.pdf":sha(&original_files["paper.pdf"]),"source.archive":sha(&original_files["source.archive"]),"formalization/nodes.json":sha(&original_files["formalization/nodes.json"])}})));
    original_files.insert(
        crate::collection::MARKER.into(),
        crate::collection::ownership(&original_files, "fixture", &json!(2)),
    );
    let original: content::Tree = original_files
        .iter()
        .map(|(name, bytes)| (name.clone(), (bytes.clone(), "100644".into())))
        .collect();
    let mut migrated = paper;
    migrated["files"]["source"]["path"] = json!("manuscript/");
    migrated["files"]["source"]["original_path"] = json!("manuscript/original-source.archive");
    for (name, bytes) in [
        ("paper.json", packed(&migrated)),
        ("paper.pdf", original_files["paper.pdf"].clone()),
        (
            "formalization/nodes.json",
            original_files["formalization/nodes.json"].clone(),
        ),
        (
            "manuscript/original-source.archive",
            original_files["source.archive"].clone(),
        ),
        (
            ".mathesis/book.json",
            packed(&json!({"work":"fixture","version":2,"book":"fixture"})),
        ),
        (
            "template.d/mathesis.manifest.json",
            b"admitted fixture template".to_vec(),
        ),
    ] {
        atomic(&repo.join(name), &bytes).unwrap();
    }
    let renderer_inputs: Value = [
        "requirements.txt",
        "package.json",
        "package-lock.json",
        "theme/film/requirements.txt",
        "theme/film/setup.sh",
        "tools/fetch-fonts.sh",
        "theme/typst/fonts.sha256",
        "tools/install-tectonic.sh",
    ]
    .iter()
    .map(|name| {
        atomic(&repo.join(name), name.as_bytes()).unwrap();
        ((*name).to_owned(), json!(sha(name.as_bytes())))
    })
    .collect();
    let state = json!({"schema":"mathesis.cma-content.v1","key":"1".repeat(64),"phase":"needs_attention","blocked_stage":"source_restore","paper_commit":"a".repeat(40),"source_archive_sha256":"b".repeat(64),"identity":{"paper":{"id":"fixture","version":2,"repository":"mathesis-papers/fixture"}},"build_recovery_history":[{"id":"original-host-build-grant"}],"last_error":{"reason":"original source restore failed"}});
    let base = s(&state["paper_commit"]);
    let mut remote = State {
        branch: "main".into(),
        parent: base.into(),
        tree: "c".repeat(40),
        entries: tree_entries(&original),
    };
    let mut api = SavedBook(&original, None);
    checked_collection_source_restore(
        &original,
        &repo,
        base,
        &state,
        &remote,
        &mut api,
        &projection,
    )
    .unwrap();
    // A same-revision provider response with changed science or a changed mode
    // must fail even when the original source checkout is still pristine.
    for name in ["paper.pdf", "versions/v2/paper.pdf", "paper.json"] {
        let mut bad = remote.clone();
        bad.entries.get_mut(name).unwrap()["sha"] = json!("0".repeat(40));
        assert!(checked_collection_source_restore(
            &original,
            &repo,
            base,
            &state,
            &bad,
            &mut api,
            &projection
        )
        .is_err());
        let mut bad = remote.clone();
        bad.entries.get_mut(name).unwrap()["mode"] = json!("100755");
        assert!(checked_collection_source_restore(
            &original,
            &repo,
            base,
            &state,
            &bad,
            &mut api,
            &projection
        )
        .is_err());
    }
    let mut current_files = original_files;
    current_files.extend(crate::collection::deployment_files());
    current_files.remove(crate::collection::MARKER);
    current_files.insert(
        crate::collection::MARKER.into(),
        crate::collection::ownership(&current_files, "fixture", &json!(2)),
    );
    let current: content::Tree = current_files
        .iter()
        .map(|(n, b)| (n.clone(), (b.clone(), "100644".into())))
        .collect();
    remote.parent = "d".repeat(40);
    remote.tree = "e".repeat(40);
    remote.entries = tree_entries(&current);
    checked_collection_source_restore(
        &original,
        &repo,
        base,
        &state,
        &remote,
        &mut SavedBook(&current, None),
        &projection,
    )
    .unwrap();
    let mut bad = remote.clone();
    bad.entries.get_mut("paper.pdf").unwrap()["sha"] = json!("0".repeat(40));
    assert!(checked_collection_source_restore(
        &original,
        &repo,
        base,
        &state,
        &bad,
        &mut SavedBook(&current, None),
        &projection
    )
    .is_err());
    // The old publication guard allows next-step-only display changes. The
    // source-restore receipt must wait until those bytes reach the authored tree.
    let nodes = packed(&json!({"nodes":[{"id":"fixture","next_step":"new display"}]}));
    let mut marker: Value =
        serde_json::from_slice(&current_files[".mathesis/generated.json"]).unwrap();
    marker["sha256"]["formalization/nodes.json"] = json!(sha(&nodes));
    current_files.insert(".mathesis/generated.json".into(), packed(&marker));
    current_files.insert("formalization/nodes.json".into(), nodes);
    for name in [".mathesis/generated.json", "formalization/nodes.json"] {
        atomic(&projection.join(name), &current_files[name]).unwrap();
    }
    current_files.remove(crate::collection::MARKER);
    current_files.insert(
        crate::collection::MARKER.into(),
        crate::collection::ownership(&current_files, "fixture", &json!(2)),
    );
    let metadata_current: content::Tree = current_files
        .into_iter()
        .map(|(n, b)| (n, (b, "100644".into())))
        .collect();
    let mut advanced = remote.clone();
    advanced.entries = tree_entries(&metadata_current);
    let paper_id = &state["identity"]["paper"];
    assert!(checked_control_rebase(
        &original,
        &advanced,
        paper_id,
        &mut SavedBook(&metadata_current, None),
        Some(&projection)
    )
    .is_ok());
    assert!(checked_collection_source_restore(
        &original,
        &repo,
        base,
        &state,
        &advanced,
        &mut SavedBook(&metadata_current, None),
        &projection
    )
    .unwrap_err()
    .to_string()
    .contains("collection metadata advanced"));
    let binding = json!({"schema":"mathesis.saved-source-publisher-stage.v1","key":state["key"],"identity":state["identity"],"source_archive_sha256":state["source_archive_sha256"],"source_revision":base,"stage_seal_sha256":"3".repeat(64),"stage_plan_sha256":"4".repeat(64),"template_commit":"5".repeat(40),"template_manifest_sha256":sha(&fs::read(repo.join("template.d/mathesis.manifest.json")).unwrap()),"production_template_commit":"6".repeat(40),"toolchain_image":format!("fixture@sha256:{}","7".repeat(64)),"renderer_inputs":renderer_inputs});
    let env = json!({"publisher_stage":binding});
    write(&run.join("envelope.json"), &env).unwrap();
    write(&run.join("source-template-adaptation.json"),&json!({"key":state["key"],"identity":state["identity"],"original_source_archive_sha256":state["source_archive_sha256"],"consumed_source_archive_sha256":state["source_archive_sha256"],"publisher_stage":binding,"retained_originals":{}})).unwrap();
    let handoff = packed(
        &json!({"schema":"mathesis.cma-content-handoff.v1","identity":state["identity"],"archive_sha256":state["source_archive_sha256"],"inventory":content::source_inventory(&repo).unwrap()}),
    );
    atomic(&run.join("cma-handoff.json"), &handoff).unwrap();
    record_source_restore_tree(&repo, &run, &env, &remote).unwrap();
    let receipt = read(&run.join("source-template-adaptation.json")).unwrap();
    assert_eq!(receipt["checked_remote_revision"], remote.parent);
    assert_eq!(receipt["checked_remote_tree"], remote.tree);
    assert_eq!(
        receipt["retained_originals_sha256"],
        sha(&packed(&json!({})))
    );
    let resumed = stage_adaptation::admit_restore(&state, &repo, &run).unwrap();
    assert_eq!(resumed["phase"], "sources_saved");
    assert_eq!(
        resumed["build_recovery_history"],
        state["build_recovery_history"]
    );
    assert_eq!(resumed["last_error"], state["last_error"]);
    assert_eq!(
        resumed["source_restore_recovery"]["checked_remote_revision"],
        remote.parent
    );
    assert_eq!(
        resumed["source_restore_recovery"]["handoff_sha256"],
        sha(&handoff)
    );
}
