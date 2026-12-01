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
    let state =
        read(&data.join("82f8e60db628e64bcf325401613d906da35ca229ae8202202eb0981776e9546b.json"))
            .unwrap();
    assert_eq!(state["phase"], "needs_attention");
    assert_eq!(state["blocked_stage"], "source_restore");
    let handoff = fs::read(data.join("bala-handoff.json")).unwrap();
    let pack = fs::read(data.join("bala-sources.tar.gz")).unwrap();
    assert_eq!(sha(&pack), state["source_archive_sha256"]);
    let before = content::tracked_tree(&original_source).unwrap();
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
    assert_ne!(current["truncated"], true);
    struct ReadOnly {
        book: State,
        files: BTreeMap<String, Vec<u8>>,
        fail_book_read_once: bool,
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
            _: &str,
            _: &BTreeMap<String, Vec<u8>>,
            _: &dyn Fn(&str) -> bool,
            _: &str,
            _: Option<State>,
            _: &BTreeMap<String, String>,
        ) -> Result<Value> {
            panic!("preflight cannot change phase, receipts or publication")
        }
    }
    let mut api = ReadOnly {
        fail_book_read_once: true,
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
        ]),
    };
    let original_state = state.clone();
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
    write(
        &temp.path().join("ready.json"),
        &json!({"repository":authored}),
    )
    .unwrap();
    let kept = ready_attempt.keep();
    assert!(kept.exists());
    assert_eq!(
        fs::read_dir(&attempts).unwrap().count(),
        1,
        "failed retries do not accumulate authored clones"
    );
    let checked_source = content::source_inventory(&authored).unwrap();
    api.book.entries.insert("lean/targets/new/Target.lean".into(),json!({"path":"lean/targets/new/Target.lean","type":"blob","mode":"100644","sha":blob_sha(b"independent owner target") }));
    assert!(super::super::stage_book_rebase(
        &root,
        &state,
        &authored,
        &run,
        &mut api,
        Some(&stage)
    )
    .unwrap_err()
    .to_string()
    .contains("outside exact publisher book deployment"));
    assert_eq!(
        content::source_inventory(&authored).unwrap(),
        checked_source,
        "new remote proof/target paths cannot be adopted by saved-source adaptation"
    );
}
