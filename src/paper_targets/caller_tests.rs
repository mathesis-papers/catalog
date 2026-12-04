//! Complete caller fixtures. External commands return captured bytes, not a
//! second continuity policy. The admitted owning-adapter/history gates remain
//! separate native CI opt-ins; these tests run no Git, Lean or live provider.
use super::*;
use std::{
    cell::RefCell,
    io::Write,
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

thread_local! {
    static PUBLIC_BASE: RefCell<Option<String>> = const { RefCell::new(None) };
}

// Only this module's test thread redirects public reads, after the production
// caller has constructed/validated the original URL. No shipped HTTP policy or
// credential origin is changed, and unrelated parallel tests retain real URLs.
pub(super) fn public_url(url: &str) -> String {
    PUBLIC_BASE.with(|base| {
        base.borrow().as_ref().map_or_else(
            || url.to_owned(),
            |base| format!("{base}/public/{}", url.strip_prefix("https://").unwrap()),
        )
    })
}

fn executable(path: &Path, script: &str) {
    atomic(path, script.as_bytes()).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[test]
fn ordinary_intake_and_complete_external_discovery_preserve_original_evidence() {
    for scenario in [
        "ordinary",
        "enrolled",
        "renamed",
        "destination-association",
        "missing-continuity",
        "foreign-provider",
        "foreign-association",
        "stale-revision",
        "changed-continuity",
        "changed-registry",
        "missing-owner",
        "missing-credential",
        "missing-metadata",
        "proof-heads",
        "proof-old-missing",
        "proof-old-missing-preserved",
        "proof-new-missing",
        "proof-unknown-missing",
        "proof-pages-missing",
        "retention-good",
        "retention-owner-missing",
        "retention-ancestor-owner-missing",
        "retention-policy-missing",
        "retention-solution-preserved",
        "retention-proof-missing",
        "retention-pages-missing",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "paper_targets::caller_tests::isolated_caller_fixture",
                "--nocapture",
            ])
            .env("MATHESIS_CALLER_FIXTURE", temp.path())
            .env("MATHESIS_CALLER_SCENARIO", scenario)
            .env("MATHESIS_PAPER_SOURCE_TOKEN", "fixture-only")
            .env("MATHESIS_PAPER_SOURCE_APP_ID", "")
            .env("MATHESIS_PAPER_SOURCE_APP_INSTALLATION_ID", "")
            .env("MATHESIS_PAPER_SOURCE_APP_PRIVATE_KEY", "")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{scenario}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        println!("caller fixture {scenario}: passed");
    }
}

#[test]
fn isolated_caller_fixture() {
    let Some(root) = std::env::var_os("MATHESIS_CALLER_FIXTURE") else {
        return;
    };
    let root = PathBuf::from(root);
    let scenario = std::env::var("MATHESIS_CALLER_SCENARIO").unwrap();
    let retention = scenario.starts_with("retention-");
    let multiple_heads = scenario.starts_with("proof-");
    let interrupted = multiple_heads && scenario != "proof-heads";
    let fixture: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/paper-targets/inputs.json"
    ))
    .unwrap();
    let mut packet: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/paper-targets/repository-location.json"
    ))
    .unwrap();
    let old = s(&packet["continuity"]["origin_repository"]).to_owned();
    let destination = s(&packet["continuity"]["current_repository"]).to_owned();
    let current = if retention || matches!(scenario.as_str(), "ordinary" | "enrolled") {
        &old
    } else {
        &destination
    };
    packet["repository"]["full_name"] = json!(current);
    packet["repository"]["private"] = json!(false);
    packet["repository"]["archived"] = json!(false);
    let revision = s(&packet["checked_revision"]).to_owned();
    let elaboration_revision = if retention {
        "9".repeat(40)
    } else {
        revision.clone()
    };
    let base = "b".repeat(40);
    let head = "e".repeat(40);
    let mut registry = fixture["registry"].clone();
    registry["targets"]["example"]["state"] = json!("ready");
    let proposal = b"captured source proposal\n";
    let audit = b"captured independent source audit\n";
    if retention {
        registry["targets"]["example"]["review"] = json!({"evidence":{
            "owner_pull_request":17,"proposal_sha256":sha(proposal),"audit_sha256":sha(audit)}});
    }
    if multiple_heads {
        registry["targets"]["independent"] = registry["targets"]["example"].clone();
    }
    let registry_bytes = packed(&registry);
    let installed = s(&packet["merged_continuity"]).as_bytes().to_vec();
    let checker = s(&registry["harness_revision"]).to_owned();
    let mut responses = BTreeMap::<String, (u16, Vec<u8>)>::new();
    let mut add = |path: String, value: Value| {
        responses.insert(path, (200, packed(&value)));
    };
    add(
        format!("/repos/{current}/branches/main"),
        json!({"protected":scenario != "retention-policy-missing","commit":{"sha":revision}}),
    );
    let execution = |id: u64, repo: &str| {
        json!({"workflow_id":9,"run_id":id,"run_attempt":1,"artifact_digest":format!("sha256:{}", "1".repeat(64)),
            "run_url":format!("https://github.com/{repo}/actions/runs/{id}")})
    };
    let identity = json!({"repository":old,"base":base,"head":head,"harness_revision":checker,
        "pull_request":7,"contributor_id":42,"contributor":"original-author"});
    let plan = json!({"schema":"mathesis.paper-contribution.v1","maintenance":false,"branch":"main","identity":identity,
        "shards":[{"id":"example","target":registry["targets"]["example"],"environment":registry["environment"]}]});
    let kernel = b"synthetic captured original kernel transcript; no proof credit\n";
    let receipt = json!({"schema":"mathesis.paper-contribution.v1","identity":identity,"target":"example",
        "comparison":{"report_digest":sha(kernel)},"receipt":{"verdict":"proved","checked_at":"2026-11-30T00:00:00Z"}});
    let record = json!({"schema":"mathesis.paper-accepted-proof.v1","contribution":receipt,"outcome":"proved","execution":execution(21,&old)});
    let proof_tag = format!("paper-proof-pr-7-{head}");
    let files = json!({"lean-toolchain":"1".repeat(64)});
    let elaboration = json!({"schema":"mathesis.target-elaboration.v1","closed_prop_guard":true,
        "environment":registry["environment"],"environment_files":files,
        "targets":{"example":registry["targets"]["example"]["target_digest"]},"checked_at":"2026-12-01T00:00:00Z"});
    let admission = json!({"schema":"mathesis.paper-elaboration-evidence.v1","repository":current,"revision":elaboration_revision,
        "harness_revision":checker,"elaboration_sha256":sha(&packed(&elaboration)),"execution":execution(22,current)});
    let elaboration_tag = format!("paper-elaboration-{elaboration_revision}");
    let mut releases = Vec::new();
    for (tag, repo, record, assets) in [
        (
            &proof_tag,
            &old,
            &record,
            vec![
                ("plan.json", packed(&plan)),
                ("receipt.json", packed(&receipt)),
                ("record.json", packed(&record)),
                ("kernel.log", kernel.to_vec()),
            ],
        ),
        (
            &elaboration_tag,
            current,
            &admission,
            vec![
                ("elaboration.json", packed(&elaboration)),
                ("admission.json", packed(&admission)),
            ],
        ),
    ] {
        let mut release = json!({"author":{"login":"github-actions[bot]","type":"Bot"},"draft":false,"prerelease":false,
            "tag_name":tag,"html_url":format!("https://github.com/{repo}/releases/tag/{tag}"),"body":serde_json::to_string(record).unwrap(),"assets":[]});
        for (name, bytes) in assets {
            let url = format!("https://github.com/{repo}/releases/download/{tag}/{name}");
            release["assets"].as_array_mut().unwrap().push(json!({"name":name,"browser_download_url":url,
                "uploader":{"login":"github-actions[bot]"},"state":"uploaded","size":bytes.len(),"digest":format!("sha256:{}",sha(&bytes))}));
            responses.insert(
                format!("/public/{}", url.strip_prefix("https://").unwrap()),
                (200, bytes),
            );
        }
        releases.push(release);
    }
    if retention && scenario != "retention-proof-missing" {
        releases.retain(|release| release["tag_name"] != proof_tag);
    }
    if scenario == "retention-proof-missing" {
        responses.insert(
            format!("/public/github.com/{old}/releases/download/{proof_tag}/receipt.json"),
            (503, vec![]),
        );
    }
    let mut history_cases = Vec::new();
    if multiple_heads {
        for (name, number, run, target, proof_head, user) in [
            ("new", 7, 23, "example", "a".repeat(40), 42),
            ("independent", 8, 24, "independent", "f".repeat(40), 43),
        ] {
            let mut historical_plan = plan.clone();
            historical_plan["identity"]["head"] = json!(proof_head);
            historical_plan["identity"]["pull_request"] = json!(number);
            historical_plan["identity"]["contributor_id"] = json!(user);
            historical_plan["shards"][0]["id"] = json!(target);
            historical_plan["shards"][0]["target"] = registry["targets"][target].clone();
            let mut historical_receipt = receipt.clone();
            historical_receipt["identity"] = historical_plan["identity"].clone();
            historical_receipt["target"] = json!(target);
            historical_receipt["receipt"]["checked_at"] = json!("2026-12-01T00:00:00Z");
            let historical_record = json!({"schema":"mathesis.paper-accepted-proof.v1","contribution":historical_receipt,"outcome":"proved","execution":execution(run,&old)});
            let tag = format!("paper-proof-pr-{number}-{proof_head}");
            let mut release = json!({"author":{"login":"github-actions[bot]","type":"Bot"},"draft":false,"prerelease":false,
                "tag_name":tag,"html_url":format!("https://github.com/{old}/releases/tag/{tag}"),"body":serde_json::to_string(&historical_record).unwrap(),"assets":[]});
            for (asset, bytes) in [
                ("plan.json", packed(&historical_plan)),
                ("receipt.json", packed(&historical_receipt)),
                ("record.json", packed(&historical_record)),
                ("kernel.log", kernel.to_vec()),
            ] {
                let url = format!("https://github.com/{old}/releases/download/{tag}/{asset}");
                release["assets"].as_array_mut().unwrap().push(json!({"name":asset,"browser_download_url":url,
                    "uploader":{"login":"github-actions[bot]"},"state":"uploaded","size":bytes.len(),"digest":format!("sha256:{}",sha(&bytes))}));
                responses.insert(
                    format!("/public/{}", url.strip_prefix("https://").unwrap()),
                    (200, bytes),
                );
            }
            // GitHub normally returns the newest release first.
            if scenario != "proof-unknown-missing" || number != 7 {
                releases.insert(0, release);
            }
            write(&root.join(format!("{name}-plan.json")), &historical_plan).unwrap();
            write(
                &root.join(format!("{name}-receipt.json")),
                &historical_receipt,
            )
            .unwrap();
            history_cases.push((name, proof_head.clone()));
            let run_value = json!({"id":run,"run_attempt":1,"workflow_id":9,"event":"pull_request_target","status":"completed",
                "conclusion":"success","path":WORKFLOW,"head_sha":proof_head,"head_branch":"main","repository":packet["repository"],
                "html_url":format!("https://github.com/{current}/actions/runs/{run}")});
            responses.insert(
                format!("/repos/{current}/actions/runs/{run}/attempts/1"),
                (200, packed(&run_value)),
            );
            responses.insert(format!("/repos/{current}/actions/runs/{run}/attempts/1/jobs?per_page=100"), (200, packed(&json!({"jobs":[{"name":"Paper contribution checks","conclusion":"success","steps":[
                {"name":"Read candidate Git objects and select the target","conclusion":"success"},
                {"name":"Check the exact proof in the offline sandbox","conclusion":"success"},
                {"name":"Preserve actual inputs and receipts","conclusion":"success"}]}]}))));
            responses.insert(
                format!("/repos/{current}/actions/runs/{run}/artifacts?per_page=100"),
                (200, packed(&json!({"artifacts":[]}))),
            );
            responses.insert(format!("/repos/{current}/pulls/{number}"), (200, packed(&json!({"number":number,"base":{"repo":packet["repository"],"ref":"main"},"user":{"id":user,"login":"renamed-author","type":"User"}}))));
        }
    }
    if matches!(
        scenario.as_str(),
        "proof-pages-missing" | "retention-pages-missing"
    ) {
        while releases.len() < 100 {
            releases.push(json!({"tag_name":format!("unrelated-release-{}", releases.len())}));
        }
        responses.insert(
            format!("/repos/{current}/releases?per_page=100&page=2"),
            (503, vec![]),
        );
    }
    responses.insert(
        format!("/repos/{current}/releases?per_page=100&page=1"),
        (200, packed(&json!(releases))),
    );
    let mut restore = None;
    if interrupted && scenario != "proof-pages-missing" {
        let missing_tag = if scenario == "proof-new-missing" {
            format!("paper-proof-pr-7-{}", "a".repeat(40))
        } else {
            proof_tag.clone()
        };
        let path = format!("/public/github.com/{old}/releases/download/{missing_tag}/receipt.json");
        restore = Some((path.clone(), responses.insert(path, (503, vec![])).unwrap()));
    }
    for id in [21, 22] {
        let mut run = json!({"id":id,"run_attempt":1,"workflow_id":9,"event":"pull_request_target","status":"completed",
            "conclusion":"success","path":WORKFLOW,"head_sha":head,"head_branch":"main","repository":packet["repository"],
            "html_url":format!("https://github.com/{current}/actions/runs/{id}")});
        if id == 22 {
            run["event"] = json!("push");
            run["head_sha"] = json!(elaboration_revision);
        }
        responses.insert(
            format!("/repos/{current}/actions/runs/{id}/attempts/1"),
            (200, packed(&run)),
        );
        let steps = if id == 21 {
            vec![
                "Read candidate Git objects and select the target",
                "Check the exact proof in the offline sandbox",
                "Preserve actual inputs and receipts",
            ]
        } else {
            vec![
                "Extract target statements for maintenance validation",
                "Preserve actual inputs and receipts",
            ]
        };
        responses.insert(format!("/repos/{current}/actions/runs/{id}/attempts/1/jobs?per_page=100"), (200, packed(&json!({"jobs":[{"name":"Paper contribution checks","conclusion":"success","steps":steps.iter().map(|name|json!({"name":name,"conclusion":"success"})).collect::<Vec<_>>()}]}))));
        responses.insert(
            format!("/repos/{current}/actions/runs/{id}/artifacts?per_page=100"),
            (200, packed(&json!({"artifacts":[]}))),
        );
    }
    responses.insert(
        format!("/repos/{current}/actions/workflows/paper-proof.yml"),
        (200, packed(&json!({"id":9}))),
    );
    responses.insert(format!("/repos/{current}/pulls/7"), (200, packed(&json!({"number":7,"base":{"repo":packet["repository"],"ref":"main"},"user":{"id":42,"login":"renamed-author","type":"User"}}))));
    if retention {
        responses.insert(format!("/repos/{current}/pulls/17"), (200, packed(&json!({"number":17,"merged":true,
            "base":{"repo":packet["repository"],"ref":"main"},"head":{"sha":base},"merge_commit_sha":base,
            "html_url":format!("https://github.com/{current}/pull/17"),"merged_by":{"id":8,"login":"owner","type":"User"}}))));
        responses.insert(
            format!("/repos/{current}/collaborators/owner/permission"),
            (
                200,
                packed(&json!({"permission":"maintain","user":{"id":8,"login":"owner"}})),
            ),
        );
        responses.insert(
            format!("/repos/{current}/pulls/17/files?per_page=100&page=1"),
            (
                200,
                packed(&json!([
            {"filename":"lean/preparation/example/proposal.json","status":"added"},
            {"filename":"lean/preparation/example/audit.json","status":"added"}])),
            ),
        );
        for (path, bytes) in [
            (REGISTRY, registry_bytes.clone()),
            ("lean/preparation/example/proposal.json", proposal.to_vec()),
            ("lean/preparation/example/audit.json", audit.to_vec()),
        ] {
            responses.insert(
                format!("/public/raw.githubusercontent.com/{current}/{base}/{path}"),
                (200, bytes),
            );
        }
    }
    // The original address has neither raw content nor redirect-enabled REST.
    // Only the scoped navigation command can resolve that address after rename.
    if current != &old {
        responses.insert(format!("/repos/{old}"), (301, vec![]));
    }
    for reference in ["HEAD", &revision] {
        responses.insert(
            format!("/public/raw.githubusercontent.com/{current}/{reference}/{REGISTRY}"),
            (200, registry_bytes.clone()),
        );
    }
    if matches!(
        scenario.as_str(),
        "proof-old-missing-preserved" | "retention-solution-preserved"
    ) {
        responses.insert(
            format!("/public/raw.githubusercontent.com/{current}/{revision}/lean/proofs/example/Solution.lean"),
            (200, b"preserved proof bytes are not a verification receipt\n".to_vec()),
        );
    }
    if !retention && !matches!(scenario.as_str(), "ordinary" | "missing-continuity") {
        let bytes = if scenario == "changed-continuity" {
            b"{}".to_vec()
        } else {
            installed.clone()
        };
        responses.insert(
            format!("/public/raw.githubusercontent.com/{current}/{revision}/{CONTINUITY_PATH}"),
            (200, bytes),
        );
    }
    if scenario == "changed-registry" {
        responses.insert(
            format!("/public/raw.githubusercontent.com/{current}/{revision}/{REGISTRY}"),
            (200, b"{}".to_vec()),
        );
    }
    let config = json!({"mathesis_repository":"fixture/core","mathesis_commit":checker});
    for (path, template) in [
        (WORKFLOW, "proof.yml"),
        (".github/workflows/paper-publish.yml", "publish.yml"),
    ] {
        let bytes = format!("captured-{template}-{checker}\n").into_bytes();
        responses.insert(format!("/public/raw.githubusercontent.com/fixture/core/{checker}/sdk/proof-harness/templates/paper/{template}"), (200, bytes.clone()));
        responses.insert(
            format!("/public/raw.githubusercontent.com/{current}/{revision}/{path}"),
            (200, bytes),
        );
    }
    let mut work = fixture["work"].clone();
    atomic(&root.join("note.tex"), b"synthetic source fixture\n").unwrap();
    cmd(&["zip", "-q", "source.zip", "note.tex"], Some(&root)).unwrap();
    let archive_bytes = fs::read(root.join("source.zip")).unwrap();
    work["source"]["sha256"] = json!(sha(&archive_bytes));
    if scenario == "foreign-association" {
        work["repository_url"] = json!("https://github.com/foreign/copied-paper");
    } else if scenario == "destination-association" {
        work["repository_url"] = json!(format!("https://github.com/{destination}"));
    }
    let associated = discovered_repository(&work, &Value::Null).unwrap();
    if scenario == "foreign-provider" {
        packet["repository"]["id"] = json!(999);
    }
    let metadata = packed(&packet["repository"]);
    if retention {
        responses.insert(format!("/repos/{current}"), (200, metadata.clone()));
    }
    if scenario == "stale-revision" {
        packet["checked_revision"] = json!("f".repeat(40));
    }
    write(&root.join("location.json"), &packet).unwrap();
    atomic(&root.join("metadata.json"), &metadata).unwrap();
    atomic(&root.join("registry.json"), &registry_bytes).unwrap();
    write(&root.join("plan.json"), &plan).unwrap();
    write(&root.join("receipt.json"), &receipt).unwrap();
    write(&root.join("environment.json"), &registry["environment"]).unwrap();
    write(&root.join("environment-files.json"), &files).unwrap();
    let lookup = [associated.as_str(), current.as_str(), old.as_str()]
        .map(|repo| quote(&format!("api repos/{repo}")))
        .join("|");
    let destination_lookup = format!("api repos/{destination}");
    let gh_body = if scenario == "missing-metadata" {
        "exit 71".to_owned()
    } else {
        format!(
            "/bin/cat {}",
            quote(local_path(&root.join("metadata.json")).unwrap())
        )
    };
    executable(&root.join("gh"), &format!("#!/bin/sh\nset -eu\n[ \"$GH_TOKEN\" = fixture-only ]\n[ \"$GH_HOST\" = github.com ]\n[ -z \"${{GITHUB_TOKEN+x}}\" ]\ncase \"$*\" in\n{}) {} ;;\n{}) exit 71 ;;\n*) exit 91 ;;\nesac\n", lookup, gh_body, quote(&destination_lookup)));
    // Command fixtures accept only the exact captured repository/revision and
    // plan/receipt bytes. They never execute repository code or real Git.
    executable(&root.join("git"), &format!("#!/bin/sh\nset -eu\n[ \"$1\" = -c ]\n[ \"$2\" = credential.helper= ]\n[ \"$3\" = -c ]\n[ \"$4\" = core.hooksPath=/dev/null ]\nshift 4\ncase \"$1\" in\nclone) [ \"$5\" = {} ]; mkdir -p \"$6\" ;;\nshow) [ \"$2\" = {} ]; /bin/cat {} ;;\nmerge-base|cat-file) exit 0 ;;\nls-tree) printf '%s' captured-identical-validation-entries ;;\nrev-list) printf '%s' 1 ;;\n*) exit 92 ;;\nesac\n", quote(&format!("https://github.com/{current}.git")), quote(&format!("{base}:{REGISTRY}")), quote(local_path(&root.join("registry.json")).unwrap())));
    let owner = if scenario == "missing-owner" {
        "exit 72"
    } else {
        ":"
    };
    let history_steps = history_cases.iter().map(|(name, head)| format!("if /usr/bin/grep -F -q {} \"$3\"; then /bin/cp \"$root/{name}-plan.json\" \"$5\"; exit 0; fi; ", quote(head))).collect::<String>();
    let aggregate_steps = history_cases.iter().map(|(name, _)| format!("if /usr/bin/cmp -s \"$root/{name}-plan.json\" \"$2\"; then /usr/bin/cmp \"$root/{name}-receipt.json\" \"$3\"; exit 0; fi; ")).collect::<String>();
    let source_owner = if scenario == "retention-owner-missing" {
        "exit 72".to_owned()
    } else if scenario == "retention-ancestor-owner-missing" {
        format!("[ \"$3\" != {} ]", quote(&elaboration_revision))
    } else {
        ":".to_owned()
    };
    let target_revisions = format!("{}|{}", quote(&revision), quote(&elaboration_revision));
    executable(&root.join("harness"), &format!("#!/bin/sh\nset -eu\nroot={}\ncase \"$1\" in\npaper-location) [ \"$GH_TOKEN\" = fixture-only ]; [ \"$GH_HOST\" = github.com ]; [ -z \"${{GITHUB_TOKEN+x}}\" ]; [ \"$2\" = {} ]; [ \"$3\" = {} ]; {}; /bin/cp \"$root/location.json\" \"$4\" ;;\npaper-targets) case \"$3\" in {target_revisions}) : ;; *) exit 94 ;; esac; mkdir -p \"$4\"; /bin/cp \"$root/environment.json\" \"$root/environment-files.json\" \"$4/\" ;;\npaper-source-review) {source_owner} ;;\npaper-history-plan) {history_steps}/bin/cp \"$root/plan.json\" \"$5\" ;;\npaper-aggregate) {aggregate_steps}/usr/bin/cmp \"$root/plan.json\" \"$2\"; /usr/bin/cmp \"$root/receipt.json\" \"$3\" ;;\n*) exit 93 ;;\nesac\n", quote(local_path(&root).unwrap()), quote(current), quote(&revision), owner));
    let path = std::env::join_paths(std::iter::once(root.clone()).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .unwrap();
    // This test is itself a dedicated subprocess, so these environment changes
    // cannot affect parallel tests or the user's actual credentials.
    std::env::set_var("PATH", path);
    std::env::set_var("MATHESIS_PROOF_HARNESS_BINARY", root.join("harness"));
    if scenario == "missing-credential" {
        std::env::remove_var("MATHESIS_PAPER_SOURCE_TOKEN");
    }
    let intake_installed =
        if retention || matches!(scenario.as_str(), "ordinary" | "missing-continuity") {
            None
        } else if scenario == "changed-continuity" {
            Some(b"{}".as_slice())
        } else {
            Some(installed.as_slice())
        };
    let before_registry = registry_bytes.clone();
    let requested = current;
    let origin = location::intake_origin(requested, &registry, &revision, intake_installed);
    let valid = matches!(
        scenario.as_str(),
        "ordinary" | "enrolled" | "renamed" | "destination-association"
    ) || multiple_heads
        || retention;
    if valid
        || matches!(
            scenario.as_str(),
            "changed-registry" | "foreign-association"
        )
    {
        // Foreign archive association is a discovery constraint, tested below.
        let origin = origin.unwrap();
        assert_eq!(origin.origin(), old);
        assert_eq!(origin.current(), current);
        if !retention && scenario != "ordinary" {
            assert!(origin.contains(&destination));
        }
    } else {
        assert!(origin.is_err(), "intake accepted {scenario}");
    }
    if scenario == "enrolled" {
        // Exact former intake query: destination does not exist yet. The
        // repaired resolver also handles a new destination-named input by
        // falling back to the original registry address before authenticating.
        let http = Http::new().unwrap().paper_source_reader().unwrap();
        assert!(location::source_repository(&http, &destination).is_err());
        let origin =
            location::intake_origin(&destination, &registry, &revision, Some(&installed)).unwrap();
        assert_eq!(origin.current(), old);
    }
    if valid {
        for _ in 0..2 {
            for requested in [&old, current] {
                let origin =
                    location::intake_origin(requested, &registry, &revision, intake_installed)
                        .unwrap();
                assert_eq!(origin.origin(), old);
                assert_eq!(origin.current(), current);
            }
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let observed = Arc::new(Mutex::new(Vec::new()));
    let server_stop = stop.clone();
    let server_observed = observed.clone();
    let responses = Arc::new(Mutex::new(responses));
    let server_responses = responses.clone();
    let expects_credential = scenario != "missing-credential";
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(45);
        while !server_stop.load(Ordering::Relaxed) {
            assert!(
                Instant::now() < deadline,
                "bounded caller fixture timed out"
            );
            let (mut stream, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(error) => panic!("{error}"),
            };
            crate::test_loopback::blocking_reader(&stream, Duration::from_secs(2)).unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
                assert!(request.len() < 16384);
            }
            let request = String::from_utf8(request).unwrap();
            let path = request.split_whitespace().nth(1).unwrap().to_owned();
            let headers = request.to_ascii_lowercase();
            assert_eq!(
                headers.contains("authorization: bearer fixture-only\r\n"),
                path.starts_with("/repos/") && expects_credential
            );
            server_observed.lock().unwrap().push(path.clone());
            let (status, body) = server_responses
                .lock()
                .unwrap()
                .get(&path)
                .cloned()
                .unwrap_or((404, vec![]));
            write!(
                stream,
                "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    PUBLIC_BASE.with(|base| *base.borrow_mut() = Some(endpoint.clone()));
    let mut http = Http::new().unwrap().paper_source_reader().unwrap();
    http.paper_source_fixture = Some(endpoint);
    if current != &old && valid {
        // Exact old discovery calls fail before reaching owner authentication.
        assert!(raw(&http, &old, "HEAD", REGISTRY).unwrap().is_none());
        assert!(matches!(
            api(&http, &old, ""),
            Err(Error::Http { status: 301, .. })
        ));
    }
    let output = root.join("output");
    atomic(
        &output.join("papers/example/source.archive"),
        &archive_bytes,
    )
    .unwrap();
    write(
        &output.join("catalog/snapshot.json"),
        &json!({"time":"2026-12-01T00:00:00Z"}),
    )
    .unwrap();
    let selected = BTreeMap::from([("example".into(), work)]);
    let mapping = json!({"example":"example"});
    let mut previous = None;
    for pass in 0..if multiple_heads { 3 } else { 2 } {
        if pass == 1 && interrupted {
            if let Some((path, original)) = &restore {
                responses
                    .lock()
                    .unwrap()
                    .insert(path.clone(), original.clone());
            } else {
                responses.lock().unwrap().insert(
                    format!("/repos/{current}/releases?per_page=100&page=2"),
                    (200, packed(&json!([]))),
                );
            }
        }
        discover(&output, &mapping, &selected, &config, &http).unwrap();
        let feed_bytes = fs::read(output.join("catalog").join(FEED)).unwrap();
        assert_eq!(
            fs::read(output.join("site").join(FEED)).unwrap(),
            feed_bytes
        );
        if !(pass == 1 && interrupted) {
            if let Some(previous) = &previous {
                assert_eq!(&feed_bytes, previous);
            }
        }
        let feed: Value = serde_json::from_slice(&feed_bytes).unwrap();
        if retention {
            assert_eq!(arr(&feed["targets"]).len(), 1, "{feed}");
            let row = &feed["targets"][0];
            let export = revalidate_retained_delivery(
                &http,
                current,
                &packet["repository"],
                &selected["example"],
                &output.join("papers/example/source.archive"),
                &config,
                &registry_bytes,
                row,
            );
            if scenario == "retention-good" {
                assert!(arr(&feed["pending"]).is_empty(), "{feed}");
                assert_eq!(row["state"], "ready", "{feed}");
                assert_eq!(row["registry_revision"], elaboration_revision);
                assert_eq!(row["registry_sha256"], sha(&registry_bytes));
                assert_eq!(row["elaboration"]["record"], admission);
                assert_ne!(row["registry_revision"], revision);
                assert_eq!(row["target_url"], format!("https://github.com/{current}/blob/{elaboration_revision}/lean/targets/example/Target.lean"));
                assert_eq!(
                    row["contribution_url"],
                    format!("https://github.com/{current}/tree/main/lean")
                );
                assert!(arr(&row["proofs"]).is_empty());
                export.unwrap();
                let mut relabelled = row.clone();
                relabelled["registry_revision"] = json!(revision);
                assert!(revalidate_retained_delivery(
                    &http,
                    current,
                    &packet["repository"],
                    &selected["example"],
                    &output.join("papers/example/source.archive"),
                    &config,
                    &registry_bytes,
                    &relabelled
                )
                .is_err());
            } else {
                assert_eq!(row["state"], "preparing", "{feed}");
                assert!(row["contribution_url"].is_null(), "{feed}");
                assert!(row["solution_path"].is_null(), "{feed}");
                assert!(row["elaboration"].is_null(), "{feed}");
                assert!(export.is_err(), "export bypassed current {scenario}");
            }
        } else if multiple_heads {
            assert_eq!(arr(&feed["targets"]).len(), 2, "{feed}");
            let affected = interrupted && pass == 0;
            for row in arr(&feed["targets"]) {
                let withheld = affected
                    && (row["id"] == "example"
                        || scenario == "proof-pages-missing"
                        || scenario == "proof-unknown-missing");
                if withheld {
                    assert_eq!(row["state"], "preparing", "{feed}");
                    assert!(arr(&row["proofs"]).is_empty(), "{feed}");
                    assert!(row["contribution_url"].is_null(), "{feed}");
                    assert!(row["solution_path"].is_null(), "{feed}");
                    let gap = arr(&feed["pending"])
                        .iter()
                        .find(|gap| gap["target"] == row["id"])
                        .unwrap();
                    assert!(
                        s(&gap["reason"]).contains(if scenario == "proof-pages-missing" {
                            "inventory"
                        } else {
                            "provider PR 7"
                        }),
                        "{feed}"
                    );
                } else {
                    assert_eq!(row["state"], "verified", "{feed}");
                    assert_eq!(arr(&row["proofs"]).len(), 1, "{feed}");
                    if row["id"] == "example" {
                        assert_eq!(row["proofs"][0]["original_receipt"], receipt);
                        assert_eq!(row["proofs"][0]["receipt_sha256"], sha(&packed(&receipt)));
                        assert_eq!(row["proofs"][0]["execution"], execution(21, &old));
                    } else {
                        assert_eq!(
                            row["proofs"][0]["original_receipt"]["identity"]["pull_request"],
                            8
                        );
                    }
                }
            }
            if !affected {
                assert!(arr(&feed["pending"]).is_empty(), "{feed}");
            }
        } else if valid {
            assert!(arr(&feed["pending"]).is_empty(), "{feed}");
            assert_eq!(arr(&feed["targets"]).len(), 1, "{feed}");
            let row = &feed["targets"][0];
            assert_eq!(row["identity"], format!("{old}/example"));
            assert_eq!(
                row["repository_url"],
                format!("https://github.com/{current}")
            );
            assert_eq!(row["state"], "verified");
            assert_eq!(
                row["source_url"],
                format!("https://github.com/{old}/blob/{base}/note.tex")
            );
            assert_eq!(
                row["target_url"],
                format!(
                    "https://github.com/{old}/blob/{revision}/lean/targets/example/Target.lean"
                )
            );
            let proof = &row["proofs"][0];
            assert_eq!(proof["original_receipt"], receipt);
            assert_eq!(proof["receipt_sha256"], sha(&packed(&receipt)));
            assert_eq!(proof["original_plan_sha256"], sha(&packed(&plan)));
            assert_eq!(proof["original_record_sha256"], sha(&packed(&record)));
            assert_eq!(proof["original_kernel_sha256"], sha(kernel));
            assert_eq!(proof["original_environment"], registry["environment"]);
            assert_eq!(proof["original_harness_revision"], checker);
            assert_eq!(proof["execution"], execution(21, &old));
            assert_eq!(proof["ranked"], true);
            assert_eq!(proof["contributor"]["login"], "original-author");
            assert_eq!(proof["github_user"]["login"], "renamed-author");
            assert_eq!(
                proof["pull_url"],
                format!("https://github.com/{old}/pull/7")
            );
            assert_eq!(row["elaboration"]["record"], admission);
        } else {
            assert!(arr(&feed["targets"]).is_empty(), "accepted {feed}");
            assert_eq!(arr(&feed["pending"]).len(), 1, "{feed}");
        }
        previous = Some(feed_bytes);
    }
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
    PUBLIC_BASE.with(|base| *base.borrow_mut() = None);
    if retention
        && !matches!(
            scenario.as_str(),
            "retention-good" | "retention-ancestor-owner-missing"
        )
    {
        assert!(
            !observed
                .lock()
                .unwrap()
                .iter()
                .any(|path| path == &format!("/repos/{current}/actions/runs/22/attempts/1")),
            "current guard failure must stop before ancestor admission: {scenario}"
        );
    }
    assert_eq!(packed(&registry), before_registry);
    assert_eq!(fs::read(root.join("plan.json")).unwrap(), packed(&plan));
    assert_eq!(
        fs::read(root.join("receipt.json")).unwrap(),
        packed(&receipt)
    );
    if valid {
        assert!(observed
            .lock()
            .unwrap()
            .iter()
            .any(|path| path
                == &format!("/public/raw.githubusercontent.com/{current}/HEAD/{REGISTRY}")));
    }
}
