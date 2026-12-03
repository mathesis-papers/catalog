use super::*;

fn commit(root: &Path) -> String {
    run_git(root, &["add", "."]).unwrap();
    run_git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "checked fixture input",
        ],
    )
    .unwrap();
    cmd(&["git", "rev-parse", "HEAD"], Some(root)).unwrap()
}

#[test]
fn pruning_verified_removed_paths_keeps_nonempty_and_unrelated_directories() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("layer/retired/nested")).unwrap();
    fs::create_dir_all(root.join("layer/retained/empty-sibling")).unwrap();
    atomic(
        &root.join("layer/retained/owner.txt"),
        b"Keep the owner file",
    )
    .unwrap();
    super::super::prune_removed_parents(root, &root.join("layer/retired/nested/old.py")).unwrap();
    assert!(!root.join("layer/retired").exists());
    assert!(root.join("layer/retained/owner.txt").exists());
    assert!(root.join("layer/retained/empty-sibling").is_dir());
    super::super::prune_removed_parents(root, &root.join("layer/retained/removed.py")).unwrap();
    assert_eq!(
        fs::read(root.join("layer/retained/owner.txt")).unwrap(),
        b"Keep the owner file"
    );
    assert!(root.join("layer/retained/empty-sibling").is_dir());
    assert!(root.is_dir());
}

#[test]
fn recovery_seed_keeps_existing_book_originals_and_collection_conversion_separate() {
    for existing_book in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let preview = temp.path().join("preview");
        for (path, book, history) in [
            (
                &source,
                existing_book,
                b"Exact original publication history".as_slice(),
            ),
            (&preview, true, b"Independent preview history".as_slice()),
        ] {
            fs::create_dir_all(path).unwrap();
            run_git(path, &["init", "-q", "-b", "main"]).unwrap();
            atomic(&path.join("paper.txt"), b"Immutable mathematical source").unwrap();
            if book {
                atomic(&path.join(".mathesis/book.json"), b"{}").unwrap();
            }
            atomic(&path.join(".mathesis/collection-history.json"), history).unwrap();
            commit(path);
        }
        let source_head = cmd(&["git", "rev-parse", "HEAD"], Some(&source)).unwrap();
        let preview_head = cmd(&["git", "rev-parse", "HEAD"], Some(&preview)).unwrap();
        let original = content::tracked_tree(&source).unwrap();
        let original_worktree = content::source_inventory(&source).unwrap();
        let expected =
            content::tracked_tree(if existing_book { &source } else { &preview }).unwrap();
        let attempts = temp.path().join("attempts");
        let (authored, attempt) =
            recovery_attempt(&source, &preview, &attempts, &source_head).unwrap();
        assert_eq!(content::tracked_tree(&authored).unwrap(), expected);
        assert_eq!(
            cmd(&["git", "rev-parse", "HEAD"], Some(&authored)).unwrap(),
            if existing_book {
                source_head.clone()
            } else {
                preview_head
            }
        );
        let scratch = attempt.path().to_path_buf();
        drop(attempt);
        assert!(!scratch.exists());
        if existing_book {
            assert!(recovery_attempt(&source, &preview, &attempts, &"f".repeat(40)).is_err());
            atomic(
                &source.join("untracked-owner-note.txt"),
                b"Keep the owner's work",
            )
            .unwrap();
            let dirty = content::source_inventory(&source).unwrap();
            assert!(recovery_attempt(&source, &preview, &attempts, &source_head).is_err());
            assert_eq!(content::source_inventory(&source).unwrap(), dirty);
            fs::remove_file(source.join("untracked-owner-note.txt")).unwrap();
            assert_eq!(fs::read_dir(&attempts).unwrap().count(), 0);
        }
        assert_eq!(content::tracked_tree(&source).unwrap(), original);
        assert_eq!(
            content::source_inventory(&source).unwrap(),
            original_worktree
        );
    }
}

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    stage: PathBuf,
    production: PathBuf,
    config: Value,
    state: Value,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("catalog");
        let stage = temp.path().join("stage");
        let production = temp.path().join("production-template");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&production).unwrap();
        run_git(&production, &["init", "-q", "-b", "main"]).unwrap();
        for name in RENDERER_INPUTS {
            atomic(
                &production.join(name),
                format!("same admitted renderer input: {name}\n").as_bytes(),
            )
            .unwrap();
        }
        atomic(
            &production.join("docs/layer-mathesis/mathesis"),
            b"native producer fixture\n",
        )
        .unwrap();
        write(
            &production.join("template.d/mathesis.manifest.json"),
            &json!({"template":"mathesis","edition":"production"}),
        )
        .unwrap();
        let production_pin = commit(&production);
        let template = stage.join("template");
        fs::create_dir_all(&stage).unwrap();
        run(
            &[
                "git".into(),
                "clone".into(),
                "--shared".into(),
                production.to_string_lossy().into_owned(),
                template.to_string_lossy().into_owned(),
            ],
            None,
        )
        .unwrap();
        write(
            &template.join("template.d/mathesis.manifest.json"),
            &json!({"template":"mathesis","edition":"checked publisher"}),
        )
        .unwrap();
        let template_pin = commit(&template);
        let config = json!({"template_commit":production_pin,"toolchain_image":"fixture-image@sha256:original"});
        write(&root.join("production.json"), &config).unwrap();
        let controls = json!({"template_commit":template_pin,"repository_naming":"doi-title-v1"});
        write(&root.join("publisher.json"), &controls).unwrap();
        let mapping = json!({"fixture":"fixture-paper"});
        let allowed = json!(["fixture"]);
        write(&root.join("repositories.json"), &mapping).unwrap();
        write(&root.join("publish.json"), &allowed).unwrap();
        write(
            &stage.join("plan.json"),
            &json!({"config":controls,"mapping":mapping,"original_mapping":mapping,"allow_list":allowed}),
        )
        .unwrap();
        write(&stage.join("output/papers/fixture-paper/paper.json"),&json!({"work":{"work":"fixture","current_version":2,"repository_name":"fixture-paper"}})).unwrap();
        let state = json!({"schema":"mathesis.cma-content.v1","key":"2".repeat(64),"phase":"sources_saved","source_archive_sha256":"1".repeat(64),
            "publication_base":"b".repeat(40),"identity":{"paper":{"id":"fixture","version":2,"repository":"mathesis-papers/fixture-paper"},"template_commit":"c".repeat(40)},
            "request":{"original_wire":"keep"},"lifecycle_id":"original-provider-operation","build_recovery_history":[{"id":"original-single-use"}]});
        let fixture = Self {
            _temp: temp,
            root,
            stage,
            production,
            config,
            state,
        };
        fixture.seal();
        fixture
    }
    fn seal(&self) {
        write(
            &self.stage.join("seal.json"),
            &crate::publisher::seal_files(&self.stage).unwrap(),
        )
        .unwrap();
    }
    fn select(&self) -> Result<Selection> {
        select(
            &self.root,
            &self.stage,
            &self.state,
            &self.production,
            &self.config,
        )
    }
    fn envelope(&self, selected: &Selection) -> Value {
        let mut identity = self.state["identity"].clone();
        identity["template_commit"] = selected.binding["template_commit"].clone();
        json!({"identity":identity,"publisher_stage":selected.binding,"template_path":selected.template,"production_template_path":self.production})
    }
}

#[test]
fn distinct_publisher_pin_preserves_original_operation_and_binds_all_checked_inputs() {
    let f = Fixture::new();
    let original = f.state.clone();
    let selected = f.select().unwrap();
    assert_ne!(
        selected.binding["template_commit"],
        f.config["template_commit"]
    );
    assert_eq!(
        selected.binding["renderer_inputs"]
            .as_object()
            .unwrap()
            .len(),
        8
    );
    assert_eq!(selected.binding["identity"], original["identity"]);
    assert_eq!(
        selected.binding["source_archive_sha256"],
        original["source_archive_sha256"]
    );
    verify_environment(&f.root, &f.stage, &f.state, &f.envelope(&selected)).unwrap();
    verify_installed(&selected.template, &selected.binding).unwrap();
    assert_eq!(
        f.state, original,
        "selection never changes phase, provider request, prior receipt or authorization"
    );
}

#[test]
fn published_factory_comparison_preserves_same_pin_and_legacy_fallback_but_adapts_real_changes() {
    for legacy in [false, true] {
        let mut f = Fixture::new();
        let selected = inspect(&f.root, &f.stage, &f.state, &f.production, &f.config).unwrap();
        f.state["phase"] = json!("published");
        f.state["published_commit"] = json!("9".repeat(40));
        if legacy {
            f.state["identity"]["template_commit"] = selected.binding["template_commit"].clone();
            assert!(f.state.get("last_published_template").is_none());
            assert!(f.state.get("source_restore_recovery").is_none());
        } else {
            f.state["last_published_template"] = selected.binding["template_commit"].clone();
        }
        let before = f.state.clone();
        let checked = inspect(&f.root, &f.stage, &f.state, &f.production, &f.config).unwrap();
        assert_ne!(
            checked.binding["template_commit"],
            f.config["template_commit"]
        );
        assert!(!transition(
            "adapt_template",
            &mut f.state,
            json!({"template_commit":checked.binding["template_commit"]})
        )
        .unwrap());
        assert_eq!(f.state, before);
        f.state["last_published_template"] = f.config["template_commit"].clone();
        assert!(transition(
            "adapt_template",
            &mut f.state,
            json!({"template_commit":checked.binding["template_commit"]})
        )
        .unwrap());
        assert_eq!(f.state["phase"], "sources_saved");
        assert_eq!(
            f.state["template_adaptation"]["template_commit"],
            checked.binding["template_commit"]
        );
    }
}

#[test]
fn factory_inspection_requires_original_source_pin_and_never_grants_consumed_restore() {
    let mut f = Fixture::new();
    let before = f.state.clone();
    f.state.as_object_mut().unwrap().remove("publication_base");
    assert!(inspect(&f.root, &f.stage, &f.state, &f.production, &f.config).is_err());
    f.state = before;
    let selected = f.select().unwrap();
    f.state["source_restore_recovery"] = json!({"schema":"mathesis.saved-source-restore-recovery.v1","publisher_stage":selected.binding});
    f.state["phase"] = json!("published");
    assert!(inspect(&f.root, &f.stage, &f.state, &f.production, &f.config).is_ok());
    assert!(f
        .select()
        .err()
        .unwrap()
        .to_string()
        .contains("capability is consumed"));
    f.state["phase"] = json!("sources_saved");
    f.state["publication_base"] = json!("9".repeat(40));
    assert!(f
        .select()
        .err()
        .unwrap()
        .to_string()
        .contains("same original source and native environment"));
}

#[test]
fn altered_stage_controls_mapping_version_template_and_renderer_inputs_refuse() {
    for case in [
        "seal",
        "controls",
        "original_mapping",
        "allow_list",
        "mapping",
        "version",
        "template",
        "renderer",
    ] {
        let f = Fixture::new();
        match case {
            "seal" => atomic(
                &f.stage.join("output/papers/fixture-paper/paper.json"),
                b"changed after seal",
            )
            .unwrap(),
            "controls" => write(
                &f.root.join("publisher.json"),
                &json!({"template_commit":"a".repeat(40)}),
            )
            .unwrap(),
            "original_mapping" => write(
                &f.root.join("repositories.json"),
                &json!({"fixture":"a-later-name"}),
            )
            .unwrap(),
            "allow_list" => write(&f.root.join("publish.json"), &json!([])).unwrap(),
            "mapping" => {
                let path = f.stage.join("plan.json");
                let mut p = read(&path).unwrap();
                p["mapping"]["fixture"] = json!("another-paper");
                write(&path, &p).unwrap();
                f.seal();
            }
            "version" => {
                write(&f.stage.join("output/papers/fixture-paper/paper.json"),&json!({"work":{"work":"fixture","current_version":3,"repository_name":"fixture-paper"}})).unwrap();
                f.seal();
            }
            "template" => atomic(
                &f.stage.join("template/docs/layer-mathesis/mathesis"),
                b"unadmitted dirty executable",
            )
            .unwrap(),
            "renderer" => {
                atomic(
                    &f.stage.join("template/requirements.txt"),
                    b"different renderer packages",
                )
                .unwrap();
                let pin = commit(&f.stage.join("template"));
                let mut controls = read(&f.root.join("publisher.json")).unwrap();
                controls["template_commit"] = json!(pin);
                write(&f.root.join("publisher.json"), &controls).unwrap();
                let mut plan = read(&f.stage.join("plan.json")).unwrap();
                plan["config"] = controls;
                write(&f.stage.join("plan.json"), &plan).unwrap();
                f.seal();
            }
            _ => unreachable!(),
        }
        assert!(f.select().is_err(), "{case}");
    }
}

#[test]
fn a_changed_stage_or_old_host_qa_cannot_be_relabelled_as_a_checked_new_template() {
    let f = Fixture::new();
    let selected = f.select().unwrap();
    let env = f.envelope(&selected);
    let binding = selected.binding.clone();
    let adaptation = json!({"publisher_stage":binding,"template_commit":binding["template_commit"],"template_manifest_sha256":binding["template_manifest_sha256"],"retained_source_revision":binding["source_revision"],"retained_originals":{},"retained_originals_scope":"original_git_source_at_import"});
    let receipt = json!({"publisher_stage":binding,"checkpoint":{"publisher_stage":binding},"toolchain_image":f.config["toolchain_image"]});
    verify_receipt(&f.state, &adaptation, &receipt).unwrap();
    for pointer in [
        "/publisher_stage/template_commit",
        "/checkpoint/publisher_stage/stage_seal_sha256",
    ] {
        let mut stale = receipt.clone();
        *stale.pointer_mut(pointer).unwrap() = json!("f".repeat(64));
        assert!(
            verify_receipt(&f.state, &adaptation, &stale).is_err(),
            "{pointer}"
        );
    }
    let mut old = receipt.clone();
    old["checkpoint"]
        .as_object_mut()
        .unwrap()
        .remove("publisher_stage");
    assert!(verify_receipt(&f.state, &adaptation, &old).is_err());
    let mut plan = read(&f.stage.join("plan.json")).unwrap();
    plan["later_stage_note"] = json!("new sealed pass");
    write(&f.stage.join("plan.json"), &plan).unwrap();
    f.seal();
    assert!(verify_environment(&f.root, &f.stage, &f.state, &env).is_err());
}

#[test]
fn authored_recovery_edits_leave_the_exact_original_git_tree_pristine() {
    let f = Fixture::new();
    let pin = cmd(&["git", "rev-parse", "HEAD"], Some(&f.production)).unwrap();
    let before = content::tracked_tree(&f.production).unwrap();
    let authored = authored_copy(&f.production, &f.root.join("authored"), &pin).unwrap();
    atomic(
        &authored.join("docs/layer-mathesis/mathesis"),
        b"new checked runtime in disposable authored copy",
    )
    .unwrap();
    assert_eq!(content::tracked_tree(&f.production).unwrap(), before);
    assert_eq!(
        authored_copy(&f.production, &authored, &pin).unwrap(),
        authored
    );
    assert_ne!(
        fs::read(authored.join("docs/layer-mathesis/mathesis")).unwrap(),
        fs::read(f.production.join("docs/layer-mathesis/mathesis")).unwrap()
    );
}

#[test]
fn owned_attempts_remove_failed_scratch_and_keep_only_ready_work() {
    let f = Fixture::new();
    let pin = cmd(&["git", "rev-parse", "HEAD"], Some(&f.production)).unwrap();
    let parent = f.root.join("attempts");
    fs::create_dir_all(&parent).unwrap();
    let prior = parent.join("old-operator-evidence.txt");
    atomic(&prior, b"preserve prior evidence").unwrap();
    let failed_path;
    {
        let (repo, attempt) = authored_attempt(&f.production, &parent, &pin).unwrap();
        failed_path = attempt.path().to_path_buf();
        atomic(
            &repo.join("docs/layer-mathesis/mathesis"),
            b"partial native migration before transient failure",
        )
        .unwrap();
    }
    assert!(!failed_path.exists());
    assert_eq!(fs::read(&prior).unwrap(), b"preserve prior evidence");
    let (repo, attempt) = authored_attempt(&f.production, &parent, &pin).unwrap();
    assert_eq!(
        content::tracked_tree(&repo).unwrap(),
        content::tracked_tree(&f.production).unwrap()
    );
    write(&f.root.join("ready.json"), &json!({"repository":repo})).unwrap();
    let ready_path = attempt.keep();
    assert!(ready_path.exists());
    assert_eq!(fs::read(prior).unwrap(), b"preserve prior evidence");
    assert_eq!(
        fs::read_dir(parent).unwrap().count(),
        2,
        "only prior evidence and the ready attempt remain"
    );
}

#[test]
fn consumed_source_restore_allows_fresh_seals_only_in_its_original_scope() {
    let mut f = Fixture::new();
    let original = f.select().unwrap().binding;
    let marker = json!({"schema":"mathesis.saved-source-restore-recovery.v1",
        "publisher_stage":original,"previous_stage":"source_restore","resumed_at":"2026-12-02T00:00:00Z"});
    f.state["source_restore_recovery"] = marker.clone();
    let mut plan = read(&f.stage.join("plan.json")).unwrap();
    plan["unrelated_publication"] = json!("fresh complete publisher pass");
    write(&f.stage.join("plan.json"), &plan).unwrap();
    f.seal();
    let fresh = f.select().unwrap().binding;
    assert_ne!(fresh["stage_seal_sha256"], original["stage_seal_sha256"]);
    assert_ne!(fresh["stage_plan_sha256"], original["stage_plan_sha256"]);
    assert_eq!(fresh["source_restore_recovery_sha256"], digest(&marker));
    assert_eq!(f.state["source_restore_recovery"], marker);
    let adaptation = json!({"publisher_stage":fresh,"template_commit":fresh["template_commit"],"template_manifest_sha256":fresh["template_manifest_sha256"],"retained_source_revision":fresh["source_revision"],"retained_originals":{},"retained_originals_scope":"original_git_source_at_import"});
    let mut receipt = json!({"publisher_stage":fresh,"checkpoint":{"publisher_stage":fresh},"toolchain_image":f.config["toolchain_image"]});
    verify_receipt(&f.state, &adaptation, &receipt).unwrap();
    assert!(
        verify_receipt(&f.state, &Value::Null, &Value::Null).is_err(),
        "a legacy receipt cannot bypass a consumed recovery binding"
    );
    receipt["checkpoint"]["publisher_stage"]["source_restore_recovery_sha256"] =
        json!("0".repeat(64));
    assert!(verify_receipt(&f.state, &adaptation, &receipt).is_err());
    for key in [
        "key",
        "identity",
        "source_archive_sha256",
        "source_revision",
        "template_commit",
        "template_manifest_sha256",
        "production_template_commit",
        "toolchain_image",
        "renderer_inputs",
    ] {
        let mut altered = fresh.clone();
        altered[key] = json!("different source or admitted native scope");
        assert!(verify_restore_scope(&marker, &altered).is_err(), "{key}");
    }
    // A real new native pin also refuses, despite identical renderer inputs.
    atomic(
        &f.stage.join("template/docs/layer-mathesis/mathesis"),
        b"later native template\n",
    )
    .unwrap();
    let pin = commit(&f.stage.join("template"));
    let mut controls = read(&f.root.join("publisher.json")).unwrap();
    controls["template_commit"] = json!(pin);
    write(&f.root.join("publisher.json"), &controls).unwrap();
    plan["config"] = controls;
    write(&f.stage.join("plan.json"), &plan).unwrap();
    f.seal();
    assert!(f
        .select()
        .err()
        .unwrap()
        .to_string()
        .contains("same original source and native environment"));
    assert_eq!(f.state["source_restore_recovery"], marker);
}

#[test]
fn any_existing_source_restore_marker_refuses_another_parked_recovery() {
    let mut f = Fixture::new();
    f.state["phase"] = json!("needs_attention");
    f.state["blocked_stage"] = json!("source_restore");
    assert!(pending_restore(&f.state));
    for marker in [
        Value::Null,
        json!({"schema":"mathesis.saved-source-restore-recovery.v1"}),
    ] {
        f.state["source_restore_recovery"] = marker;
        assert!(!pending_restore(&f.state));
        assert!(f.select().is_err());
    }
}

#[test]
#[ignore = "caller-selected retained Bala source/handoff and pinned native templates; read-only transport, no model/media/Lean/publication"]
fn retained_bala_sources_adapt_to_the_checked_stage_without_changing_the_parked_job() {
    use crate::github::State;
    let data = PathBuf::from(
        std::env::var_os("MATHESIS_SAVED_BOOK_REPLAY").expect("retained source inputs"),
    );
    let template = PathBuf::from(
        std::env::var_os("MATHESIS_NATIVE_TEMPLATE").expect("admitted publisher template"),
    );
    let production = data.join("production-template");
    let original_source = data.join("bala-base");
    let mut state =
        read(&data.join("82f8e60db628e64bcf325401613d906da35ca229ae8202202eb0981776e9546b.json"))
            .unwrap();
    // Add only the new caller-owned observation to this disposable copy. The
    // original captured bytes stay untouched; SDK admission must carry it.
    state[super::super::restore_observation::FIELD] = json!({
        "schema":"mathesis.source-restore-observation.v1","outcome":"deferred",
        "observed_at":"2026-12-02T00:00:00Z","error":{"class":"invalid","reason":"Prior local source preflight observation"}});
    assert_eq!(state["phase"], "needs_attention");
    assert_eq!(state["blocked_stage"], "source_restore");
    let handoff = fs::read(data.join("bala-handoff.json")).unwrap();
    let pack = fs::read(data.join("bala-sources.tar.gz")).unwrap();
    assert_eq!(sha(&pack), state["source_archive_sha256"]);
    let before = content::tracked_tree(&original_source).unwrap();
    let original_worktree = content::source_inventory(&original_source).unwrap();
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD^{tree}"], Some(&original_source)).unwrap(),
        "eef54429349099281d047fa6d679075afba7f122"
    );
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("catalog");
    let stage = temp.path().join("stage");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&stage).unwrap();
    let source_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config = read(&source_root.join("production.json")).unwrap();
    let controls = read(&source_root.join("publisher.json")).unwrap();
    assert_eq!(
        controls["template_commit"],
        "a794a7c2bb9f4d45163a5a4ec7cde4d24cfafed9"
    );
    write(&root.join("production.json"), &config).unwrap();
    write(&root.join("publisher.json"), &controls).unwrap();
    let original_mapping = read(&source_root.join("repositories.json")).unwrap();
    let allow_list = read(&source_root.join("publish.json")).unwrap();
    write(&root.join("repositories.json"), &original_mapping).unwrap();
    write(&root.join("publish.json"), &allow_list).unwrap();
    std::os::unix::fs::symlink(&template, stage.join("template")).unwrap();
    let work = s(&state["identity"]["paper"]["id"]);
    let projection = stage.join("output/papers").join(work);
    fs::create_dir_all(&projection).unwrap();
    let paper = read(&data.join("bala-publication-paper.json")).unwrap();
    write(&projection.join("paper.json"), &paper).unwrap();
    for (kind, input, output) in [
        ("pdf", "paper.pdf", "paper.pdf"),
        (
            "source",
            "manuscript/original-source.archive",
            "source.archive",
        ),
    ] {
        let bytes = fs::read(original_source.join(input)).unwrap();
        assert_eq!(sha(&bytes), paper["files"][kind]["sha256"]);
        atomic(&projection.join(output), &bytes).unwrap();
    }
    let front = format!(
        "# Admitted SDK operational projection\n{}",
        crate::guidance::SECTION
    );
    atomic(&projection.join("README.md"), front.as_bytes()).unwrap();
    atomic(
        &projection.join("CONTRIBUTING.md"),
        crate::guidance::CONTRIBUTING,
    )
    .unwrap();
    let mut marker = read(&original_source.join(".mathesis/generated.json")).unwrap();
    marker["sha256"]["README.md"] = json!(sha(front.as_bytes()));
    marker["sha256"]["CONTRIBUTING.md"] = json!(sha(crate::guidance::CONTRIBUTING));
    write(&projection.join(".mathesis/generated.json"), &marker).unwrap();
    write(
        &stage.join("plan.json"),
        &json!({"config":controls,"mapping":{work:work},"original_mapping":original_mapping,"allow_list":allow_list}),
    )
    .unwrap();
    write(
        &stage.join("seal.json"),
        &crate::publisher::seal_files(&stage).unwrap(),
    )
    .unwrap();
    let selected = select(&root, &stage, &state, &production, &config).unwrap();
    let attempts = temp.path().join("authored-attempts");
    let (mut authored, first_attempt) =
        authored_attempt(&original_source, &attempts, s(&state["publication_base"])).unwrap();
    let run = temp.path().join("run");
    let mut identity = state["identity"].clone();
    identity["template_commit"] = selected.binding["template_commit"].clone();
    let mut envelope = json!({"identity":identity,"publisher_stage":selected.binding,"template_path":selected.template,
        "production_template_path":production,"source_repository_path":original_source,"repository_path":authored});
    write(&run.join("envelope.json"), &envelope).unwrap();
    let current = read(&data.join("bala-current-tree.json")).unwrap();
    let current_commit = read(&data.join("bala-current-commit.json")).unwrap();
    assert_eq!(
        current_commit["sha"],
        "1a4cebbcc68e3a43f66e77614fe82a6f506c4568"
    );
    assert_eq!(current_commit["tree"]["sha"], current["sha"]);
    assert_ne!(
        current_commit["sha"], current["sha"],
        "GitHub tree-by-commit may echo the query ref; use the resolved tree object"
    );
    assert_ne!(current["truncated"], true);
    struct ReadOnly {
        book: State,
        files: BTreeMap<String, Vec<u8>>,
        fail_book_read_once: bool,
        fail_save: bool,
        saved: Vec<Value>,
        workspace: PathBuf,
    }
    impl Api for ReadOnly {
        fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
            panic!("saved preflight cannot call a provider or write GitHub")
        }
        fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
            assert_eq!(name, "production-state");
            Ok(Some(json!({"private":true})))
        }
        fn state(&mut self, name: &str) -> Result<State> {
            if name == "bala-machine3626-exact-halting-time" {
                if self.fail_book_read_once {
                    self.fail_book_read_once = false;
                    return Err(Error::Retryable(
                        "captured transient book read failure".into(),
                    ));
                }
                return Ok(self.book.clone());
            }
            assert_eq!(name, "production-state");
            Ok(State{branch:"main".into(),parent:"f".repeat(40),tree:String::new(),entries:self.files.iter().map(|(path,bytes)|(path.clone(),json!({"path":path,"type":"blob","mode":"100644","sha":blob_sha(bytes)}))).collect()})
        }
        fn blob(&mut self, _: &str, row: &Value) -> Result<Vec<u8>> {
            self.files
                .values()
                .find(|b| row["sha"] == blob_sha(b))
                .cloned()
                .ok_or_else(|| Error::Invalid("uncaptured blob".into()))
        }
        fn sync(
            &mut self,
            name: &str,
            files: &BTreeMap<String, Vec<u8>>,
            _: &dyn Fn(&str) -> bool,
            _: &str,
            _: Option<State>,
            _: &BTreeMap<String, String>,
        ) -> Result<Value> {
            assert_eq!(name, "production-state");
            assert!(
                !self.workspace.join("ready.json").exists(),
                "CAS precedes ready"
            );
            assert_eq!(
                files.len(),
                1,
                "only the SDK-authorized job transition may save"
            );
            if self.fail_save {
                self.fail_save = false;
                return Err(Error::Retryable("captured ledger CAS conflict".into()));
            }
            let (path, bytes) = files.iter().next().unwrap();
            let state: Value = serde_json::from_slice(bytes)?;
            assert!(path.starts_with("jobs/"));
            self.saved.push(state);
            self.files.insert(path.clone(), bytes.clone());
            Ok(json!({"changed":true}))
        }
    }
    let mut api = ReadOnly {
        fail_book_read_once: true,
        fail_save: true,
        saved: Vec::new(),
        workspace: temp.path().to_path_buf(),
        book: State {
            branch: "main".into(),
            parent: "1a4cebbcc68e3a43f66e77614fe82a6f506c4568".into(),
            tree: s(&current["sha"]).into(),
            entries: arr(&current["tree"])
                .iter()
                .filter(|row| row["type"] != "tree")
                .map(|row| (s(&row["path"]).to_owned(), row.clone()))
                .collect(),
        },
        files: BTreeMap::from([
            (
                format!("sources/{}/handoff.json", s(&state["key"])),
                handoff,
            ),
            (format!("sources/{}/sources.tar.gz", s(&state["key"])), pack),
            (format!("jobs/{}.json", s(&state["key"])), packed(&state)),
        ]),
    };
    let original_state = state.clone();
    // Exercise the ordinary caller, including the original frozen packet. That
    // packet deliberately has no book/history: it is mathematical input, not
    // the immutable Git base used to retain omitted publication originals.
    let workspace = temp.path().join("ordinary-materials");
    let folder = workspace.join(format!(
        "job-{}",
        digest(&json!({"work":state["identity"]["paper"]["id"],"version":state["identity"]["paper"]["version"]}))
    ));
    let ordinary_source = folder.join("papers").join(work);
    authored_copy(
        &original_source,
        &ordinary_source,
        s(&state["publication_base"]),
    )
    .unwrap();
    run_git(
        &ordinary_source,
        &[
            "remote",
            "set-url",
            "origin",
            &format!(
                "https://github.com/{}.git",
                s(&state["identity"]["paper"]["repository"])
            ),
        ],
    )
    .unwrap();
    let ordinary_worktree = content::source_inventory(&ordinary_source).unwrap();
    let ordinary_production = workspace
        .join("templates")
        .join(s(&config["template_commit"]));
    authored_copy(
        &production,
        &ordinary_production,
        s(&config["template_commit"]),
    )
    .unwrap();
    run_git(
        &ordinary_production,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/mathesis-papers/paper-template.git",
        ],
    )
    .unwrap();
    atomic(
        &root.join("skills/mathesis-paper-production/SKILL.md"),
        &fs::read(source_root.join("skills/mathesis-paper-production/SKILL.md")).unwrap(),
    )
    .unwrap();
    let (ordinary_authored, ordinary_run, ordinary_env, ordinary_head, ordinary_attempt) =
        super::super::prepare(
            &root,
            &workspace,
            &paper["work"],
            &config,
            Some(&state),
            Some(&stage),
        )
        .unwrap();
    assert_eq!(ordinary_head, state["publication_base"]);
    assert_eq!(
        ordinary_env["source_repository_path"],
        json!(ordinary_source)
    );
    assert!(!Path::new(s(&ordinary_env["input_projection_path"]))
        .join(".mathesis/book.json")
        .exists());
    assert!(!Path::new(s(&ordinary_env["input_projection_path"]))
        .join(".mathesis/collection-history.json")
        .exists());
    super::super::restore_sources(
        &mut Ledger::new(&mut api, "production-state").unwrap(),
        &state,
        &ordinary_authored,
        &ordinary_run,
    )
    .expect("ordinary preparation must preserve exact omitted Git originals before import");
    let ordinary_adaptation = read(&ordinary_run.join("source-template-adaptation.json")).unwrap();
    assert_eq!(
        ordinary_adaptation["retained_originals"][".mathesis/collection-history.json"]["sha256"],
        sha(&before[".mathesis/collection-history.json"].0)
    );
    api.fail_book_read_once = false;
    super::super::stage_book_rebase(
        &root,
        &state,
        &ordinary_authored,
        &ordinary_run,
        &mut api,
        Some(&stage),
    )
    .unwrap();
    for retired in ["docs/layer-mathesis/scripts", "docs/layer-mathesis/tests"] {
        assert!(
            !ordinary_authored.join(retired).exists(),
            "retired empty directory must not reach filesystem layout checks: {retired}"
        );
    }
    let check = content::paper_args_at(
        &ordinary_authored,
        &["check", "--layout-only"],
        Some(&selected.template),
    )
    .unwrap();
    crate::common::run(&check, Some(&ordinary_authored))
        .expect("actual Bala native paper layout check must pass after verified tree adaptation");
    let ordinary_admitted = admit_restore(&state, &ordinary_authored, &ordinary_run).unwrap();
    assert_eq!(ordinary_admitted["phase"], "sources_saved");
    let ordinary_recovery = ordinary_admitted["source_restore_recovery"].clone();
    let ordinary_ready = super::super::ready_source(
        &workspace,
        &ordinary_admitted,
        super::super::PreparedSource {
            repo: ordinary_authored.clone(),
            run: ordinary_run.clone(),
            attempt: ordinary_attempt,
        },
        Some(&stage),
    )
    .unwrap();
    assert_eq!(ordinary_ready["state"], "ready_for_host_qa");
    let ready_envelope = read(&ordinary_run.join("envelope.json")).unwrap();
    assert_eq!(
        ready_envelope["identity"]["template_commit"],
        controls["template_commit"]
    );
    assert_eq!(ready_envelope["hosted_job"]["identity"], state["identity"]);
    assert_ne!(
        ordinary_env["paper_control"], ready_envelope["paper_control"],
        "legacy import installs the native paper launcher"
    );
    assert_eq!(
        ready_envelope["paper_control"],
        json!(content::paper_args_at(&ordinary_authored, &[], Some(&selected.template)).unwrap())
    );
    assert_eq!(
        ready_envelope["paper_control"][0],
        json!(ordinary_authored.join("docs/layer-mathesis/mathesis"))
    );
    let ready_sources = content::source_inventory(&ordinary_authored).unwrap();
    let runtime = crate::material_runtime::prepare(&root, &ordinary_run)
        .expect("actual ordinary Bala ready run must supply its already prepared native helper");
    assert_eq!(runtime["identity"], ready_envelope["identity"]);
    assert_eq!(
        runtime["publisher_stage"],
        ready_envelope["publisher_stage"]
    );
    assert_eq!(runtime["publisher_stage"]["identity"], state["identity"]);
    assert_eq!(
        runtime["publisher_stage"]["renderer_inputs"],
        selected.binding["renderer_inputs"]
    );
    assert_eq!(
        object(&runtime["publisher_stage"]["renderer_inputs"])
            .unwrap()
            .len(),
        8
    );
    assert_eq!(
        runtime["publisher_stage"]["source_restore_recovery_sha256"],
        digest(&ordinary_recovery)
    );
    assert_eq!(runtime["source_inventory_sha256"], digest(&ready_sources));
    let prepared_binary = PathBuf::from(
        std::env::var_os("MATHESIS_LAYER_BIN").expect("prebuilt matching native helper"),
    )
    .canonicalize()
    .unwrap();
    assert_eq!(runtime["binary"], json!(prepared_binary));
    assert_eq!(
        runtime["binary_sha256"],
        sha(&fs::read(&prepared_binary).unwrap())
    );
    assert_eq!(
        runtime["runtime_identity"],
        cmd(
            &[prepared_binary.to_str().unwrap(), "runtime-identity"],
            None
        )
        .unwrap()
    );
    assert_eq!(
        content::source_inventory(&ordinary_authored).unwrap(),
        ready_sources
    );
    assert_eq!(
        ordinary_admitted["source_restore_recovery"],
        ordinary_recovery
    );
    assert_eq!(
        read(&ordinary_run.join("envelope.json")).unwrap(),
        ready_envelope
    );
    assert!(
        !ordinary_run.join("native-runtime-check.json").exists(),
        "host preparation is not actual container QA"
    );
    assert_eq!(content::tracked_tree(&ordinary_source).unwrap(), before);
    assert_eq!(
        content::source_inventory(&ordinary_source).unwrap(),
        ordinary_worktree
    );
    assert_eq!(
        content::source_inventory(&original_source).unwrap(),
        original_worktree
    );
    assert_eq!(state, original_state);
    api.fail_book_read_once = true;
    super::super::restore_sources(
        &mut Ledger::new(&mut api, "production-state").unwrap(),
        &state,
        &authored,
        &run,
    )
    .unwrap();
    let first_path = first_attempt.path().to_path_buf();
    assert!(matches!(
        super::super::stage_book_rebase(&root, &state, &authored, &run, &mut api, Some(&stage)),
        Err(Error::Retryable(_))
    ));
    drop(first_attempt);
    assert!(!first_path.exists(), "the failed owned attempt is removed");
    assert_eq!(content::tracked_tree(&original_source).unwrap(), before);
    let (second, ready_attempt) =
        authored_attempt(&original_source, &attempts, s(&state["publication_base"])).unwrap();
    authored = second;
    envelope["repository_path"] = json!(authored);
    write(&run.join("envelope.json"), &envelope).unwrap();
    super::super::restore_sources(
        &mut Ledger::new(&mut api, "production-state").unwrap(),
        &state,
        &authored,
        &run,
    )
    .unwrap();
    super::super::stage_book_rebase(&root, &state, &authored, &run, &mut api, Some(&stage))
        .unwrap();
    let adaptation = read(&run.join("source-template-adaptation.json")).unwrap();
    assert_eq!(adaptation["template_commit"], controls["template_commit"]);
    assert_eq!(
        adaptation["template_manifest_sha256"],
        selected.binding["template_manifest_sha256"]
    );
    assert_eq!(
        adaptation["retained_source_revision"],
        state["publication_base"]
    );
    assert_eq!(
        adaptation["checked_remote_revision"],
        "1a4cebbcc68e3a43f66e77614fe82a6f506c4568"
    );
    assert_eq!(adaptation["checked_remote_tree"], current["sha"]);
    assert_eq!(
        adaptation["retained_originals_sha256"],
        sha(&packed(&adaptation["retained_originals"]))
    );
    assert_eq!(
        adaptation["source_inventory_sha256"],
        digest(&content::source_inventory(&authored).unwrap())
    );
    let retained = object(&adaptation["retained_originals"]).unwrap();
    assert!(retained.contains_key(".mathesis/collection-history.json"));
    for (path, receipt) in retained {
        assert_eq!(receipt["sha256"], sha(&before[path].0));
        assert_eq!(receipt["mode"], before[path].1);
    }
    verify_installed(&authored, &selected.binding).unwrap();
    assert_eq!(content::tracked_tree(&original_source).unwrap(), before);
    for path in [
        "paper.json",
        "paper.pdf",
        "manuscript/original-source.archive",
        "formalization/nodes.json",
        "CITATION.cff",
        "trureturing.lock.json",
    ] {
        assert_eq!(
            fs::read(authored.join(path)).unwrap(),
            before[path].0,
            "source/credit/pin {path}"
        );
    }
    assert_eq!(state, original_state);
    assert_eq!(
        read(&run.join("checkpoint.json")).unwrap()["state"],
        "sources_prepared",
        "source recovery still requires fresh host QA"
    );
    let request = restore_request(&state, &authored, &run).unwrap();
    assert_eq!(
        request["recovery"]["handoff_json"],
        String::from_utf8(fs::read(data.join("bala-handoff.json")).unwrap()).unwrap()
    );
    if let Some(path) = std::env::var_os("MATHESIS_SOURCE_RESTORE_REQUEST_OUTPUT") {
        write(Path::new(&path), &request).unwrap();
    }
    available_restore(&state).unwrap();
    let mut held = state.clone();
    let failed_path = ready_attempt.path().to_path_buf();
    {
        let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
        assert_eq!(ledger.get(s(&state["key"])).unwrap().unwrap(), state);
        let prepared = super::super::PreparedSource {
            repo: authored.clone(),
            run: run.clone(),
            attempt: Some(ready_attempt),
        };
        assert!(super::super::commit_source_restore(
            temp.path(),
            &mut held,
            prepared,
            &mut ledger,
            Some(&stage)
        )
        .is_err());
    }
    assert_eq!(
        held, original_state,
        "CAS failure cannot mutate the held original job"
    );
    assert!(
        !failed_path.exists(),
        "CAS failure removes its disposable authored attempt"
    );
    assert!(!temp.path().join("ready.json").exists());
    assert!(api.saved.is_empty());

    let (third, attempt) =
        authored_attempt(&original_source, &attempts, s(&state["publication_base"])).unwrap();
    authored = third;
    envelope["repository_path"] = json!(authored);
    write(&run.join("envelope.json"), &envelope).unwrap();
    {
        let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
        assert_eq!(ledger.get(s(&state["key"])).unwrap().unwrap(), state);
        super::super::restore_sources(&mut ledger, &state, &authored, &run).unwrap();
        super::super::stage_book_rebase(&root, &state, &authored, &run, ledger.api, Some(&stage))
            .unwrap();
        let prepared = super::super::PreparedSource {
            repo: authored.clone(),
            run: run.clone(),
            attempt: Some(attempt),
        };
        super::super::commit_source_restore(
            temp.path(),
            &mut held,
            prepared,
            &mut ledger,
            Some(&stage),
        )
        .unwrap();
    }
    assert_eq!(held["phase"], "sources_saved");
    assert_eq!(api.saved, vec![held.clone()]);
    assert!(!pending_restore(&held));
    assert_eq!(
        read(&temp.path().join("ready.json")).unwrap()["repository"],
        json!(authored)
    );
    assert_eq!(
        fs::read_dir(&attempts).unwrap().count(),
        1,
        "only the CAS-owned ready attempt survives"
    );
    let recovery = held["source_restore_recovery"].clone();
    verify_environment(
        &root,
        &stage,
        &held,
        &read(&run.join("envelope.json")).unwrap(),
    )
    .unwrap();
    let mut second_request = request.clone();
    second_request["state"] = held.clone();
    let replay = material("resume_source_restore", second_request).unwrap();
    assert_eq!(replay["changed"], false);
    assert_eq!(replay["state"], held);
    assert_eq!(held["source_restore_recovery"], recovery);
    let checked_source = content::source_inventory(&authored).unwrap();
    api.book.entries.insert("lean/targets/new/Target.lean".into(),json!({"path":"lean/targets/new/Target.lean","type":"blob","mode":"100644","sha":blob_sha(b"independent owner target") }));
    assert!(
        super::super::stage_book_rebase(&root, &held, &authored, &run, &mut api, Some(&stage))
            .unwrap_err()
            .to_string()
            .contains("outside exact publisher book deployment")
    );
    assert_eq!(
        content::source_inventory(&authored).unwrap(),
        checked_source,
        "new remote proof/target paths cannot be adopted by saved-source adaptation"
    );
}

#[test]
fn material_location_selects_current_stage_without_rewriting_saved_identity() {
    let mut fixture = Fixture::new();
    let original = fixture.state.clone();
    let location = json!({"schema":"mathesis.material-repository-location.v1","work":"fixture","version":2,"original_repository":"mathesis-papers/fixture-paper","current_repository":"mathesis-papers/current-paper","provider_repository_id":1});
    fixture.state["material_repository_location"] = location.clone();
    let mapping = json!({"fixture":"current-paper"});
    write(&fixture.root.join("repositories.json"), &mapping).unwrap();
    let mut controls = read(&fixture.root.join("publisher.json")).unwrap();
    controls["repository_material_locations"]["fixture"] = location.clone();
    write(&fixture.root.join("publisher.json"), &controls).unwrap();
    let mut plan = read(&fixture.stage.join("plan.json")).unwrap();
    plan["config"] = controls;
    plan["mapping"] = mapping.clone();
    plan["original_mapping"] = mapping;
    write(&fixture.stage.join("plan.json"), &plan).unwrap();
    write(
        &fixture.stage.join("output/papers/current-paper/paper.json"),
        &json!({"work":{"work":"fixture","current_version":2,"repository_name":"current-paper"}}),
    )
    .unwrap();
    fixture.seal();
    let selected = fixture.select().unwrap();
    assert_eq!(selected.binding["identity"], original["identity"]);
    assert_eq!(selected.binding["material_repository_location"], location);
    assert_eq!(fixture.state["request"], original["request"]);
    assert_eq!(fixture.state["key"], original["key"]);
    assert_eq!(
        fixture.state["source_archive_sha256"],
        original["source_archive_sha256"]
    );
}
