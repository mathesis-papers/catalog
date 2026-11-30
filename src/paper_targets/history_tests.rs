//! Production evidence-adapter replay with synthetic GitHub responses and an
//! actual native plan reconstruction. No mathematical verification or credit.
use super::*;

struct Captured {
    assets: BTreeMap<String, Vec<u8>>,
    responses: BTreeMap<String, Value>,
    checker: Value,
}
impl ProofReader for Captured {
    fn asset(&mut self, _: &Value, name: &str) -> Result<Vec<u8>> {
        self.assets
            .get(name)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("missing {name}")))
    }
    fn api(&mut self, path: &str) -> Result<Value> {
        self.responses
            .get(path)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("unexpected read {path}")))
    }
    fn checker(&mut self, revision: &Value) -> Result<bool> {
        Ok(*revision == self.checker)
    }
}

fn commit(repo: &Path) -> String {
    git(repo, &["add", "."]).unwrap();
    git(
        repo,
        &[
            "-c",
            "user.name=Synthetic fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "synthetic evidence replay",
        ],
    )
    .unwrap();
    git(repo, &["rev-parse", "HEAD"]).unwrap()
}

#[test]
#[ignore = "requires the caller's native harness binary and source fixtures; runs no Lean"]
fn original_release_survives_unmerged_reading_checker_and_environment_maintenance() {
    let binary = harness().unwrap();
    let sources = PathBuf::from(
        std::env::var_os("MATHESIS_PROOF_HARNESS_SOURCE").expect("harness source fixtures"),
    );
    let fixture = sources.join("tests/fixtures/paper");
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]).unwrap();
    atomic(
        &repo.join("source.md"),
        &fs::read(fixture.join("source.md")).unwrap(),
    )
    .unwrap();
    let source_revision = commit(repo);
    let repo_name = "fixture/paper";
    let checker = "c".repeat(40);
    harness_call(
        &binary,
        &[
            "paper-init",
            local_path(repo).unwrap(),
            repo_name,
            "main",
            &checker,
            "mathlib",
        ],
    )
    .unwrap();
    let mut registry = read(&fixture.join("targets.json")).unwrap();
    for (id, target) in registry["targets"].as_object_mut().unwrap() {
        target["source"]["revision"] = json!(source_revision);
        atomic(
            &repo.join(format!("lean/targets/{id}/Target.lean")),
            &fs::read(fixture.join(format!("{id}.lean"))).unwrap(),
        )
        .unwrap();
    }
    write(&repo.join(REGISTRY), &registry).unwrap();
    let base = commit(repo);
    atomic(
        &repo.join("lean/proofs/add-zero/Solution.lean"),
        &fs::read(fixture.join("proof.lean")).unwrap(),
    )
    .unwrap();
    let head = commit(repo);
    // Keep the proof unmerged: subsequent maintenance descends from its base.
    git(repo, &["checkout", "-q", "--detach", &base]).unwrap();
    let event = json!({"number":7,"repository":{"full_name":repo_name,"default_branch":"main"},
        "pull_request":{"number":7,"base":{"sha":base,"ref":"main","repo":{"full_name":repo_name}},
        "head":{"sha":head},"user":{"id":42,"login":"fixture-contributor"}}});
    let evidence_dir = tempfile::tempdir().unwrap();
    let event_path = evidence_dir.path().join("event.json");
    let plan_path = evidence_dir.path().join("plan.json");
    write(&event_path, &event).unwrap();
    harness_call(
        &binary,
        &[
            "paper-history-plan",
            local_path(repo).unwrap(),
            local_path(&event_path).unwrap(),
            &checker,
            local_path(&plan_path).unwrap(),
        ],
    )
    .unwrap();
    let plan = read(&plan_path).unwrap();
    let shard = &plan["shards"][0];
    // The transport fixture uses the native comparator/receipt shape, never a
    // claimed hosted Lean execution. paper-aggregate checks all exact bindings.
    let solution_hash = sha(s(&shard["verification"]["solution"]).as_bytes());
    let toolchain = format!(
        "{}, Mathlib {}",
        s(&registry["environment"]["lean_toolchain"]),
        s(&registry["environment"]["mathlib_revision"])
    );
    let kernel = b"synthetic original comparator transcript\n";
    let checked = "2026-11-30T00:00:00Z";
    let receipt = json!({"schema":"mathesis.paper-contribution.v1","identity":plan["identity"],"target":"add-zero",
        "kind":"written-result","source":shard["target"]["source"],"input_digest":shard["input_digest"],
        "receipt":{"verdict":"proved","reason":"synthetic transport fixture","target_digest":shard["target"]["target_digest"],
        "solution_digest":solution_hash,"toolchain":toolchain,"axioms":[],"checked_at":checked,"duration":1,"used_constants":[],"library_use":null},
        "comparison":{"backend":"lean-lake-comparator.v1","sandboxed":true,"lean_kernel":true,"nanoda":true,
        "target_digest":shard["target"]["target_digest"],"solution_digest":solution_hash,"toolchain":toolchain,
        "permitted_axioms":["propext","Classical.choice","Quot.sound"],"report_digest":sha(kernel)}});
    let execution = json!({"run_id":21,"run_attempt":1,"workflow_id":9,"run_url":format!("https://github.com/{repo_name}/actions/runs/21"),"artifact_digest":format!("sha256:{}","1".repeat(64))});
    let record = json!({"schema":"mathesis.paper-accepted-proof.v1","contribution":receipt,"outcome":"proved","execution":execution});
    let tag = format!("paper-proof-pr-7-{head}");
    let release = json!({"author":{"login":"github-actions[bot]","type":"Bot"},"draft":false,"prerelease":false,
        "tag_name":tag,"html_url":format!("https://github.com/{repo_name}/releases/tag/{tag}"),"body":serde_json::to_string(&record).unwrap()});
    let mut captured = Captured {
        assets: BTreeMap::from([
            ("plan.json".into(), fs::read(&plan_path).unwrap()),
            ("receipt.json".into(), packed(&receipt)),
            ("record.json".into(), packed(&record)),
            ("kernel.log".into(), kernel.to_vec()),
        ]),
        responses: BTreeMap::from([
            ("actions/workflows/paper-proof.yml".into(), json!({"id":9})),
            (
                "actions/runs/21/attempts/1".into(),
                json!({"workflow_id":9,"id":21,"run_attempt":1,"event":"pull_request_target",
            "conclusion":"success","status":"completed","path":WORKFLOW,"head_sha":head,"repository":{"full_name":repo_name},"html_url":execution["run_url"]}),
            ),
            (
                "actions/runs/21/attempts/1/jobs?per_page=100".into(),
                json!({"jobs":[{"name":"Paper contribution checks","conclusion":"success","steps":[
            {"name":"Read candidate Git objects and select the target","conclusion":"success"},
            {"name":"Check the exact proof in the offline sandbox","conclusion":"success"},
            {"name":"Preserve actual inputs and receipts","conclusion":"success"}]}]}),
            ),
            (
                "actions/runs/21/artifacts?per_page=100".into(),
                json!({"artifacts":[]}),
            ),
            (
                "pulls/7".into(),
                json!({"number":7,"state":"open","merged":false,"author_association":"MEMBER",
            "base":{"repo":{"full_name":repo_name},"ref":"main"},"user":{"id":42,"login":"fixture-contributor","type":"User"}}),
            ),
        ]),
        checker: json!(checker),
    };
    let original = verified_release_with(
        &mut captured,
        &binary,
        repo,
        repo_name,
        "main",
        &registry,
        &release,
    )
    .unwrap()
    .1;
    let original_assets = captured.assets.clone();
    // Ordinary account rename: authenticate the same durable ID, reproduce
    // the original native plan, and expose current provider facts separately.
    captured.responses.get_mut("pulls/7").unwrap()["user"]["login"] = json!("renamed-contributor");
    let renamed = verified_release_with(
        &mut captured,
        &binary,
        repo,
        repo_name,
        "main",
        &registry,
        &release,
    )
    .unwrap()
    .1;
    let mut expected = original.clone();
    expected["github_user"]["login"] = json!("renamed-contributor");
    assert_eq!(renamed, expected);
    assert_eq!(renamed["contributor"]["login"], "fixture-contributor");
    assert_eq!(captured.assets, original_assets);
    captured.responses.get_mut("pulls/7").unwrap()["user"]["id"] = json!(99);
    assert!(verified_release_with(
        &mut captured,
        &binary,
        repo,
        repo_name,
        "main",
        &registry,
        &release,
    )
    .unwrap_err()
    .to_string()
    .contains("proof author or PR identity differs"));
    captured.responses.get_mut("pulls/7").unwrap()["user"] =
        json!({"id":42,"login":"fixture-contributor","type":"User"});
    let alternate = tempfile::tempdir().unwrap();
    harness_call(
        &binary,
        &[
            "paper-init",
            local_path(alternate.path()).unwrap(),
            repo_name,
            "main",
            &checker,
            "trureturing",
        ],
    )
    .unwrap();
    let alternate_environment =
        read(&alternate.path().join(REGISTRY)).unwrap()["environment"].clone();
    for update in ["reading", "checker", "environment"] {
        let mut current = registry.clone();
        match update {
            "reading" => {
                current["targets"]["add-zero"]["reading"]["zh"]["title"] = json!("修订后的标题");
            }
            "checker" => {
                current["harness_revision"] = json!("d".repeat(40));
            }
            _ => {
                current["environment"] = alternate_environment.clone();
            }
        }
        let preserved = verified_release_with(
            &mut captured,
            &binary,
            repo,
            repo_name,
            "main",
            &current,
            &release,
        )
        .unwrap()
        .1;
        assert_eq!(preserved, original, "{update}");
        let mut row = json!({"kind":"written_result","state":"ready","contribution_url":"would reopen","proofs":[preserved]});
        assert!(settle_proofs(&mut row));
        assert_eq!(row["state"], "verified");
        assert!(row["contribution_url"].is_null());
        assert_eq!(captured.assets, original_assets);
    }
    let mut changed = registry.clone();
    changed["targets"]["add-zero"]["target_digest"] = json!("e".repeat(64));
    assert!(verified_release_with(
        &mut captured,
        &binary,
        repo,
        repo_name,
        "main",
        &changed,
        &release
    )
    .is_err());
    captured.checker = json!("f".repeat(40));
    assert!(verified_release_with(
        &mut captured,
        &binary,
        repo,
        repo_name,
        "main",
        &registry,
        &release
    )
    .is_err());
    captured.checker = json!(checker);
    captured
        .responses
        .get_mut("actions/runs/21/attempts/1")
        .unwrap()["head_sha"] = json!(base);
    assert!(verified_release_with(
        &mut captured,
        &binary,
        repo,
        repo_name,
        "main",
        &registry,
        &release
    )
    .is_err());
}
