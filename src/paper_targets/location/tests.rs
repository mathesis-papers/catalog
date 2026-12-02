//! Captured provider facts exercise the real owning native adapter in the
//! ignored gate. Other cases compose catalog consumers at its trusted seam.
use super::*;

fn packet() -> Value {
    serde_json::from_str(include_str!(
        "../../../tests/fixtures/paper-targets/repository-location.json"
    ))
    .unwrap()
}

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../../tests/fixtures/paper-targets/inputs.json"
    ))
    .unwrap()
}

fn captured_origin(packet: &Value, manifest: &Value, requested: &str) -> Result<RepositoryOrigin> {
    RepositoryOrigin::resolve_with(
        requested,
        manifest,
        &packet["repository"],
        s(&packet["checked_revision"]),
        Some(s(&packet["merged_continuity"]).as_bytes()),
        |_, _| Ok(packet.clone()),
    )
}

/// gh fixture permits only the owning adapter's literal reads and requires the
/// child-scoped token. No network, local login, publication or policy reimplementation.
pub(in crate::paper_targets) fn authenticated_fixture(
    binary: &Path,
    packet: &Value,
) -> Result<RepositoryOrigin> {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir()?;
    let repo = s(&packet["repository"]["full_name"]);
    let head = s(&packet["owner_pr"]["head"]["sha"]);
    let merge = s(&packet["owner_pr"]["merge_commit_sha"]);
    let revision = s(&packet["checked_revision"]);
    let anchor = s(&packet["continuity"]["anchor_revision"]);
    let number = packet["continuity"]["owner_pull_request"].as_u64().unwrap();
    let actor = s(&packet["owner_pr"]["merged_by"]["login"]);
    let root = format!("repos/{repo}");
    let mut reads = BTreeMap::new();
    for (route, field) in [
        (root.clone(), "repository"),
        (format!("{root}/pulls/{number}"), "owner_pr"),
        (
            format!("{root}/collaborators/{actor}/permission"),
            "owner_permission",
        ),
        (
            format!("{root}/pulls/{number}/files?per_page=100&page=1"),
            "changed_files",
        ),
        (format!("{root}/compare/{merge}...{revision}"), "comparison"),
    ] {
        reads.insert(format!("api {route}"), packed(&packet[field]));
    }
    for (reference, field) in [
        (revision, "merged_continuity"),
        (head, "head_continuity"),
        (merge, "merged_continuity"),
    ] {
        reads.insert(format!("api {root}/contents/lean/repository-continuity.json?ref={reference} -H Accept: application/vnd.github.raw+json"), s(&packet[field]).as_bytes().to_vec());
    }
    for (reference, field) in [(anchor, "anchor_registry"), (head, "head_registry")] {
        reads.insert(format!("api {root}/contents/lean/targets.json?ref={reference} -H Accept: application/vnd.github.raw+json"), s(&packet[field]).as_bytes().to_vec());
    }
    let mut script = String::from("#!/bin/sh\nset -eu\n[ \"$GH_TOKEN\" = fixture-only ]\n[ \"$GH_HOST\" = github.com ]\ncase \"$*\" in\n");
    for (index, (request, bytes)) in reads.iter().enumerate() {
        // Fixture values are test-owned; quote both shell data arguments.
        let response = temp.path().join(format!("{index}.response"));
        atomic(&response, bytes)?;
        let quote = |value: &str| format!("'{}'", value.replace('\'', "'\\''"));
        script.push_str(&format!(
            "{}) /bin/cat {} ;;\n",
            quote(request),
            quote(local_path(&response)?)
        ));
    }
    script.push_str("*) exit 91 ;;\nesac\n");
    let gh = temp.path().join("gh");
    atomic(&gh, script.as_bytes())?;
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700))?;
    let path = std::env::join_paths(std::iter::once(temp.path().to_owned()).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
    ))
    .map_err(|_| Error::Invalid("invalid fixture PATH".into()))?;
    let manifest: Value = serde_json::from_str(s(&packet["anchor_registry"]))?;
    RepositoryOrigin::resolve_with(
        repo,
        &manifest,
        &packet["repository"],
        revision,
        Some(s(&packet["merged_continuity"]).as_bytes()),
        |current, checked| {
            read_location_using(binary, "fixture-only", current, checked, |command| {
                command.env("PATH", &path);
            })
        },
    )
}

#[test]
fn legacy_route_never_requests_authentication_and_aliases_have_no_authority() {
    let fixture = fixture();
    let manifest = &fixture["registry"];
    let repo = s(&manifest["repository"]);
    let origin = RepositoryOrigin::resolve_with(
        repo,
        manifest,
        &json!({"id":123,"full_name":repo,"default_branch":manifest["branch"],"private":false,"archived":false}),
        s(&fixture["head"]),
        None,
        |_, _| panic!("ordinary repository needs no migration adapter"),
    )
    .unwrap();
    let mut row = target_row(
        &fixture["work"],
        repo,
        s(&fixture["head"]),
        manifest,
        "example",
        &manifest["targets"]["example"],
    )
    .unwrap();
    let before = row.clone();
    origin.project(&mut row).unwrap();
    assert_eq!(row, before);
    let packet = packet();
    for requested in [repo, s(&packet["repository"]["full_name"])] {
        let error = RepositoryOrigin::resolve_with(
            requested,
            manifest,
            &packet["repository"],
            s(&fixture["head"]),
            None,
            |_, _| panic!("missing installed continuity must fail before authentication"),
        )
        .unwrap_err();
        assert!(error
            .to_string()
            .contains("requires installed owner-admitted continuity"));
        assert!(RepositoryOrigin::resolve_with(
            requested,
            manifest,
            &packet["repository"],
            s(&fixture["head"]),
            Some(s(&packet["merged_continuity"]).as_bytes()),
            |_, _| Err(Error::Dependency("missing authentication".into()))
        )
        .is_err());
    }
    let mut wrong_provider = packet.clone();
    wrong_provider["repository"]["id"] = json!(999);
    assert!(RepositoryOrigin::resolve_with(
        repo,
        manifest,
        &wrong_provider["repository"],
        s(&fixture["head"]),
        Some(s(&packet["merged_continuity"]).as_bytes()),
        |_, _| Ok(packet.clone())
    )
    .is_err());
    assert!(captured_origin(&packet, manifest, "foreign/copied-paper").is_err());
    let mut stale = packet.clone();
    stale["checked_revision"] = json!("e".repeat(40));
    assert!(RepositoryOrigin::resolve_with(
        repo,
        manifest,
        &packet["repository"],
        s(&fixture["head"]),
        Some(s(&packet["merged_continuity"]).as_bytes()),
        |_, _| Ok(stale)
    )
    .is_err());
}

#[test]
fn mapping_is_only_a_same_owner_discovery_hint_and_never_an_archive_replacement() {
    let mut work = fixture()["work"].clone();
    let old = "mathesis-papers/old-name";
    let current = "mathesis-papers/10.5281-zenodo.123-readable-title";
    work["repository_url"] = json!(format!("https://github.com/{old}"));
    assert_eq!(
        discovery_candidates(
            &work,
            &json!({"example":"10.5281-zenodo.123-readable-title"})
        ),
        vec![old, current]
    );
    assert_eq!(
        discovered_repository(
            &work,
            &json!({"example":"10.5281-zenodo.123-readable-title"})
        )
        .as_deref(),
        Some(old)
    );
    work["repository_url"] = json!("https://github.com/external-author/paper");
    assert_eq!(
        discovery_candidates(
            &work,
            &json!({"example":"10.5281-zenodo.123-readable-title"})
        ),
        vec!["external-author/paper"]
    );
}

struct Evidence {
    assets: BTreeMap<String, Vec<u8>>,
    facts: BTreeMap<String, Value>,
}
impl ProofReader for Evidence {
    fn asset(&mut self, _: &Value, name: &str) -> Result<Vec<u8>> {
        self.assets
            .get(name)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("missing {name}")))
    }
    fn api(&mut self, path: &str) -> Result<Value> {
        self.facts
            .get(path)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("unexpected {path}")))
    }
    fn checker(&mut self, _: &Value) -> Result<bool> {
        unreachable!()
    }
}

#[test]
fn active_projection_joins_original_archive_and_exact_post_enrollment_elaboration() {
    let fixture = fixture();
    let packet = packet();
    let manifest = &fixture["registry"];
    let origin = captured_origin(&packet, manifest, s(&manifest["repository"])).unwrap();
    let current = origin.current();
    let revision = s(&packet["checked_revision"]);
    let temp = tempfile::tempdir().unwrap();
    atomic(&temp.path().join("note.tex"), b"synthetic source fixture\n").unwrap();
    cmd(&["zip", "-q", "source.zip", "note.tex"], Some(temp.path())).unwrap();
    let archive = temp.path().join("source.zip");
    let mut work = fixture["work"].clone();
    work["source"]["sha256"] = json!(sha(&fs::read(&archive).unwrap()));
    let mut diagnostics = vec![];
    let mut rows = source_bound_rows(
        origin.origin(),
        revision,
        &work,
        &archive,
        manifest,
        s(&fixture["registry_sha256"]),
        &mut diagnostics,
    )
    .unwrap();
    assert!(diagnostics.is_empty());
    let row = rows.get_mut("example").unwrap();
    let original = row.clone();
    origin.project(row).unwrap();
    assert_eq!(row["identity"], original["identity"]);
    for field in [
        "source_url",
        "target_url",
        "source_sha256",
        "source_blob_sha256",
        "registry_sha256",
        "harness_revision",
        "environment",
        "admission",
        "proofs",
    ] {
        assert_eq!(row[field], original[field], "{field}");
    }
    assert_eq!(
        row["repository_url"],
        format!("https://github.com/{current}")
    );
    let source = &manifest["targets"]["example"]["source"];
    let navigation = delivery_navigation(&origin, row, source, "example", revision)
        .unwrap()
        .unwrap();
    assert_eq!(
        navigation["sourceUrl"],
        format!(
            "https://github.com/{current}/blob/{}/{}",
            s(&source["revision"]),
            path_url(s(&source["path"]))
        )
    );
    assert_eq!(
        navigation["targetUrl"],
        format!("https://github.com/{current}/blob/{revision}/lean/targets/example/Target.lean")
    );
    assert_eq!(row["source_url"], original["source_url"]);
    assert_eq!(row["target_url"], original["target_url"]);
    let strict = RepositoryOrigin::strict(origin.origin());
    assert!(
        delivery_navigation(&strict, row, source, "example", revision)
            .unwrap()
            .is_none()
    );
    let mut tampered = row.clone();
    tampered["source_url"] = navigation["sourceUrl"].clone();
    assert!(delivery_navigation(&origin, &tampered, source, "example", revision).is_err());
    let files = json!({"lean-toolchain":"1".repeat(64)});
    write(
        &temp.path().join("environment.json"),
        &manifest["environment"],
    )
    .unwrap();
    write(&temp.path().join("environment-files.json"), &files).unwrap();
    let elaboration = json!({"schema":"mathesis.target-elaboration.v1","closed_prop_guard":true,"environment":manifest["environment"],"environment_files":files,"targets":{"example":manifest["targets"]["example"]["target_digest"]},"checked_at":"2026-12-01T00:00:00Z"});
    let bytes = packed(&elaboration);
    let execution = json!({"workflow_id":9,"run_id":21,"run_attempt":1,"artifact_digest":format!("sha256:{}", "1".repeat(64)),"run_url":format!("https://github.com/{current}/actions/runs/21")});
    let record = json!({"schema":"mathesis.paper-elaboration-evidence.v1","repository":current,"revision":revision,"harness_revision":manifest["harness_revision"],"elaboration_sha256":sha(&bytes),"execution":execution});
    let release = json!({"tag_name":format!("paper-elaboration-{revision}"),"html_url":format!("https://github.com/{current}/releases/tag/paper-elaboration-{revision}"),"author":{"login":"github-actions[bot]","type":"Bot"},"draft":false,"prerelease":false,"body":serde_json::to_string(&record).unwrap()});
    let run = json!({"id":21,"run_attempt":1,"workflow_id":9,"event":"push","status":"completed","conclusion":"success","path":WORKFLOW,"head_sha":revision,"head_branch":"main","repository":packet["repository"],"html_url":execution["run_url"]});
    let mut reader = Evidence {
        assets: BTreeMap::from([
            ("elaboration.json".into(), bytes),
            ("admission.json".into(), packed(&record)),
        ]),
        facts: BTreeMap::from([
            ("actions/workflows/paper-proof.yml".into(), json!({"id":9})),
            ("actions/runs/21/attempts/1".into(), run),
            (
                "actions/runs/21/attempts/1/jobs?per_page=100".into(),
                json!({"jobs":[{"name":"Paper contribution checks","conclusion":"success","steps":[{"name":"Extract target statements for maintenance validation","conclusion":"success"},{"name":"Preserve actual inputs and receipts","conclusion":"success"}]}]}),
            ),
            (
                "actions/runs/21/artifacts?per_page=100".into(),
                json!({"artifacts":[]}),
            ),
        ]),
    };
    let assets = reader.assets.clone();
    for _ in 0..2 {
        row["elaboration"] = elaboration_release_with(
            &mut reader,
            &origin,
            revision,
            "main",
            manifest,
            temp.path(),
            &release,
        )
        .unwrap();
        assert_eq!(row["elaboration"]["record"], record);
        assert_eq!(
            row["repository_location"]["checked_revision"],
            row["elaboration"]["record"]["revision"]
        );
        assert_eq!(reader.assets, assets);
    }
    let feed = packed(&json!({"schema":"mathesis.paper-targets-index.v1","targets":[row.clone()]}));
    let readback = temp.path().join(FEED);
    atomic(&readback, &feed).unwrap();
    assert_eq!(fs::read(&readback).unwrap(), feed);
    // A valid old R record never becomes active M by changing navigation or
    // retaining its original bytes under the current release tag.
    let mut old_record = record.clone();
    old_record["revision"] = packet["continuity"]["anchor_revision"].clone();
    reader
        .assets
        .insert("admission.json".into(), packed(&old_record));
    let mut stale_release = release.clone();
    stale_release["body"] = json!(serde_json::to_string(&old_record).unwrap());
    assert!(elaboration_release_with(
        &mut reader,
        &origin,
        revision,
        "main",
        manifest,
        temp.path(),
        &stale_release
    )
    .is_err());
    let mut stale_row = original.clone();
    stale_row["registry_revision"] = packet["continuity"]["anchor_revision"].clone();
    assert!(origin.project(&mut stale_row).is_err());
    assert!(origin.provider_url(
        &json!(format!("https://github.com/{}/pull/7", origin.origin())),
        "/pull/7"
    ));
    assert!(!origin.provider_url(&json!("https://github.com/foreign/copy/pull/7"), "/pull/7"));
}

#[test]
#[ignore = "requires caller-admitted native harness; captured provider only, no Lean/network"]
fn owning_adapter_authenticates_provider_owner_admission_and_rejects_bad_facts() {
    let binary = harness().unwrap();
    let packet = packet();
    for _ in 0..2 {
        let origin = authenticated_fixture(&binary, &packet).unwrap();
        assert_eq!(origin.location.as_ref(), Some(&packet));
    }
    // Enrollment precedes physical rename. A genuine continuity-bearing plan
    // at the original location also needs both provider IDs on history replay.
    let mut enrolled = packet.clone();
    let old = s(&packet["continuity"]["origin_repository"]);
    enrolled["repository"]["full_name"] = json!(old);
    enrolled["owner_pr"]["base"]["repo"]["full_name"] = json!(old);
    let merge = s(&enrolled["owner_pr"]["merge_commit_sha"]);
    enrolled["comparison"]["url"] = json!(format!(
        "https://api.github.com/repos/{old}/compare/{merge}...{}",
        s(&enrolled["checked_revision"])
    ));
    let origin = authenticated_fixture(&binary, &enrolled).unwrap();
    assert_eq!(origin.current(), old);
    let mut event =
        json!({"repository":{"full_name":old},"pull_request":{"base":{"repo":{"full_name":old}}}});
    origin
        .historical_event(
            &json!({"repository_continuity":enrolled["continuity"]}),
            &mut event,
        )
        .unwrap();
    assert_eq!(event["repository"]["id"], 123);
    assert_eq!(event["pull_request"]["base"]["repo"]["id"], 123);
    for (pointer, value) in [
        ("/repository/id", json!(999)),
        ("/repository/full_name", json!("foreign/copied-paper")),
        ("/continuity/provider", json!("gitlab.com")),
        ("/owner_permission/permission", json!("write")),
        ("/owner_pr/merged", json!(false)),
        ("/comparison/base_commit/sha", json!("e".repeat(40))),
    ] {
        let mut invalid = packet.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        if pointer.starts_with("/continuity/") {
            let bytes = String::from_utf8(packed(&invalid["continuity"])).unwrap();
            invalid["head_continuity"] = json!(bytes);
            invalid["merged_continuity"] = invalid["head_continuity"].clone();
        }
        assert!(
            authenticated_fixture(&binary, &invalid).is_err(),
            "{pointer}"
        );
    }
}
