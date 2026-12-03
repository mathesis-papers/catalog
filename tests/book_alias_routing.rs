use mathesis_catalog_control::{collection, common::*, content};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path, process::Command};

const ORIGINAL: &str = "copeland-a131758";
const CURRENT: &str = "10.5281-zenodo.24445682-exact-contents-in-copeland-s-polynomial-content-conjecture-via-carlitz-s";

fn native_check(template: &Path, root: &Path) -> std::process::Output {
    Command::new("bash")
        .arg(template.join("docs/layer-mathesis/mathesis"))
        .arg("--root")
        .arg(root)
        .args(["check", "--complete"])
        .env("MATHESIS_LAYER_NO_BUILD", "1")
        .output()
        .unwrap()
}

fn detail(output: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
#[ignore = "exact public Copeland snapshot and admitted a794 native runtime selected by caller; no network/model/Lean/publication"]
fn actual_copeland_alias_replays_the_sealed_projection_and_passes_full_native_check() {
    let source = std::path::PathBuf::from(
        std::env::var_os("MATHESIS_COPELAND_REPLAY").expect("original public snapshot"),
    );
    let template = std::path::PathBuf::from(
        std::env::var_os("MATHESIS_NATIVE_TEMPLATE").expect("admitted template"),
    );
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD"], Some(&source)).unwrap(),
        "f7e894f2031544bdf96a8f2d591616dd61244e66"
    );
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD^{tree}"], Some(&source)).unwrap(),
        "9b26611033f56bb6390dea8094c945e899ce0695"
    );
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap(),
        "a794a7c2bb9f4d45163a5a4ec7cde4d24cfafed9"
    );
    assert_eq!(
        cmd(
            &["git", "status", "--porcelain", "--untracked-files=no"],
            Some(&template)
        )
        .unwrap(),
        ""
    );
    let tree = content::tracked_tree(&source).unwrap();
    let original: BTreeMap<_, _> = tree
        .iter()
        .map(|(p, (b, _))| (p.clone(), b.clone()))
        .collect();
    assert_eq!(
        sha(&original["paper.json"]),
        "584d5229018a6bc34862a8e2ca6280733f4ec009a3eb86d6945a5221eee4e326"
    );
    let frozen = "versions/v2/publication/paper.json";
    assert_eq!(
        sha(&original[frozen]),
        "9e2ad29d8fa53ab9be393a380331ab63790209861ee01bf5269e2332691c9f79"
    );
    // The current projection was sealed in production run 47050590410. Only
    // repository navigation differs from the frozen publication descriptor.
    let mut projection: Value = serde_json::from_slice(&original[frozen]).unwrap();
    projection["work"]["repository_name"] = json!(CURRENT);
    assert_eq!(
        sha(&packed(&projection)),
        "5990c83607e7901edd806f92c04e6c405aecb48304ce320c261ddf5291cc1314"
    );
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for (path, (bytes, mode)) in &tree {
        put_file(&root.join(path), bytes, mode).unwrap();
    }
    let before = native_check(&template, root);
    assert!(!before.status.success());
    assert!(
        detail(&before).contains("site repository differs from the same-version publication"),
        "{}",
        detail(&before)
    );

    let adapted = collection::relocate_book(
        &original,
        ORIGINAL,
        CURRENT,
        &format!("mathesis-papers/{ORIGINAL}"),
    )
    .unwrap();
    let allowed = [
        "paper.json",
        ".mathesis/generated.json",
        "site.toml",
        "README.md",
    ];
    assert_eq!(adapted.len(), original.len());
    for (path, bytes) in &original {
        if !allowed.contains(&path.as_str()) {
            assert_eq!(adapted[path], *bytes, "{path}");
        }
    }
    let mut descriptor: Value = serde_json::from_slice(&adapted["paper.json"]).unwrap();
    descriptor["work"]["repository_name"] = json!(ORIGINAL);
    assert_eq!(
        descriptor,
        serde_json::from_slice::<Value>(&original["paper.json"]).unwrap()
    );
    assert_eq!(
        collection::relocate_book(
            &adapted,
            ORIGINAL,
            CURRENT,
            &format!("mathesis-papers/{ORIGINAL}")
        )
        .unwrap(),
        adapted
    );
    for path in allowed {
        atomic(&root.join(path), &adapted[path]).unwrap();
    }
    let after = native_check(&template, root);
    assert!(after.status.success(), "{}", detail(&after));
    assert!(detail(&after).contains("Mathesis check:"));
    let repeated = native_check(&template, root);
    assert!(repeated.status.success(), "{}", detail(&repeated));
    for (path, bytes) in &adapted {
        let location = root.join(path);
        let actual = if tree[path].1 == "120000" {
            fs::read_link(&location)
                .unwrap()
                .to_string_lossy()
                .as_bytes()
                .to_vec()
        } else {
            fs::read(&location).unwrap()
        };
        assert_eq!(actual, *bytes, "{path}");
        assert_eq!(mode(&location).unwrap(), tree[path].1, "{path}");
    }

    // Both already-admitted routes remain valid. The legacy registration and
    // frozen descriptor are unchanged; neither grants a foreign alias.
    let site = String::from_utf8(adapted["site.toml"].clone()).unwrap();
    let old_site = site.replace(
        &format!("https://papers.trureturing.org/{CURRENT}/"),
        &format!("https://papers.trureturing.org/{ORIGINAL}/"),
    );
    atomic(&root.join("site.toml"), old_site.as_bytes()).unwrap();
    let old_front = Command::new("bash")
        .arg(template.join("docs/layer-mathesis/mathesis"))
        .arg("--root")
        .arg(root)
        .arg("front")
        .env("MATHESIS_LAYER_NO_BUILD", "1")
        .output()
        .unwrap();
    assert!(old_front.status.success(), "{}", detail(&old_front));
    let old = native_check(&template, root);
    assert!(old.status.success(), "{}", detail(&old));
    let foreign = site.replace(
        &format!("https://papers.trureturing.org/{CURRENT}/"),
        "https://papers.trureturing.org/foreign-alias/",
    );
    atomic(&root.join("site.toml"), foreign.as_bytes()).unwrap();
    assert!(!native_check(&template, root).status.success());
    atomic(&root.join("site.toml"), site.as_bytes()).unwrap();
    atomic(&root.join("README.md"), &adapted["README.md"]).unwrap();
    let mut corrupted = original[frozen].clone();
    corrupted.push(b' ');
    atomic(&root.join(frozen), &corrupted).unwrap();
    let invalid = native_check(&template, root);
    assert!(!invalid.status.success());
    assert!(
        detail(&invalid).contains("collection-history bytes differ"),
        "{}",
        detail(&invalid)
    );
    atomic(&root.join(frozen), &original[frozen]).unwrap();
    let mut unowned = adapted["paper.json"].clone();
    unowned.push(b' ');
    atomic(&root.join("paper.json"), &unowned).unwrap();
    let invalid = native_check(&template, root);
    assert!(!invalid.status.success());
    assert!(
        detail(&invalid).contains("generated hash mismatch"),
        "{}",
        detail(&invalid)
    );
    assert_eq!(fs::read(root.join(frozen)).unwrap(), original[frozen]);
    assert_eq!(content::tracked_tree(&source).unwrap(), tree);
    println!(
        "Copeland f7e894f: original complete-check rejected canonical routing; authenticated root-only relocation passed twice; historical registration preserved; foreign routing, frozen-history tamper and generated-hash tamper rejected"
    );
}
