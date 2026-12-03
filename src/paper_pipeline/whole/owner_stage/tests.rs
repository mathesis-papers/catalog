use super::*;

fn fixture(id: &str) -> Value {
    let original = "For every natural number n, addition by zero on the right leaves n unchanged. This synthetic protocol example makes no claim of research or contribution credit.";
    let lean = "import Mathlib\ndef wishpool_target_prop : Prop := ∀ n : Nat, n + 0 = n\n";
    let source = json!({"revision":"a".repeat(40),"path":"source.md","sha256":sha(original.as_bytes()),
        "locator":"Complete synthetic statement","authors":["Synthetic author"],"prior_credit":"Synthetic protocol example without research credit"});
    let review = json!({"source_sha256":sha(original.as_bytes()),"target_digest":sha(lean.as_bytes()),
        "preparer":"fixture-preparer","reviewer":"fixture-reviewer","domains":"The variable ranges over all natural numbers.",
        "boundary_cases":"The equality includes the natural number zero.","nonvacuity":"Natural numbers exist and no extra assumptions are imposed.",
        "dependencies":"The usual natural number addition operation.","correspondence":{"reviewer":"fixture-reviewer",
            "source_statement":original,"definitions":"Natural number addition and zero have their usual meanings.",
            "hypotheses":"The variable ranges over every natural number without restrictions.","conclusion":"The sum equals the original natural number.",
            "correspondence":"The universal quantifier and equality preserve the full written statement.","scope":"Complete synthetic written-result case."}});
    let profile = preparation("paper-preparation-profile", json!({"profile":"mathlib"})).unwrap();
    let mut proposal = json!({"schema":"mathesis.paper-target-proposal.v1","repository":"fixture/paper","target_id":id,
        "source":source,"source_digest":sha(original.as_bytes()),"kind":"written-result","producer_operation":"fixture-preparer",
        "environment":profile["environment"],"target":{"lean":lean,"state":"preparing","target_digest":sha(lean.as_bytes())},
        "review_scope":review,"sources":{"source.md":{"sha256":sha(original.as_bytes())}},
        "clauses":[{"id":"written","source":"source.md","excerpt":original,"lean_fragment":"wishpool_target_prop"}]});
    for locale in ["en", "zh"] {
        proposal["reading"][locale] = json!({"title":"Right identity for natural addition","statement":original,
            "motivation":original,"credit":original,"contribution":original});
    }
    let mut audit = json!({"schema":"mathesis.paper-target-audit.v1","repository":"fixture/paper","target_id":id,
        "source_digest":sha(original.as_bytes()),"proposal_digest":sha(&packed(&proposal)),"reviewer_operation":"fixture-reviewer",
        "disposition":"supported","omitted_source_clauses":[],"source_completeness_argument":original,
        "clauses":[{"clause":"written","verdict":"matches"}]});
    for field in [
        "quantifiers",
        "definitions",
        "hypotheses",
        "conclusion",
        "boundary_cases",
        "nonvacuity",
        "dependencies",
        "scope_and_credit",
    ] {
        audit["clauses"][0][field] = json!(original);
    }
    json!({"phase":"prepared","proof_credit":false,"identity":{"source_preparation":{"profile_sha256":sha(&packed(&profile))},"intake":{
        "repository":"fixture/paper","branch":"main","target_id":id,"primary":false}},"preparation_profile":profile,
        "source_bytes":original,"proposal_sha256":sha(&packed(&proposal)),"audit_sha256":sha(&packed(&audit)),"proposal":proposal,"audit":audit})
}

#[test]
fn supported_originals_become_only_a_preparing_or_explicit_owner_pr_candidate() {
    let child = fixture("add-zero");
    let before = child.clone();
    let audit = packed(&child["audit"]);
    let revision = "c".repeat(40);
    let (files, validation) =
        candidate_files(&BTreeMap::new(), &child, &audit, &revision, None).unwrap();
    let registry: Value = serde_json::from_slice(&files[REGISTRY]).unwrap();
    assert_eq!(registry["targets"]["add-zero"]["state"], "preparing");
    assert!(registry["targets"]["add-zero"]["review"]["evidence"].is_null());
    assert_eq!(registry["auto_merge"], false);
    assert_eq!(
        validation["state"],
        "awaiting_pinned_elaboration_and_owner_review"
    );
    assert_eq!(
        files["lean/preparation/add-zero/proposal.json"],
        packed(&child["proposal"])
    );
    assert_eq!(files["lean/preparation/add-zero/audit.json"], audit);
    assert_eq!(
        files["lean/targets/add-zero/Target.lean"],
        s(&child["proposal"]["target"]["lean"]).as_bytes()
    );
    assert_eq!(
        sha(&files["lean/targets/add-zero/Target.lean"]),
        child["proposal"]["target"]["target_digest"]
    );
    let (bound, _) =
        candidate_files(&BTreeMap::new(), &child, &audit, &revision, Some(27)).unwrap();
    let bound: Value = serde_json::from_slice(&bound[REGISTRY]).unwrap();
    assert_eq!(
        bound["targets"]["add-zero"]["review"]["evidence"]["owner_pull_request"],
        27
    );
    assert_eq!(
        child, before,
        "staging must not rewrite the original independent preparation"
    );
    assert!(candidate_files(&BTreeMap::new(), &child, &audit, &revision, Some(0)).is_err());
}

#[test]
fn existing_owner_work_is_retained_and_target_policy_or_evidence_collisions_fail() {
    let first = fixture("first");
    let revision = "c".repeat(40);
    let (first_files, _) = candidate_files(
        &BTreeMap::new(),
        &first,
        &packed(&first["audit"]),
        &revision,
        None,
    )
    .unwrap();
    let mut original: content::Tree = first_files
        .into_iter()
        .map(|(p, b)| (p, (b, "100644".into())))
        .collect();
    original.insert(
        "paper.tex".into(),
        (b"Unmodified manuscript".to_vec(), "100644".into()),
    );
    original.insert(
        "lean/proofs/first/Solution.lean".into(),
        (b"Owner proof retained verbatim".to_vec(), "100644".into()),
    );
    original.insert(
        "lean/notes.md".into(),
        (b"Owner notes retained".to_vec(), "100644".into()),
    );
    let saved = original.clone();
    let child = fixture("second");
    let audit = packed(&child["audit"]);
    let (files, _) = candidate_files(&original, &child, &audit, &revision, None).unwrap();
    let registry: Value = serde_json::from_slice(&files[REGISTRY]).unwrap();
    let previous: Value = serde_json::from_slice(&original[REGISTRY].0).unwrap();
    assert_eq!(registry["targets"]["first"], previous["targets"]["first"]);
    assert!(files.keys().all(|p| p == REGISTRY
        || p.starts_with("lean/targets/second/")
        || p.starts_with("lean/preparation/second/")));
    assert_eq!(original, saved);
    assert!(candidate_files(&original, &first, &packed(&first["audit"]), &revision, None).is_err());
    let mut altered = original.clone();
    altered
        .get_mut(".github/workflows/paper-proof.yml")
        .unwrap()
        .0
        .extend_from_slice(b"\nowner policy\n");
    assert!(candidate_files(&altered, &child, &audit, &revision, None).is_err());
    assert!(candidate_files(&original, &child, &audit, &"d".repeat(40), None).is_err());
    assert!(candidate_files(&original, &child, b"{}", &revision, None).is_err());
    let mut unsupported = child.clone();
    unsupported["audit"]["disposition"] = json!("revise");
    unsupported["audit_sha256"] = json!(sha(&packed(&unsupported["audit"])));
    assert!(candidate_files(
        &original,
        &unsupported,
        &packed(&unsupported["audit"]),
        &revision,
        None
    )
    .is_err());
}

#[test]
fn started_or_uncleaned_original_operations_cannot_supply_owner_admission_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Rehearsal::open(temp.path()).unwrap();
    let key = "a".repeat(64);
    let events=b"{\"type\":\"thread.started\",\"thread_id\":\"completed-original\"}\n{\"type\":\"turn.completed\"}\n";
    let request = json!({"profile":{"model":"gpt-6.2-sol","reasoning_effort":"high"}});
    let op = json!({"key":key,"phase":"awaiting_review","output_saved":true,"cleanup_complete":true,"output_sha256":sha(b"{}"),
        "request_serialized":legacy_json(&request,false,true),"request":request,"local_started":true,"local_exit_code":0,
        "local_receipt":{"thread_id":"completed-original","events_sha256":sha(events),"stderr_sha256":sha(b""),
            "model_requested":"gpt-6.2-sol","reasoning_effort_requested":"high"}});
    store
        .preserve(&op, &format!("paper-sources/{key}/events.jsonl"), events)
        .unwrap();
    store
        .preserve(&op, &format!("paper-sources/{key}/stderr.log"), b"")
        .unwrap();
    let packet = json!({"checkpoint":op,"output_utf8":"{}"});
    completed(&packet, &mut store).unwrap();
    for field in ["cleanup_complete", "output_saved", "local_started"] {
        let mut changed = packet.clone();
        changed["checkpoint"][field] = json!(false);
        assert!(completed(&changed, &mut store).is_err());
    }
    let mut changed = packet.clone();
    changed["checkpoint"]["local_receipt"]["events_sha256"] = json!("0".repeat(64));
    assert!(completed(&changed, &mut store).is_err());
    assert_eq!(store.get(&key).unwrap().unwrap(), packet["checkpoint"]);
}

#[test]
fn directory_publication_is_atomic_and_does_not_replace_an_existing_destination() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let destination = root.path().join("destination");
    atomic(&source.join("files/Target.lean"), b"Original target bytes").unwrap();
    fs::create_dir(&destination).unwrap();
    assert!(publish_directory(&source, &destination).is_err());
    assert!(source.join("files/Target.lean").is_file());
    assert!(fs::read_dir(&destination).unwrap().next().is_none());
    fs::remove_dir(&destination).unwrap();
    std::os::unix::fs::symlink(root.path().join("absent"), &destination).unwrap();
    assert!(
        !destination.exists(),
        "dangling symlink is not followed into a valid stage"
    );
    assert!(publish_directory(&source, &destination).is_err());
    assert!(fs::symlink_metadata(&destination)
        .unwrap()
        .file_type()
        .is_symlink());
    fs::remove_file(&destination).unwrap();
    publish_directory(&source, &destination).unwrap();
    assert!(!source.exists());
    assert_eq!(
        fs::read(destination.join("files/Target.lean")).unwrap(),
        b"Original target bytes"
    );
}

#[test]
fn owner_entry_rejects_dirty_or_untracked_checkout_before_reading_any_saved_work() {
    struct NoRead;
    impl crate::doi::Fetch for NoRead {
        fn fetch(&self, _: &str, _: usize) -> Result<Vec<u8>> {
            panic!("dirty checkout must fail before public source reads")
        }
    }
    let temporary = tempfile::tempdir().unwrap();
    let repo = temporary.path().join("paper");
    fs::create_dir(&repo).unwrap();
    cmd(&["git", "init", "-q", "-b", "main"], Some(&repo)).unwrap();
    atomic(&repo.join("source.md"), b"Original source").unwrap();
    cmd(&["git", "add", "source.md"], Some(&repo)).unwrap();
    cmd(
        &[
            "git",
            "-c",
            "user.name=Synthetic fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "Synthetic owner source",
        ],
        Some(&repo),
    )
    .unwrap();
    let store_root = temporary.path().join("checkpoints");
    let mut store = Rehearsal::open(&store_root).unwrap();
    let output = temporary.path().join("output");
    let revision = "c".repeat(40);
    for untracked in [false, true] {
        let path = repo.join(if untracked {
            "untracked.md"
        } else {
            "source.md"
        });
        atomic(&path, b"Unsaved owner work").unwrap();
        let error = stage(
            &Value::Null,
            &mut store,
            Request {
                repo: &repo,
                target: "add-zero",
                revision: &revision,
                output: &output,
                owner_pr: None,
            },
            &NoRead,
        )
        .unwrap_err();
        assert!(error.to_string().contains("preserve/commit source changes"));
        assert!(!output.exists());
        assert_eq!(fs::read(&path).unwrap(), b"Unsaved owner work");
        if untracked {
            fs::remove_file(path).unwrap();
        } else {
            atomic(&path, b"Original source").unwrap();
        }
    }
}

#[test]
fn retained_git_objects_on_unrelated_owner_history_do_not_pass_source_ancestry() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path();
    cmd(&["git", "init", "-q", "-b", "main"], Some(repo)).unwrap();
    let commit = |message: &str| {
        cmd(
            &[
                "git",
                "-c",
                "user.name=Synthetic fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-qm",
                message,
            ],
            Some(repo),
        )
        .unwrap();
        cmd(&["git", "rev-parse", "HEAD"], Some(repo)).unwrap()
    };
    let original = commit("Synthetic original owner history");
    let descendant = commit("Synthetic descendant owner history");
    ancestor(repo, &original, &original).unwrap();
    ancestor(repo, &original, &descendant).unwrap();
    cmd(
        &["git", "checkout", "-q", "--orphan", "rewritten"],
        Some(repo),
    )
    .unwrap();
    let unrelated = commit("Synthetic unrelated owner history");
    assert!(cmd(&["git", "cat-file", "-e", &original], Some(repo)).is_ok());
    let error = ancestor(repo, &original, &unrelated).unwrap_err();
    assert!(error.to_string().contains("must be an ancestor"));
    assert!(ancestor(repo, &descendant, &unrelated).is_err());
}
