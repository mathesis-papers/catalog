//! Production evidence-adapter replay with synthetic GitHub responses and an
//! actual native plan reconstruction. No mathematical verification or credit.
use super::*;

#[derive(Clone)]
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
    super::elaboration_retention::tests::native_validation_inputs(&binary, &sources);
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
        &RepositoryOrigin::strict(repo_name),
        "main",
        &registry,
        &release,
    )
    .unwrap()
    .1;
    let original_assets = captured.assets.clone();
    repository_location_history(
        &binary, repo, repo_name, &base, &registry, &release, &captured, &original,
    );
    // Ordinary account rename: authenticate the same durable ID, reproduce
    // the original native plan, and expose current provider facts separately.
    captured.responses.get_mut("pulls/7").unwrap()["user"]["login"] = json!("renamed-contributor");
    let renamed = verified_release_with(
        &mut captured,
        &binary,
        repo,
        &RepositoryOrigin::strict(repo_name),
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
        &RepositoryOrigin::strict(repo_name),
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
            &RepositoryOrigin::strict(repo_name),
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
        &RepositoryOrigin::strict(repo_name),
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
        &RepositoryOrigin::strict(repo_name),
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
        &RepositoryOrigin::strict(repo_name),
        "main",
        &registry,
        &release
    )
    .is_err());
}

/// Actual owning paper-location -> catalog historical read -> native original
/// plan/aggregate, for both a pre-enrollment proof and a later continuity plan.
#[allow(clippy::too_many_arguments)]
fn repository_location_history(
    binary: &Path,
    checkout: &Path,
    old: &str,
    anchor: &str,
    registry: &Value,
    release: &Value,
    captured: &Captured,
    original: &Value,
) {
    let current = "fixture/10.5281-zenodo.123-readable-paper";
    let mut packet: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/paper-targets/repository-location.json"
    ))
    .unwrap();
    let registry_bytes = fs::read(checkout.join(REGISTRY)).unwrap();
    packet["continuity"]["origin_repository"] = json!(old);
    packet["continuity"]["current_repository"] = json!(current);
    packet["continuity"]["anchor_revision"] = json!(anchor);
    packet["continuity"]["anchor_registry_sha256"] = json!(sha(&registry_bytes));
    let continuity = String::from_utf8(packed(&packet["continuity"])).unwrap();
    atomic(
        &checkout.join("lean/repository-continuity.json"),
        continuity.as_bytes(),
    )
    .unwrap();
    let enrolled = commit(checkout);
    git(checkout, &["branch", "-f", "main", &enrolled]).unwrap();
    packet["repository"]["full_name"] = json!(current);
    packet["owner_pr"]["base"]["repo"]["full_name"] = json!(current);
    packet["owner_pr"]["base"]["sha"] = json!(anchor);
    packet["owner_pr"]["head"]["sha"] = json!(enrolled);
    packet["owner_pr"]["merge_commit_sha"] = json!(enrolled);
    packet["head_continuity"] = json!(continuity);
    packet["merged_continuity"] = packet["head_continuity"].clone();
    packet["anchor_registry"] = json!(String::from_utf8(registry_bytes.clone()).unwrap());
    packet["head_registry"] = packet["anchor_registry"].clone();
    packet["checked_revision"] = json!(enrolled);
    packet["comparison"]["merge_base_commit"]["sha"] = json!(enrolled);
    packet["comparison"]["base_commit"]["sha"] = json!(enrolled);
    packet["comparison"]["url"] = json!(format!(
        "https://api.github.com/repos/{current}/compare/{enrolled}...{enrolled}"
    ));
    let origin = location::authenticated_fixture(binary, &packet).unwrap();
    super::elaboration_retention::tests::native_enrolled_retention(
        binary, checkout, registry, &packet,
    );
    let preserved = files(checkout, &[".git"]).unwrap();
    let location_files = tempfile::tempdir().unwrap();
    let location_path = location_files.path().join("location.json");
    write(&location_path, &packet).unwrap();
    for _ in 0..2 {
        harness_call(
            binary,
            &[
                "paper-init-at-location",
                local_path(checkout).unwrap(),
                local_path(&location_path).unwrap(),
                "main",
                s(&registry["harness_revision"]),
                "mathlib",
            ],
        )
        .unwrap();
        // Reinstall with the original checker/profile, preserving all installed
        // registry, source, target, environment, guide and workflow bytes.
        assert_eq!(files(checkout, &[".git"]).unwrap(), preserved);
    }
    let mut recovered = captured.clone();
    recovered
        .responses
        .get_mut("actions/runs/21/attempts/1")
        .unwrap()["repository"] = packet["repository"].clone();
    recovered
        .responses
        .get_mut("actions/runs/21/attempts/1")
        .unwrap()["html_url"] = json!(format!("https://github.com/{current}/actions/runs/21"));
    recovered.responses.get_mut("pulls/7").unwrap()["base"]["repo"] = packet["repository"].clone();
    let mut current_release = release.clone();
    current_release["html_url"] = json!(format!(
        "https://github.com/{current}/releases/tag/{}",
        s(&release["tag_name"])
    ));
    for _ in 0..2 {
        let proof = verified_release_with(
            &mut recovered,
            binary,
            checkout,
            &origin,
            "main",
            registry,
            &current_release,
        )
        .unwrap()
        .1;
        assert_eq!(&proof, original);
        assert_eq!(recovered.assets, captured.assets);
        assert_eq!(fs::read(checkout.join(REGISTRY)).unwrap(), registry_bytes);
    }
    recovered.responses.get_mut("pulls/7").unwrap()["base"]["repo"]["id"] = json!(999);
    assert!(verified_release_with(
        &mut recovered,
        binary,
        checkout,
        &origin,
        "main",
        registry,
        &current_release
    )
    .is_err());

    let old_plan: Value = serde_json::from_slice(&captured.assets["plan.json"]).unwrap();
    let old_head = s(&old_plan["identity"]["head"]);
    let solution = git(
        checkout,
        &[
            "show",
            &format!("{old_head}:lean/proofs/add-zero/Solution.lean"),
        ],
    )
    .unwrap();
    atomic(
        &checkout.join("lean/proofs/add-zero/Solution.lean"),
        format!("{solution}\n").as_bytes(),
    )
    .unwrap();
    let head = commit(checkout);
    for number in [7, 8] {
        let event = json!({"number":number,"repository":packet["repository"],"pull_request":{"number":number,
        "base":{"sha":enrolled,"ref":"main","repo":packet["repository"]},"head":{"sha":head},
        "user":{"id":42,"login":"fixture-contributor"}}});
        let temp = tempfile::tempdir().unwrap();
        let event_file = temp.path().join("event.json");
        let plan_file = temp.path().join("plan.json");
        write(&event_file, &event).unwrap();
        harness_call(
            binary,
            &[
                "paper-history-plan",
                local_path(checkout).unwrap(),
                local_path(&event_file).unwrap(),
                s(&registry["harness_revision"]),
                local_path(&plan_file).unwrap(),
            ],
        )
        .unwrap();
        let plan = read(&plan_file).unwrap();
        assert_eq!(plan["repository_continuity"], packet["continuity"]);
        assert_ne!(
            plan["shards"][0]["input_digest"],
            old_plan["shards"][0]["input_digest"]
        );
        let mut receipt: Value = serde_json::from_slice(&captured.assets["receipt.json"]).unwrap();
        receipt["identity"] = plan["identity"].clone();
        receipt["input_digest"] = plan["shards"][0]["input_digest"].clone();
        receipt["receipt"]["checked_at"] = json!("2026-12-01T00:00:00Z");
        let solution_hash = json!(sha(
            s(&plan["shards"][0]["verification"]["solution"]).as_bytes()
        ));
        receipt["receipt"]["solution_digest"] = solution_hash.clone();
        receipt["comparison"]["solution_digest"] = solution_hash;
        let mut record: Value = serde_json::from_slice(&captured.assets["record.json"]).unwrap();
        record["contribution"] = receipt.clone();
        record["execution"]["run_id"] = json!(22);
        record["execution"]["run_url"] =
            json!(format!("https://github.com/{current}/actions/runs/22"));
        let tag = format!("paper-proof-pr-{number}-{head}");
        let mut later_release = release.clone();
        later_release["tag_name"] = json!(tag);
        later_release["html_url"] =
            json!(format!("https://github.com/{current}/releases/tag/{tag}"));
        later_release["body"] = json!(serde_json::to_string(&record).unwrap());
        let mut later = captured.clone();
        later
            .assets
            .insert("plan.json".into(), fs::read(plan_file).unwrap());
        later.assets.insert("receipt.json".into(), packed(&receipt));
        later.assets.insert("record.json".into(), packed(&record));
        later.responses = captured
            .responses
            .iter()
            .map(|(key, value)| {
                (
                    key.replace("runs/21", "runs/22")
                        .replace("pulls/7", &format!("pulls/{number}")),
                    value.clone(),
                )
            })
            .collect();
        let run = later
            .responses
            .get_mut("actions/runs/22/attempts/1")
            .unwrap();
        run["id"] = json!(22);
        run["head_sha"] = json!(head);
        run["repository"] = packet["repository"].clone();
        run["html_url"] = record["execution"]["run_url"].clone();
        let pr = later.responses.get_mut(&format!("pulls/{number}")).unwrap();
        pr["number"] = json!(number);
        pr["base"]["repo"] = packet["repository"].clone();
        let later_assets = later.assets.clone();
        for _ in 0..2 {
            let proof = verified_release_with(
                &mut later,
                binary,
                checkout,
                &origin,
                "main",
                registry,
                &later_release,
            )
            .unwrap()
            .1;
            assert_eq!(proof["original_receipt"], receipt);
            assert_eq!(
                proof["pull_url"],
                format!("https://github.com/{current}/pull/{number}")
            );
            assert_eq!(later.assets, later_assets);
            // Every head is reconstructed and aggregated by the actual native
            // checker above. Same-PR historical releases remain permanent, while
            // the feed retains one exact original contribution in any list order.
            let mut checked = proof_lineage::ProofLineages::default();
            for candidate in [proof.clone(), original.clone(), proof.clone()] {
                checked.insert("add-zero".into(), candidate).unwrap();
            }
            let proofs: Vec<_> = checked.into_proofs().map(|(_, proof)| proof).collect();
            assert_eq!(proofs.len(), if number == 7 { 1 } else { 2 });
            assert_eq!(proofs[0], *original);
            let mut row = json!({"kind":"written_result","proofs":proofs});
            assert!(settle_proofs(&mut row));
            assert_eq!(row["state"], "verified");
            assert_eq!(row["proofs"][0], *original);
        }
    }
}
