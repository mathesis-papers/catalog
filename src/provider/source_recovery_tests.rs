use super::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

fn fixture() -> (tempfile::TempDir, PathBuf, crate::content::Tree) {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("paper");
    fs::create_dir(&repo).unwrap();
    run_external(&repo, &["git", "init", "-q", "-b", "main"]).unwrap();
    for (path, bytes) in [
        ("paper.pdf", b"original frozen manuscript".as_slice()),
        (
            ".mathesis/collection-history.json",
            b"original publication history",
        ),
        ("owner-source.txt", b"independent original source"),
        ("books/fixture/story.md", b"original readable source"),
    ] {
        atomic(&repo.join(path), bytes).unwrap();
    }
    write(
        &repo.join(".mathesis/generated.json"),
        &json!({"sha256":{"paper.pdf":sha(b"original frozen manuscript")}}),
    )
    .unwrap();
    run_external(&repo, &["git", "add", "."]).unwrap();
    run_external(
        &repo,
        &[
            "git",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "exact original source",
        ],
    )
    .unwrap();
    let original = crate::content::tracked_tree(&repo).unwrap();
    (temp, repo, original)
}

fn handoff(files: &crate::content::Tree) -> (Value, Vec<u8>, Value) {
    let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    for (path, (bytes, mode)) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(if mode == "100755" { 0o755 } else { 0o644 });
        header.set_cksum();
        archive
            .append_data(&mut header, path, bytes.as_slice())
            .unwrap();
    }
    let pack = archive.into_inner().unwrap().finish().unwrap();
    let state =
        json!({"key":"2".repeat(64),"identity":{"paper":{"id":"fixture"}},"phase":"sources_saved"});
    let inventory: Value = files
        .iter()
        .map(|(p, (b, m))| (p.clone(), json!({"sha256":sha(b),"mode":m})))
        .collect();
    let result = json!({"status":"prepared","summary":"existing readable material","visualization":{"decision":"not_useful","reason":"a textual mathematical mechanism"},"outputs":["books/fixture/story.md"],"checks":[],"requests":[],"doi_observation":"retained","remaining":[]});
    (
        json!({"schema":"mathesis.cma-content-handoff.v1","identity":state["identity"],"archive_sha256":sha(&pack),"inventory":inventory,"result":result}),
        pack,
        state,
    )
}

#[test]
fn omitted_tracked_originals_remain_exact_and_are_returned_for_the_adaptation_receipt() {
    let (temp, repo, original) = fixture();
    let mut incoming = original.clone();
    for path in [".mathesis/collection-history.json", "owner-source.txt"] {
        incoming.remove(path);
    }
    let (handoff, pack, state) = handoff(&incoming);
    let retained = import_sources(
        &handoff,
        &pack,
        &state,
        &repo,
        &temp.path().join("run"),
        false,
        false,
        None,
        Some(SourceRecovery {
            native_template: Path::new("unused-native-control"),
            original: &original,
        }),
    )
    .unwrap();
    assert_eq!(
        retained.keys().map(String::as_str).collect::<Vec<_>>(),
        vec![".mathesis/collection-history.json", "owner-source.txt"]
    );
    for (path, receipt) in retained {
        assert_eq!(receipt["sha256"], sha(&original[&path].0));
        assert_eq!(receipt["mode"], original[&path].1);
        assert_eq!(fs::read(repo.join(&path)).unwrap(), original[&path].0);
    }
    assert_eq!(
        crate::content::working_tree(&repo).unwrap(),
        original,
        "no source bytes or modes change"
    );
}

#[test]
fn changed_original_bad_mode_unknown_file_and_outside_path_cannot_be_retained() {
    for case in ["changed", "mode", "unknown", "outside"] {
        let (temp, repo, mut original) = fixture();
        let mut incoming = original.clone();
        incoming.remove(".mathesis/collection-history.json");
        match case {
            "changed" => atomic(
                &repo.join(".mathesis/collection-history.json"),
                b"edited after source binding",
            )
            .unwrap(),
            "mode" => fs::set_permissions(
                repo.join(".mathesis/collection-history.json"),
                fs::Permissions::from_mode(0o755),
            )
            .unwrap(),
            "unknown" => atomic(
                &repo.join("unowned-control.rs"),
                b"outside original tracked source",
            )
            .unwrap(),
            "outside" => {
                original.insert(
                    "../outside-source".into(),
                    (b"untrusted path".to_vec(), "100644".into()),
                );
            }
            _ => unreachable!(),
        }
        let (handoff, pack, state) = handoff(&incoming);
        assert!(
            import_sources(
                &handoff,
                &pack,
                &state,
                &repo,
                &temp.path().join("run"),
                true,
                false,
                None,
                Some(SourceRecovery {
                    native_template: Path::new("must-not-execute"),
                    original: &original
                })
            )
            .is_err(),
            "{case}"
        );
        assert!(
            !temp.path().join("run/checkpoint.json").exists(),
            "{case} cannot claim source preparation"
        );
    }
}

#[test]
fn an_included_frozen_or_non_template_original_still_requires_exact_original_bytes() {
    for path in ["paper.pdf", ".mathesis/collection-history.json"] {
        let (temp, repo, original) = fixture();
        let mut incoming = original.clone();
        incoming.get_mut(path).unwrap().0 =
            b"different source inside rehashed original pack".to_vec();
        let (handoff, pack, state) = handoff(&incoming);
        let error = import_sources(
            &handoff,
            &pack,
            &state,
            &repo,
            &temp.path().join("run"),
            true,
            false,
            None,
            Some(SourceRecovery {
                native_template: Path::new("must-not-execute"),
                original: &original,
            }),
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("frozen source or managed template changed"),
            "{path}: {error}"
        );
        assert_eq!(crate::content::working_tree(&repo).unwrap(), original);
    }
}
