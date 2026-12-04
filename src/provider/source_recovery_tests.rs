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

#[test]
fn site_recovery_requires_original_modes_template_approval_and_no_frozen_site() {
    for case in [
        "unapproved",
        "missing_original",
        "changed_original",
        "mode",
        "frozen",
    ] {
        let (temp, repo, _) = fixture();
        atomic(&repo.join("site.toml"), b"published native site\n").unwrap();
        if case == "frozen" {
            let mut frozen = read(&repo.join(".mathesis/generated.json")).unwrap();
            frozen["sha256"]["site.toml"] = json!(sha(b"published native site\n"));
            write(&repo.join(".mathesis/generated.json"), &frozen).unwrap();
        }
        let mut original = crate::content::working_tree(&repo).unwrap();
        let mut incoming = original.clone();
        incoming.get_mut("site.toml").unwrap().0 = b"old source site\n".to_vec();
        incoming.get_mut("books/fixture/story.md").unwrap().0 = b"must not be installed\n".to_vec();
        match case {
            "missing_original" => {
                original.remove("site.toml");
            }
            "changed_original" => {
                atomic(&repo.join("site.toml"), b"unrelated live edit\n").unwrap()
            }
            "mode" => incoming.get_mut("site.toml").unwrap().1 = "100755".into(),
            _ => (),
        }
        let before = crate::content::working_tree(&repo).unwrap();
        let (handoff, pack, state) = handoff(&incoming);
        let error = import_sources(
            &handoff,
            &pack,
            &state,
            &repo,
            &temp.path().join("run"),
            case != "unapproved",
            true,
            None,
            Some(SourceRecovery {
                native_template: Path::new("must-not-execute"),
                original: &original,
            }),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains(match case {
                "missing_original" => "lacks the published original",
                "changed_original" => "published site configuration changed",
                "mode" => "original regular configuration modes",
                _ => "frozen source or managed template changed: site.toml",
            }),
            "{case}: {error}"
        );
        assert_eq!(
            crate::content::working_tree(&repo).unwrap(),
            before,
            "{case}"
        );
        assert!(!temp.path().join("run/checkpoint.json").exists(), "{case}");
    }
}

fn recorded_sites() -> Value {
    serde_json::from_str(include_str!(
        "../../tests/fixtures/native-source-site/cases.json"
    ))
    .unwrap()
}

fn recorded_site(case: &Value, legacy: &Value) -> (Vec<u8>, Vec<u8>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/native-source-site")
        .join(s(&case["fixture"]));
    let published = fs::read(path).unwrap();
    assert_eq!(sha(&published), s(&case["published_sha256"]));
    full_sha(s(&case["published_commit"])).unwrap();
    let command = arr(legacy)
        .iter()
        .map(|v| serde_json::to_string(v).unwrap())
        .collect::<Vec<_>>()
        .join(", ");
    let pattern = regex::Regex::new(r"(?m)^post_build = .*\n").unwrap();
    let text = std::str::from_utf8(&published).unwrap();
    assert_eq!(pattern.find_iter(text).count(), 1);
    let saved = pattern
        .replace(text, |_: &regex::Captures<'_>| {
            format!("post_build = [{command}]\n")
        })
        .as_bytes()
        .to_vec();
    assert_eq!(sha(&saved), s(&case["legacy_sha256"]));
    (published, saved)
}

#[test]
fn four_public_site_fixtures_reconstruct_the_exact_saved_legacy_configuration() {
    let recorded = recorded_sites();
    for case in arr(&recorded["cases"]) {
        let (published, saved) = recorded_site(case, &recorded["legacy_hook"]);
        let mut current: toml::Value =
            toml::from_str(std::str::from_utf8(&published).unwrap()).unwrap();
        let mut old: toml::Value = toml::from_str(std::str::from_utf8(&saved).unwrap()).unwrap();
        current
            .get_mut("site")
            .unwrap()
            .as_table_mut()
            .unwrap()
            .remove("post_build");
        old.get_mut("site")
            .unwrap()
            .as_table_mut()
            .unwrap()
            .remove("post_build");
        assert_eq!(current, old, "only the recorded hook differs");
    }
}

#[test]
#[ignore = "requires the admitted a794 template and matching existing native runtime"]
fn actual_admitted_native_saved_site_restore_preserves_original_and_refuses_other_changes() {
    let template = PathBuf::from(std::env::var("MATHESIS_NATIVE_TEMPLATE").unwrap());
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap(),
        s(&recorded_sites()["template_commit"])
    );
    assert_eq!(std::env::var("MATHESIS_LAYER_NO_BUILD").unwrap(), "1");
    let recorded = recorded_sites();
    let recognized =
        read(&template.join("docs/layer-mathesis/native/legacy-site-hooks.json")).unwrap();
    assert_eq!(recognized[1], recorded["legacy_hook"]);
    for case in arr(&recorded["cases"]) {
        let (published, saved) = recorded_site(case, &recorded["legacy_hook"]);
        let (temp, repo, _) = fixture();
        crate::collection::copy_tree(
            &template.join("docs/layer-mathesis"),
            &repo.join("docs/layer-mathesis"),
        )
        .unwrap();
        atomic(&repo.join("site.toml"), &published).unwrap();
        let original = crate::content::working_tree(&repo).unwrap();
        let mut incoming = original.clone();
        incoming.get_mut("site.toml").unwrap().0 = saved;
        incoming.get_mut("books/fixture/story.md").unwrap().0 =
            b"saved authored reading\n".to_vec();
        let (receipt, pack, state) = handoff(&incoming);
        let original_pack = pack.clone();
        let original_receipt = receipt.clone();
        let original_state = state.clone();
        import_sources(
            &receipt,
            &pack,
            &state,
            &repo,
            &temp.path().join("run"),
            true,
            false,
            None,
            Some(SourceRecovery {
                native_template: &template,
                original: &original,
            }),
        )
        .unwrap();
        let mut expected = original.clone();
        expected.insert(
            "books/fixture/story.md".into(),
            incoming["books/fixture/story.md"].clone(),
        );
        assert_eq!(crate::content::working_tree(&repo).unwrap(), expected);
        assert_eq!(fs::read(repo.join("site.toml")).unwrap(), published);
        assert_eq!(pack, original_pack);
        assert_eq!(receipt, original_receipt);
        assert_eq!(state, original_state);
        assert_eq!(
            read(&temp.path().join("run/checkpoint.json")).unwrap()["state"],
            "sources_prepared"
        );
    }
    // Source import cannot borrow the later, separately authenticated URL
    // relocation. Custom hooks and all other site fields remain book-owned.
    let case = &arr(&recorded["cases"])[0];
    let (published, saved) = recorded_site(case, &recorded["legacy_hook"]);
    for change in [
        "custom_hook",
        "title",
        "languages",
        "books",
        "repo",
        "base_url",
        "extra",
        "manuscript",
    ] {
        let (temp, repo, _) = fixture();
        crate::collection::copy_tree(
            &template.join("docs/layer-mathesis"),
            &repo.join("docs/layer-mathesis"),
        )
        .unwrap();
        atomic(&repo.join("site.toml"), &published).unwrap();
        let original = crate::content::working_tree(&repo).unwrap();
        let mut incoming = original.clone();
        let mut site = String::from_utf8(saved.clone()).unwrap();
        let replace_line = |site: &str, key: &str, replacement: &str| {
            let pattern = regex::Regex::new(&format!(r"(?m)^{key} = .*\n")).unwrap();
            assert!(pattern.is_match(site));
            pattern
                .replace(site, |_: &regex::Captures<'_>| format!("{replacement}\n"))
                .into_owned()
        };
        site = match change {
            "custom_hook" => replace_line(
                &site,
                "post_build",
                &format!(
                    "post_build = [\"sh\", \"-c\", \"touch {}\"]",
                    temp.path().join("must-not-execute").display()
                ),
            ),
            "title" => replace_line(&site, "en", "en = \"Unapproved title\""),
            "languages" => replace_line(&site, "languages", "languages = [\"en\"]"),
            "books" => replace_line(&site, "order", "order = [\"unapproved-book\"]"),
            "repo" => replace_line(&site, "repo", "repo = \"unapproved/owner\""),
            "base_url" => replace_line(
                &site,
                "base_url",
                "base_url = \"https://papers.trureturing.org/unapproved-relocation/\"",
            ),
            "extra" => format!("{site}\n[unapproved]\nvalue = true\n"),
            "manuscript" => {
                incoming.get_mut("paper.pdf").unwrap().0.push(0);
                site
            }
            _ => unreachable!(),
        };
        incoming.get_mut("site.toml").unwrap().0 = site.into_bytes();
        incoming.get_mut("books/fixture/story.md").unwrap().0 = b"must not be installed\n".to_vec();
        let before = crate::content::working_tree(&repo).unwrap();
        let (receipt, pack, state) = handoff(&incoming);
        let error = import_sources(
            &receipt,
            &pack,
            &state,
            &repo,
            &temp.path().join("run"),
            true,
            true,
            None,
            Some(SourceRecovery {
                native_template: &template,
                original: &original,
            }),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains(match change {
                "custom_hook" => "site.post_build is customized",
                "manuscript" => "frozen source or managed template changed: paper.pdf",
                _ => "differs beyond the admitted hook-only migration",
            }),
            "{change}: {error}"
        );
        assert_eq!(
            crate::content::working_tree(&repo).unwrap(),
            before,
            "{change}"
        );
        assert!(!temp.path().join("must-not-execute").exists(), "{change}");
        assert!(
            !temp.path().join("run/checkpoint.json").exists(),
            "{change}"
        );
    }
}
