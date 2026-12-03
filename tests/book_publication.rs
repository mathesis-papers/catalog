use mathesis_catalog_control::{
    collection,
    common::*,
    content,
    github::{Api, State},
    hosted, publisher,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
};

fn capture() -> Value {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(
        include_bytes!("fixtures/native-book-publication.json.gz").as_slice(),
    )
    .read_to_end(&mut bytes)
    .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
fn tree(f: &Value, name: &str) -> content::Tree {
    object(&f["trees"][name])
        .unwrap()
        .iter()
        .map(|(n, e)| {
            let b = unb64(s(&f["blobs"][s(&e["sha"])])).unwrap();
            assert_eq!(blob_sha(&b), e["sha"], "captured Git blob {n}");
            (n.clone(), (b, s(&e["mode"]).into()))
        })
        .collect()
}
fn state(f: &Value, name: &str) -> State {
    State {
        branch: "main".into(),
        parent: s(&f["refs"][name]).into(),
        tree: String::new(),
        entries: serde_json::from_value(f["trees"][name].clone()).unwrap(),
    }
}
struct Captured<'a>(&'a Value);
impl Api for Captured<'_> {
    fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
        panic!("public source replay must not write or call a provider")
    }
    fn blob(&mut self, _: &str, e: &Value) -> Result<Vec<u8>> {
        let b = unb64(s(&self.0["blobs"][s(&e["sha"])]))?;
        assert_eq!(blob_sha(&b), e["sha"]);
        Ok(b)
    }
}
fn projection(f: &Value, root: &Path) {
    let name = "versions/v2/publication/";
    for n in ["paper.json", "paper.pdf", "source.archive"] {
        let e = &f["trees"]["current"][format!("{name}{n}")];
        atomic(&root.join(n), &unb64(s(&f["blobs"][s(&e["sha"])])).unwrap()).unwrap();
    }
}

#[test]
fn actual_publication_base_and_current_snapshot_preserve_frozen_inputs() {
    let f = capture();
    assert_eq!(
        f["refs"]["original"],
        "e0e21e41ed673c5539a41e4581dbb071b3452fb5"
    );
    assert_eq!(
        f["refs"]["base"],
        "e9ef90f9d88873a85ead734f384184433f7b18af"
    );
    let base = tree(&f, "base");
    let current = tree(&f, "current");
    let tmp = tempfile::tempdir().unwrap();
    projection(&f, tmp.path());
    let updates = publisher::publication_snapshot(
        &mut Captured(&f),
        "khesin-li-2024-bipartite-encoder-equivalence",
        &state(&f, "base"),
        tmp.path(),
    )
    .unwrap();
    assert_eq!(updates.len(), 4);
    for (n, b) in &updates {
        assert_eq!(
            current[n],
            (b.clone(), "100644".into()),
            "actual publisher snapshot {n}"
        );
    }
    for (n, row) in &base {
        if n.starts_with("versions/")
            || n.starts_with("manuscript/")
            || [
                "paper.json",
                "paper.pdf",
                "formalization/nodes.json",
                ".mathesis/book.json",
                ".mathesis/generated.json",
                "trureturing.lock.json",
                "CITATION.cff",
            ]
            .contains(&n.as_str())
            || n.starts_with("books/")
        {
            assert_eq!(
                current[n], *row,
                "frozen/source/map/proof/credit changed: {n}"
            );
        }
    }
    // Independently bind all deployed runtime bytes to the admitted template,
    // not to the book's own claimed manifest. This is captured-data validation;
    // the real updater execution is the separate opt-in test below.
    let admitted = unb64(s(
        &f["admitted_template"]["template.d/mathesis.manifest.json"]
    ))
    .unwrap();
    assert_eq!(current["template.d/mathesis.manifest.json"].0, admitted);
    let manifest: Value = serde_json::from_slice(&admitted).unwrap();
    for (n, h) in object(&manifest["files"]).unwrap() {
        assert_eq!(sha(&current[n].0), h["sha256"], "admitted runtime {n}");
        assert_eq!(current[n].1, h["mode"], "admitted mode {n}");
    }
    assert_eq!(
        current["template.d/mathesis.toml"].0,
        unb64(s(&f["admitted_template"]["template.d/mathesis.toml"])).unwrap()
    );
    let site: toml::Value =
        toml::from_str(std::str::from_utf8(&current["site.toml"].0).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(&site["site"]["post_build"]).unwrap(),
        serde_json::from_slice::<Value>(
            &unb64(s(
                &f["admitted_template"]["docs/layer-mathesis/site-hook.json"]
            ))
            .unwrap()
        )
        .unwrap()
    );
    let changed = hosted::checked_book_rebase(&base, &current, &state(&f, "current")).unwrap();
    assert_eq!(changed.len(), 58);
    assert!(hosted::checked_control_rebase(&base, &state(&f, "current"),
        &json!({"repository":f["repository"],"id":"khesin-li-2024-bipartite-encoder-equivalence","version":2}),
        &mut Captured(&f), Some(tmp.path())).is_err(), "actual old boundary must reproduce the incident");
}

#[test]
fn actual_book_rebase_refuses_outside_scope_metadata_hooks_tamper_and_modes() {
    let f = capture();
    let base = tree(&f, "base");
    let expected = tree(&f, "current");
    let remote = state(&f, "current");
    for n in [
        "manuscript/note.tex",
        "manuscript/original-source.archive",
        "paper.json",
        "paper.pdf",
        "formalization/nodes.json",
        ".mathesis/generated.json",
        ".mathesis/book.json",
        "CITATION.cff",
        "trureturing.lock.json",
        "site.toml",
        "README.md",
        ".github/workflows/pages.yml",
        "docs/layer-mathesis/mathesis",
        "template.d/mathesis.manifest.json",
        "versions/v2/publication/source.archive",
        ".mathesis/collection-history.json",
        "books/khesin-li-2024-bipartite-encoder-equivalence/en/moves.md",
    ] {
        for field in ["sha", "mode", "type"] {
            let mut changed = remote.clone();
            changed.entries.get_mut(n).unwrap()[field] = json!(match field {
                "sha" => "0".repeat(40),
                "mode" => "120000".into(),
                _ => "commit".into(),
            });
            assert!(
                hosted::checked_book_rebase(&base, &expected, &changed).is_err(),
                "{n}: {field}"
            );
        }
        let mut changed = remote.clone();
        changed.entries.remove(n);
        assert!(
            hosted::checked_book_rebase(&base, &expected, &changed).is_err(),
            "deleted {n}"
        );
    }
    for n in [
        "human.md",
        ".github/workflows/human.yml",
        "docs/layer-mathesis/custom-hook.rs",
        "books/custom.md",
        "versions/v2/unowned.txt",
    ] {
        let mut changed = remote.clone();
        changed.entries.insert(
            n.into(),
            json!({"path":n,"sha":blob_sha(b"human data"),"mode":"100644","type":"blob"}),
        );
        assert!(
            hosted::checked_book_rebase(&base, &expected, &changed).is_err(),
            "unowned {n}"
        );
    }
    // Git API annotations do not change source identity; executable modes do.
    let mut annotated = remote.clone();
    for row in annotated.entries.values_mut() {
        row["url"] = json!("immutable Git blob URL");
    }
    assert!(hosted::checked_book_rebase(&base, &expected, &annotated).is_ok());
}

#[test]
fn admitted_book_rebase_retains_the_git_fence_against_a_later_concurrent_commit() {
    struct Concurrent(Vec<(String, String, Value)>);
    impl Api for Concurrent {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            self.0.push((
                method.into(),
                path.into(),
                body.cloned().unwrap_or(Value::Null),
            ));
            if method == "PATCH" {
                return Err(Error::Conflict(
                    "another operator advanced the publication ref".into(),
                ));
            }
            if path.ends_with("/blobs") {
                let content = unb64(s(&body.unwrap()["content"]))?;
                return Ok(Some(json!({"sha":blob_sha(&content)})));
            }
            Ok(Some(json!({"sha":"f".repeat(40)})))
        }
    }
    let f = capture();
    let base = tree(&f, "base");
    let current = tree(&f, "current");
    let remote = state(&f, "current");
    hosted::checked_book_rebase(&base, &current, &remote).unwrap();
    let mut api = Concurrent(Vec::new());
    let path = "books/khesin-li-2024-bipartite-encoder-equivalence/en/moves.md";
    assert!(api
        .sync(
            "khesin-li-2024-bipartite-encoder-equivalence",
            &BTreeMap::from([(path.into(), b"checked authored revision".to_vec())]),
            &|n| n == path,
            "checked publication",
            Some(remote),
            &BTreeMap::new()
        )
        .is_err());
    let commits: Vec<_> = api
        .0
        .iter()
        .filter(|(_, p, _)| p.ends_with("/commits"))
        .collect();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].2["parents"], json!([f["refs"]["current"]]));
    let writes: Vec<_> = api.0.iter().filter(|(m, _, _)| m == "PATCH").collect();
    assert_eq!(
        writes.len(),
        1,
        "concurrent rejection must not retry or force the ref"
    );
    assert_eq!(writes[0].2["force"], false);
}

#[test]
fn book_replay_refuses_wrong_work_version_before_running_template_code() {
    let f = capture();
    let base = tree(&f, "base");
    let tmp = tempfile::tempdir().unwrap();
    projection(&f, tmp.path());
    for p in [
        json!({"repository":f["repository"],"id":"other-paper","version":2}),
        json!({"repository":f["repository"],"id":"khesin-li-2024-bipartite-encoder-equivalence","version":3}),
    ] {
        let e = hosted::book_publication_tree(
            &base,
            s(&f["refs"]["base"]),
            &p,
            tmp.path(),
            Path::new("absent-template"),
        )
        .unwrap_err();
        assert!(e.to_string().contains("exact saved work/version"), "{e}");
    }
    let p = json!({"repository":f["repository"],"id":"khesin-li-2024-bipartite-encoder-equivalence","version":2});
    let paper = read(&tmp.path().join("paper.json")).unwrap();
    let e = hosted::book_publication_tree(
        &base,
        s(&f["refs"]["base"]),
        &p,
        tmp.path(),
        Path::new("absent-template"),
    )
    .unwrap_err();
    assert!(
        matches!(e, Error::Io(_)),
        "actual unchanged edition must reach the native updater: {e}"
    );
    for pointer in [
        "/work/authors/0/name",
        "/work/lean_source/revision",
        "/work/title",
        "/files/source/sha256",
    ] {
        let mut changed = paper.clone();
        *changed.pointer_mut(pointer).unwrap() = json!("outside source/metadata change");
        write(&tmp.path().join("paper.json"), &changed).unwrap();
        let e = hosted::book_publication_tree(
            &base,
            s(&f["refs"]["base"]),
            &p,
            tmp.path(),
            Path::new("absent-template"),
        )
        .unwrap_err();
        assert!(
            e.to_string().contains("frozen paper metadata"),
            "{pointer}: {e}"
        );
    }
}

#[test]
fn collection_control_rebase_keeps_exact_success_and_book_source_rejection() {
    let controls = collection::deployment_files();
    let mut files = BTreeMap::from([
        ("paper.json".into(), b"frozen paper identity".to_vec()),
        ("versions/v2/paper.pdf".into(), b"%PDF-frozen".to_vec()),
        (
            ".github/workflows/pages.yml".into(),
            b"prior publisher control".to_vec(),
        ),
    ]);
    files.insert(
        collection::MARKER.into(),
        collection::ownership(&files, "example", &json!(2)),
    );
    let original = files
        .iter()
        .map(|(n, b)| (n.clone(), (b.clone(), "100644".into())))
        .collect();
    files.extend(controls);
    files.insert(
        collection::MARKER.into(),
        collection::ownership(&files, "example", &json!(2)),
    );
    let current: content::Tree = files
        .iter()
        .map(|(n, b)| (n.clone(), (b.clone(), "100644".into())))
        .collect();
    let mut captured = json!({"blobs":{}});
    let mut entries = BTreeMap::new();
    for (n, (b, m)) in &current {
        captured["blobs"][blob_sha(b)] = json!(b64(b));
        entries.insert(
            n.clone(),
            json!({"path":n,"type":"blob","sha":blob_sha(b),"mode":m}),
        );
    }
    let remote = State {
        branch: "main".into(),
        parent: "a".repeat(40),
        tree: String::new(),
        entries,
    };
    let p = json!({"id":"example","version":2,"repository":"mathesis-papers/example"});
    assert!(
        hosted::checked_control_rebase(&original, &remote, &p, &mut Captured(&captured), None)
            .is_ok()
    );
    for n in ["paper.json", "versions/v2/paper.pdf", ".mathesis/book.json"] {
        let mut changed = remote.clone();
        changed.entries.insert(n.into(), json!({"path":n,"type":"blob","sha":blob_sha(b"outside source change"),"mode":"100644"}));
        assert!(
            hosted::checked_control_rebase(&original, &changed, &p, &mut Captured(&captured), None)
                .is_err(),
            "{n}"
        );
    }
}

#[test]
#[ignore = "requires the candidate 0.8.1 template and matching prebuilt native helper; no media/provider writes"]
fn captured_080_book_updates_to_candidate_081_without_rewriting_owned_evidence() {
    let f = capture();
    let mut original = tree(&f, "current");
    assert_eq!(original.len(), 353);
    let config = |bytes: &[u8]| -> toml::Value {
        toml::from_str(std::str::from_utf8(bytes).unwrap()).unwrap()
    };
    assert_eq!(
        config(&original["template.d/mathesis.toml"].0)["template"]["version"].as_str(),
        Some("0.8.0")
    );
    let old_manifest = original["template.d/mathesis.manifest.json"].0.clone();
    let captured_pin = f["template_commit"].clone();
    assert_eq!(captured_pin, "5cdf555de3c77d55930693454002e3c42b0b3e77");
    let template = std::path::PathBuf::from(
        std::env::var_os("MATHESIS_CANDIDATE_TEMPLATE").expect("candidate 0.8.1 template"),
    );
    assert_eq!(
        config(&std::fs::read(template.join("template.d/mathesis.toml")).unwrap())["template"]
            ["version"]
            .as_str(),
        Some("0.8.1")
    );
    // Add opaque authored proof inputs to this real captured paper. These are
    // explicitly synthetic preservation fixtures, with no admission or credit.
    let owned = [
        ("lean/targets.json", "{\"synthetic_fixture\":true}\n"),
        (
            "lean/targets/sample/Target.lean",
            "-- exact target fixture\n",
        ),
        (
            "lean/proofs/sample/Solution.lean",
            "-- authored proof fixture\n",
        ),
        (
            "lean/proofs/sample/Modules/Helper.lean",
            "-- authored helper fixture\n",
        ),
        (
            "lean/preparation/sample/proposal.json",
            "{\"synthetic_proposal\":true}\n",
        ),
        (
            "lean/preparation/sample/audit.json",
            "{\"synthetic_audit\":true}\n",
        ),
        (
            "lean/environment/lean-toolchain",
            "leanprover/lean4:fixture\n",
        ),
        (
            ".github/workflows/paper-proof.yml",
            "name: Owned proof policy fixture\n",
        ),
        (
            ".github/workflows/paper-publish.yml",
            "name: Owned receipt policy fixture\n",
        ),
    ];
    for (name, bytes) in owned {
        assert!(!original.contains_key(name));
        original.insert(name.into(), (bytes.as_bytes().to_vec(), "100644".into()));
    }
    original
        .get_mut(".github/workflows/paper-proof.yml")
        .unwrap()
        .1 = "100755".into();
    let tmp = tempfile::tempdir().unwrap();
    projection(&f, tmp.path());
    let p = json!({"repository":f["repository"],"id":"khesin-li-2024-bipartite-encoder-equivalence","version":2});
    let updated = hosted::book_publication_tree(
        &original,
        s(&f["refs"]["current"]),
        &p,
        tmp.path(),
        &template,
    )
    .unwrap();
    // Also exercise the ordinary author entrypoint on the complete captured
    // repository, including the installed external engine and all owned data.
    // Compare its full result to the catalog adapter's planned transaction.
    let materialized = tempfile::tempdir().unwrap();
    for (name, (bytes, mode)) in &original {
        put_file(&materialized.path().join(name), bytes, mode).unwrap();
    }
    let binary = std::env::var_os("MATHESIS_LAYER_BIN").expect("matching native candidate helper");
    let revision = cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap();
    let output = std::process::Command::new(binary)
        .arg("--root")
        .arg(materialized.path())
        .arg("--layer-assets")
        .arg(template.join("docs/layer-mathesis"))
        .args(["update-layer", "--source"])
        .arg(&template)
        .args(["--to", &revision])
        .env("MATHESIS_LAYER_NO_BUILD", "1")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "actual native update-layer: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: content::Tree = files(materialized.path(), &["build"])
        .unwrap()
        .into_iter()
        .map(|(name, bytes)| {
            let mode = mode(&materialized.path().join(&name)).unwrap();
            (name, (bytes, mode))
        })
        .collect();
    assert_eq!(
        actual, updated,
        "ordinary native updater and catalog transaction must agree on every file byte and mode"
    );
    assert_eq!(
        config(&updated["template.d/mathesis.toml"].0)["template"]["version"].as_str(),
        Some("0.8.1")
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&updated["template.d/mathesis.manifest.json"].0).unwrap()
            ["version"],
        "0.8.1"
    );
    // Every source/version/book/packet/proof/policy byte and mode stays frozen.
    for (name, row) in &original {
        if name.starts_with("versions/")
            || name.starts_with("manuscript/")
            || name.starts_with("books/")
            || name.starts_with("lean/")
            || name.starts_with("formalization/")
            || name.starts_with(".mathesis/")
            || [
                "paper.json",
                "paper.pdf",
                "CITATION.cff",
                "trureturing.lock.json",
                ".github/workflows/paper-proof.yml",
                ".github/workflows/paper-publish.yml",
            ]
            .contains(&name.as_str())
        {
            assert_eq!(updated.get(name), Some(row), "frozen owned evidence {name}");
        }
    }
    assert_eq!(f["template_commit"], captured_pin);
    assert_eq!(
        tree(&f, "current")["template.d/mathesis.manifest.json"].0,
        old_manifest
    );
    assert!(String::from_utf8_lossy(&updated["README.md"].0).contains("CONTRIBUTE.md"));
    let changed: Vec<_> = original
        .keys()
        .chain(updated.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|name| original.get(*name) != updated.get(*name))
        .collect();
    assert!(!changed.is_empty());
    println!("Actual captured 0.8.0 -> candidate 0.8.1: {} original files (353 captured + 9 synthetic preservation inputs), {} resulting files, {} changed paths; original pin {} and all frozen manuscript/version/book/proof/packet/policy bytes and modes retained. No provider writes or Lean execution.", original.len(), updated.len(), changed.len(), captured_pin);
}

#[test]
#[ignore = "requires the admitted native template and its matching prebuilt mathesis-layer helper; no media/provider writes"]
fn actual_book_updater_replays_publication_failure_and_rejects_base_customizations() {
    let f = capture();
    let base = tree(&f, "base");
    let current = tree(&f, "current");
    let template = std::path::PathBuf::from(
        std::env::var("MATHESIS_NATIVE_TEMPLATE").expect("admitted template"),
    );
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap(),
        f["template_commit"]
    );
    let tmp = tempfile::tempdir().unwrap();
    projection(&f, tmp.path());
    let p = json!({"repository":f["repository"],"id":"khesin-li-2024-bipartite-encoder-equivalence","version":2});
    let expected =
        hosted::book_publication_tree(&base, s(&f["refs"]["base"]), &p, tmp.path(), &template)
            .unwrap();
    assert_eq!(
        expected, current,
        "real ordinary publisher transforms must reproduce the complete current tree"
    );
    let paths = hosted::checked_book_rebase(&base, &expected, &state(&f, "current")).unwrap();
    assert_eq!(paths.len(), 58);
    assert_eq!(expected.len(), 353);
    // Paper-owned target, proof and policy files survive the ordinary book
    // update as opaque original source, including executable mode identity.
    let owned = [
        (
            "lean/targets.json",
            b"{\"synthetic_fixture\":true}\n".as_slice(),
        ),
        (
            "lean/targets/sample/Target.lean",
            b"-- target fixture\n".as_slice(),
        ),
        (
            "lean/proofs/sample/Solution.lean",
            b"-- proof fixture\n".as_slice(),
        ),
        (
            "lean/proofs/sample/Modules/Helper.lean",
            b"-- helper fixture\n".as_slice(),
        ),
        (
            ".github/workflows/paper-proof.yml",
            b"name: Owned proof fixture\n".as_slice(),
        ),
        (
            ".github/workflows/paper-publish.yml",
            b"name: Owned receipt fixture\n".as_slice(),
        ),
    ];
    let mut opted_in = base.clone();
    let mut expected_with_paper = current.clone();
    for (name, bytes) in owned {
        let row = (bytes.to_vec(), "100644".into());
        opted_in.insert(name.into(), row.clone());
        expected_with_paper.insert(name.into(), row);
    }
    assert_eq!(
        hosted::book_publication_tree(&opted_in, s(&f["refs"]["base"]), &p, tmp.path(), &template)
            .unwrap(),
        expected_with_paper,
        "ordinary publication preserves the opted-in paper workspace and all frozen files"
    );
    // site.toml is book-owned. The admitted hook migration preserves comments;
    // planning may succeed, but the rebase fence must refuse to discard them.
    let note = b"\n# owner customization\n";
    let mut commented = base.clone();
    commented
        .get_mut("site.toml")
        .unwrap()
        .0
        .extend_from_slice(note);
    let replay =
        hosted::book_publication_tree(&commented, s(&f["refs"]["base"]), &p, tmp.path(), &template)
            .unwrap();
    let mut preserved = current.clone();
    preserved
        .get_mut("site.toml")
        .unwrap()
        .0
        .extend_from_slice(note);
    assert_eq!(
        replay, preserved,
        "owner comment must survive the real updater"
    );
    let error =
        hosted::checked_book_rebase(&commented, &replay, &state(&f, "current")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("outside exact publisher book deployment"),
        "{error}"
    );
    // Semantic hook changes go through the native recognizer; layer claims and
    // executable changes go through configuration and three-way ownership gates.
    for (n, gate) in [
        ("site.toml", "site.post_build is customized"),
        (
            "template.d/mathesis.toml",
            "customized Mathesis layer configuration bytes",
        ),
        (
            "docs/layer-mathesis/scripts/site.py",
            "native Mathesis layer ownership preview failed",
        ),
    ] {
        let mut altered = base.clone();
        let data = &mut altered.get_mut(n).unwrap().0;
        if n.ends_with(".toml") {
            let mut cfg: toml::Value = toml::from_str(std::str::from_utf8(data).unwrap()).unwrap();
            if n == "site.toml" {
                cfg["site"]["post_build"] =
                    toml::Value::Array(vec![toml::Value::String("custom-book-owner".into())]);
            } else {
                cfg["managed"]["paths"]
                    .as_array_mut()
                    .unwrap()
                    .push(toml::Value::String("books/".into()));
            }
            *data = toml::to_string(&cfg).unwrap().into_bytes();
        } else {
            data.extend_from_slice(b"\nraise RuntimeError('owner-specific site hook')\n");
        }
        let error = hosted::book_publication_tree(
            &altered,
            s(&f["refs"]["base"]),
            &p,
            tmp.path(),
            &template,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains(gate),
            "base customization {n}: {error}"
        );
    }
    // Ownership also protects comments on layer metadata and managed scripts.
    for n in [
        "template.d/mathesis.toml",
        "docs/layer-mathesis/scripts/site.py",
    ] {
        let mut altered = base.clone();
        altered.get_mut(n).unwrap().0.extend_from_slice(note);
        assert!(
            hosted::book_publication_tree(
                &altered,
                s(&f["refs"]["base"]),
                &p,
                tmp.path(),
                &template
            )
            .is_err(),
            "base customization {n}"
        );
    }
    let before: BTreeSet<_> = base.keys().collect();
    assert_eq!(before.len(), 337);
}

#[test]
#[ignore = "requires the admitted native template and matching helper; source replay only, no rendering or provider writes"]
fn ordinary_book_guidance_and_saved_recovery_share_one_exact_deployment_plan() {
    use mathesis_catalog_control::guidance;
    let f = capture();
    let base = tree(&f, "base");
    let old_replay = tree(&f, "current");
    let template = std::path::PathBuf::from(
        std::env::var("MATHESIS_NATIVE_TEMPLATE").expect("admitted template"),
    );
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap(),
        f["template_commit"]
    );
    let tmp = tempfile::tempdir().unwrap();
    projection(&f, tmp.path());
    let projected_front = format!("# Current SDK projection\n{}", guidance::SECTION);
    atomic(&tmp.path().join("README.md"), projected_front.as_bytes()).unwrap();
    atomic(&tmp.path().join("CONTRIBUTING.md"), guidance::CONTRIBUTING).unwrap();
    write(&tmp.path().join(".mathesis/generated.json"), &json!({
        "generated_paths":["README.md","CONTRIBUTING.md"],
        "sha256":{"README.md":sha(projected_front.as_bytes()),"CONTRIBUTING.md":sha(guidance::CONTRIBUTING)}
    })).unwrap();
    let p = json!({"repository":f["repository"],"id":"khesin-li-2024-bipartite-encoder-equivalence","version":2});
    let replay =
        hosted::book_publication_tree(&base, s(&f["refs"]["base"]), &p, tmp.path(), &template)
            .unwrap();
    let readme = std::str::from_utf8(&replay["README.md"].0).unwrap();
    assert!(!readme.starts_with("# Current SDK projection"));
    assert!(readme.contains(guidance::SECTION));
    assert_eq!(replay["CONTRIBUTING.md"].0, guidance::CONTRIBUTING);
    let original_suffix =
        &old_replay["README.md"].0[collection::front_prefix(&old_replay["README.md"].0)
            .unwrap()
            .len()..];
    assert!(replay["README.md"].0.ends_with(original_suffix));
    let remote = State {
        branch: "main".into(),
        parent: "a".repeat(40),
        tree: String::new(),
        entries: replay
            .iter()
            .map(|(n, (b, m))| {
                (
                    n.clone(),
                    json!({"path":n,"type":"blob","mode":m,"sha":blob_sha(b)}),
                )
            })
            .collect(),
    };
    assert!(
        hosted::checked_book_rebase(&base, &old_replay, &remote).is_err(),
        "the previous snapshot/runtime-only replay must reproduce the guide regression"
    );
    hosted::checked_book_rebase(&base, &replay, &remote).unwrap();
    let changed: BTreeSet<_> = old_replay
        .keys()
        .chain(replay.keys())
        .filter(|n| old_replay.get(*n) != replay.get(*n))
        .map(|n| n.as_str())
        .collect();
    assert_eq!(
        changed,
        BTreeSet::from(["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"])
    );
    for name in [
        "lean/targets.json",
        "lean/targets/new/Target.lean",
        "lean/proofs/new/Solution.lean",
        ".github/workflows/paper-proof.yml",
        ".github/workflows/paper-publish.yml",
    ] {
        let mut advanced = remote.clone();
        advanced.entries.insert(name.into(),json!({"path":name,"type":"blob","mode":"100644","sha":blob_sha(b"independent paper contribution")}));
        assert!(
            hosted::checked_book_rebase(&base, &replay, &advanced).is_err(),
            "new paper-owned file {name} still needs independent integration"
        );
    }
}
