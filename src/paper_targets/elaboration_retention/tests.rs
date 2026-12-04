//! Offline Git histories and the existing native reader. Receipts below are
//! explicitly synthetic transport data; these tests run no Lean or models.
use super::*;

fn commit(repo: &Path) -> String {
    git(repo, &["add", "."]).unwrap();
    git(
        repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "synthetic retention input",
        ],
    )
    .unwrap();
    git(repo, &["rev-parse", "HEAD"]).unwrap()
}

struct Reader {
    assets: BTreeMap<(String, String), Vec<u8>>,
    facts: BTreeMap<String, Value>,
    asset_reads: usize,
    api_reads: usize,
}
impl ProofReader for Reader {
    fn asset(&mut self, release: &Value, name: &str) -> Result<Vec<u8>> {
        self.asset_reads += 1;
        self.assets
            .get(&(s(&release["tag_name"]).into(), name.into()))
            .cloned()
            .ok_or_else(|| Error::Invalid("missing synthetic asset".into()))
    }
    fn api(&mut self, path: &str) -> Result<Value> {
        self.api_reads += 1;
        self.facts
            .get(path)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("unexpected synthetic read {path}")))
    }
    fn checker(&mut self, _: &Value) -> Result<bool> {
        unreachable!()
    }
}

fn release(
    reader: &mut Reader,
    repo: &str,
    revision: &str,
    registry: &Value,
    checked: &Path,
    run: u64,
) -> Value {
    let elaboration = json!({"schema":"mathesis.target-elaboration.v1","closed_prop_guard":true,
        "environment":read(&checked.join("environment.json")).unwrap(),
        "environment_files":read(&checked.join("environment-files.json")).unwrap(),
        "targets":object(&registry["targets"]).unwrap().iter().map(|(id,t)|(id,t["target_digest"].clone())).collect::<BTreeMap<_,_>>(),
        "checked_at":"2026-12-04T00:00:00Z"});
    let execution = json!({"workflow_id":9,"run_id":run,"run_attempt":2,
        "artifact_digest":format!("sha256:{}","1".repeat(64)),"run_url":format!("https://github.com/{repo}/actions/runs/{run}")});
    let record = json!({"schema":"mathesis.paper-elaboration-evidence.v1","repository":repo,
        "revision":revision,"harness_revision":registry["harness_revision"],
        "elaboration_sha256":sha(&packed(&elaboration)),"execution":execution});
    let tag = format!("paper-elaboration-{revision}");
    for (name, value) in [
        ("elaboration.json", elaboration),
        ("admission.json", record.clone()),
    ] {
        reader
            .assets
            .insert((tag.clone(), name.into()), packed(&value));
    }
    reader
        .facts
        .insert("actions/workflows/paper-proof.yml".into(), json!({"id":9}));
    reader.facts.insert(format!("actions/runs/{run}/attempts/2"), json!({"id":run,"run_attempt":2,
        "workflow_id":9,"event":"push","status":"completed","conclusion":"success","path":WORKFLOW,
        "head_sha":revision,"head_branch":"main","repository":{"full_name":repo},"html_url":execution["run_url"]}));
    reader.facts.insert(
        format!("actions/runs/{run}/attempts/2/jobs?per_page=100"),
        json!({"jobs":[{"name":"Paper contribution checks","conclusion":"success","steps":[
            {"name":"Extract target statements for maintenance validation","conclusion":"success"},
            {"name":"Preserve actual inputs and receipts","conclusion":"success"}]}]}),
    );
    reader.facts.insert(
        format!("actions/runs/{run}/artifacts?per_page=100"),
        json!({"artifacts":[]}),
    );
    json!({"tag_name":tag,"html_url":format!("https://github.com/{repo}/releases/tag/{tag}"),
        "author":{"login":"github-actions[bot]","type":"Bot"},"draft":false,"prerelease":false,
        "body":serde_json::to_string(&record).unwrap()})
}

fn exported(binary: &Path, repo: &Path, revision: &str, output: &Path) {
    harness_call(
        binary,
        &[
            "paper-targets",
            local_path(repo).unwrap(),
            revision,
            local_path(output).unwrap(),
        ],
    )
    .unwrap();
}

/// Called by the existing ignored native-history gate, so its existing CI
/// invocation also checks retention with the actual admitted helper.
pub(in crate::paper_targets) fn native_validation_inputs(binary: &Path, sources: &Path) {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]).unwrap();
    let fixture = sources.join("tests/fixtures/paper");
    atomic(
        &repo.join("source.md"),
        &fs::read(fixture.join("source.md")).unwrap(),
    )
    .unwrap();
    let source_revision = commit(&repo);
    harness_call(
        binary,
        &[
            "paper-init",
            local_path(&repo).unwrap(),
            "fixture/paper",
            "main",
            &"c".repeat(40),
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
        for name in ["proposal.json", "audit.json"] {
            atomic(
                &repo.join(format!("lean/preparation/{id}/{name}")),
                b"synthetic retained packet\n",
            )
            .unwrap();
        }
    }
    write(&repo.join(REGISTRY), &registry).unwrap();
    let ancestor = commit(&repo);
    atomic(&repo.join("collection.json"), b"{\"updated\":true}\n").unwrap();
    atomic(&repo.join(".mathesis/catalog-control.lock.json"), b"{}\n").unwrap();
    atomic(
        &repo.join("lean/README.md"),
        b"Updated human instructions\n",
    )
    .unwrap();
    let intermediate = commit(&repo);
    atomic(&repo.join("README.md"), b"Updated paper navigation\n").unwrap();
    let current = commit(&repo);
    let checked = temp.path().join("current-export");
    exported(binary, &repo, &current, &checked);
    let original = temp.path().join("original-export");
    check_inputs(
        binary, &repo, &current, &ancestor, &registry, &checked, &original,
    )
    .unwrap();
    assert_eq!(
        export_inputs(&checked).unwrap(),
        export_inputs(&original).unwrap()
    );

    let mut reader = Reader {
        assets: BTreeMap::new(),
        facts: BTreeMap::new(),
        asset_reads: 0,
        api_reads: 0,
    };
    let old = release(
        &mut reader,
        "fixture/paper",
        &ancestor,
        &registry,
        &checked,
        21,
    );
    let near = release(
        &mut reader,
        "fixture/paper",
        &intermediate,
        &registry,
        &checked,
        22,
    );
    let original_assets = reader.assets.clone();
    for releases in [
        vec![old.clone(), near.clone()],
        vec![near.clone(), old.clone()],
    ] {
        let destination = tempfile::tempdir().unwrap();
        let mut candidates = candidates(&repo, &current, &releases).unwrap();
        assert_eq!(candidates.rows.len(), 2);
        assert_eq!(candidates.rows[0].revision, intermediate);
        assert_eq!(candidates.rows[1].revision, ancestor);
        let mut location_reads = Vec::new();
        let strict = RepositoryOrigin::strict("fixture/paper");
        macro_rules! project {
            ($row:expr, $owner:expr) => {
                project_with(
                    &mut candidates,
                    $row,
                    |revision, release| {
                        checked_candidate_with(
                            &mut reader,
                            binary,
                            &repo,
                            &strict,
                            &current,
                            &registry,
                            &checked,
                            revision,
                            release,
                            destination.path(),
                            |revision| {
                                location_reads.push(revision.to_owned());
                                Ok(strict.clone())
                            },
                        )
                    },
                    $owner,
                )
                .unwrap()
            };
        }
        let initial_reads = (reader.asset_reads, reader.api_reads);
        let mut row = json!({"id":"add-zero","identity":"fixture/paper/add-zero","registry_revision":current,
            "registry_sha256":sha(&fs::read(repo.join(REGISTRY)).unwrap()),"proofs":[],"state":"preparing"});
        let initial = row.clone();
        assert!(project!(&mut row, |_| Ok(
            json!({"synthetic_owner":"admitted"})
        )));
        assert_eq!(row["registry_revision"], intermediate);
        assert_eq!(row["elaboration"]["record"]["revision"], intermediate);
        assert_ne!(row["elaboration"]["record"]["revision"], current);
        assert_eq!(row["target_url"], format!("https://github.com/fixture/paper/blob/{intermediate}/lean/targets/add-zero/Target.lean"));
        assert_eq!(row["proofs"], json!([]));
        assert_eq!(row["state"], "preparing");
        assert_eq!(location_reads, vec![intermediate.clone()]);
        assert_eq!(reader.asset_reads, initial_reads.0 + 2);
        assert_eq!(reader.api_reads, initial_reads.1 + 4);
        // A nearer candidate's elaboration may be valid while that target's
        // original owner admission is unavailable. Check the older candidate.
        let mut older = initial.clone();
        let mut attempted = Vec::new();
        assert!(project!(&mut older, |candidate| {
            attempted.push(candidate.revision.clone());
            ensure(
                candidate.revision == ancestor,
                "nearest owner admission unavailable",
            )?;
            Ok(json!({"synthetic_owner":"older-admission"}))
        }));
        assert_eq!(attempted, vec![intermediate.clone(), ancestor.clone()]);
        assert_eq!(older["registry_revision"], ancestor);
        assert_eq!(older["elaboration"]["record"]["revision"], ancestor);
        assert_eq!(
            older["admission"]["owner_admission"]["synthetic_owner"],
            "older-admission"
        );
        assert_eq!(older["proofs"], json!([]));
        assert_eq!(location_reads, attempted);
        assert_eq!(reader.asset_reads, initial_reads.0 + 4);
        assert_eq!(reader.api_reads, initial_reads.1 + 8);
        let mut held = initial.clone();
        assert!(!project!(&mut held, |_| Err(Error::Invalid(
            "all original owner admissions unavailable".into()
        ))));
        assert_eq!(
            held, initial,
            "all-failed retention must preserve the current held row"
        );
        let mut independent = initial;
        independent["id"] = json!("zero-equals-one");
        independent["identity"] = json!("fixture/paper/zero-equals-one");
        assert!(project!(&mut independent, |_| Ok(
            json!({"synthetic_owner":"independent-target"})
        )));
        assert_eq!(independent["registry_revision"], intermediate);
        assert_eq!(location_reads, attempted);
        assert_eq!(reader.asset_reads, initial_reads.0 + 4);
        assert_eq!(reader.api_reads, initial_reads.1 + 8);
    }
    assert_eq!(reader.assets, original_assets);

    // A current location packet is never repurposed for an older revision;
    // missing historical enrollment/authentication keeps the candidate held.
    let destination = tempfile::tempdir().unwrap();
    let mut candidates = candidates(&repo, &current, &[old.clone()]).unwrap();
    let mut row = json!({"id":"add-zero","registry_revision":current});
    assert!(!project_with(
        &mut candidates,
        &mut row,
        |revision, release| {
            checked_candidate_with(
                &mut reader,
                binary,
                &repo,
                &RepositoryOrigin::strict("fixture/paper"),
                &current,
                &registry,
                &checked,
                revision,
                release,
                destination.path(),
                |_| Err(Error::Invalid("original location not admitted".into())),
            )
        },
        |_| unreachable!()
    )
    .unwrap());

    for path in [
        REGISTRY,
        "source.md",
        "lean/targets/add-zero/Target.lean",
        "lean/environment/lean-toolchain",
        "lean/preparation/add-zero/proposal.json",
        "lean/preparation/add-zero/audit.json",
        WORKFLOW,
        ".github/workflows/paper-publish.yml",
        CONTINUITY_PATH,
    ] {
        git(&repo, &["checkout", "-q", "--detach", &current]).unwrap();
        let previous = fs::read(repo.join(path)).unwrap_or_default();
        let mut changed = previous;
        changed.extend_from_slice(b"\nchanged validation input\n");
        atomic(&repo.join(path), &changed).unwrap();
        let head = commit(&repo);
        let output = tempfile::tempdir().unwrap();
        assert!(
            check_inputs(
                binary,
                &repo,
                &head,
                &ancestor,
                &registry,
                &checked,
                &output.path().join("exports")
            )
            .is_err(),
            "accepted changed {path}"
        );
    }
    git(&repo, &["checkout", "-q", "--detach", &current]).unwrap();
    let target = repo.join("lean/targets/add-zero/Target.lean");
    fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
    let mode = commit(&repo);
    assert_ne!(
        validation_inputs(&repo, &ancestor, &registry).unwrap(),
        validation_inputs(&repo, &mode, &registry).unwrap()
    );
    git(&repo, &["checkout", "-q", "--detach", &current]).unwrap();
    fs::remove_file(&target).unwrap();
    symlink("../../README.md", &target).unwrap();
    let kind = commit(&repo);
    assert_ne!(
        validation_inputs(&repo, &ancestor, &registry).unwrap(),
        validation_inputs(&repo, &kind, &registry).unwrap()
    );
    git(&repo, &["checkout", "-q", "--detach", &current]).unwrap();
    atomic(
        &checked.join("add-zero.lean"),
        b"changed exported proposition",
    )
    .unwrap();
    let output = tempfile::tempdir().unwrap();
    assert!(check_inputs(
        binary,
        &repo,
        &current,
        &ancestor,
        &registry,
        &checked,
        &output.path().join("exports")
    )
    .is_err());
    git(&repo, &["checkout", "-q", "--orphan", "unrelated"]).unwrap();
    let unrelated = commit(&repo);
    let output = tempfile::tempdir().unwrap();
    assert!(check_inputs(
        binary,
        &repo,
        &unrelated,
        &ancestor,
        &registry,
        &checked,
        &output.path().join("exports")
    )
    .is_err());
    println!("native metadata-only elaboration retention and changed-input refusals: passed");
}

pub(in crate::paper_targets) fn native_enrolled_retention(
    binary: &Path,
    checkout: &Path,
    registry: &Value,
    packet: &Value,
) {
    let enrolled = s(&packet["checked_revision"]);
    atomic(
        &checkout.join("collection.json"),
        b"{\"synthetic_metadata_refresh\":true}\n",
    )
    .unwrap();
    let current = commit(checkout);
    let mut current_packet = packet.clone();
    current_packet["checked_revision"] = json!(current);
    current_packet["comparison"]["url"] = json!(format!(
        "https://api.github.com/repos/{}/compare/{enrolled}...{current}",
        s(&packet["repository"]["full_name"])
    ));
    let origin = location::authenticated_fixture(binary, &current_packet).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let checked = temp.path().join("current-targets");
    exported(binary, checkout, &current, &checked);
    let mut reader = Reader {
        assets: BTreeMap::new(),
        facts: BTreeMap::new(),
        asset_reads: 0,
        api_reads: 0,
    };
    let release = release(
        &mut reader,
        origin.current(),
        enrolled,
        registry,
        &checked,
        31,
    );
    reader.facts.get_mut("actions/runs/31/attempts/2").unwrap()["repository"] =
        packet["repository"].clone();
    let original_assets = reader.assets.clone();
    let retained = checked_candidate_with(
        &mut reader,
        binary,
        checkout,
        &origin,
        &current,
        registry,
        &checked,
        enrolled,
        &release,
        temp.path(),
        |revision| {
            ensure(
                revision == enrolled,
                "unexpected historical fixture revision",
            )?;
            location::authenticated_fixture(binary, packet)
        },
    )
    .unwrap();
    let mut row = json!({"id":"add-zero","identity":format!("{}/add-zero", origin.origin()),
        "registry_revision":current,"proofs":[]});
    origin.project(&mut row).unwrap();
    retained.project(&mut row).unwrap();
    assert_eq!(row["registry_revision"], enrolled);
    assert_eq!(row["repository_location"], *packet);
    assert_eq!(
        row["repository_location"]["checked_revision"],
        row["elaboration"]["record"]["revision"]
    );
    assert_eq!(reader.assets, original_assets);

    // Historical location is separately authenticated at R.
    let output = tempfile::tempdir().unwrap();
    assert!(checked_candidate_with(
        &mut reader,
        binary,
        checkout,
        &origin,
        &current,
        registry,
        &checked,
        enrolled,
        &release,
        output.path(),
        |_| Ok(origin.clone()),
    )
    .is_err());
    let mut rejected = packet.clone();
    rejected["owner_permission"]["permission"] = json!("write");
    let output = tempfile::tempdir().unwrap();
    assert!(checked_candidate_with(
        &mut reader,
        binary,
        checkout,
        &origin,
        &current,
        registry,
        &checked,
        enrolled,
        &release,
        output.path(),
        |_| location::authenticated_fixture(binary, &rejected),
    )
    .is_err());
    git(checkout, &["checkout", "-q", "--detach", enrolled]).unwrap();
    println!("native authenticated ancestor location retained without H/R relabelling: passed");
}

#[test]
fn git_closure_preserves_modes_and_ignores_human_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]).unwrap();
    let registry = json!({"targets":{"example":{"source":{"path":"source.tex"}}}});
    for path in [
        REGISTRY,
        "source.tex",
        WORKFLOW,
        ".github/workflows/paper-publish.yml",
        "lean/targets/example/Target.lean",
        "lean/preparation/example/proposal.json",
        "lean/preparation/example/audit.json",
        "lean/environment/lean-toolchain",
    ] {
        atomic(&repo.join(path), b"synthetic input\n").unwrap();
    }
    let before = commit(repo);
    atomic(&repo.join("collection.json"), b"updated metadata\n").unwrap();
    atomic(&repo.join("lean/README.md"), b"updated guide\n").unwrap();
    let after = commit(repo);
    assert_eq!(
        validation_inputs(repo, &before, &registry).unwrap(),
        validation_inputs(repo, &after, &registry).unwrap()
    );
    atomic(
        &repo.join("lean/environment/extra"),
        b"unexpected foundation file",
    )
    .unwrap();
    let changed = commit(repo);
    assert_ne!(
        validation_inputs(repo, &before, &registry).unwrap(),
        validation_inputs(repo, &changed, &registry).unwrap()
    );
}
