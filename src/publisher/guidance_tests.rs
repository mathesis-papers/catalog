use super::*;
use std::io::Read;

#[test]
fn ordinary_book_plan_combines_navigation_guidance_and_the_native_readme_suffix() {
    let mut capture = Vec::new();
    flate2::read::GzDecoder::new(
        include_bytes!("../../tests/fixtures/owned-guidance.json.gz").as_slice(),
    )
    .read_to_end(&mut capture)
    .unwrap();
    let capture: Value = serde_json::from_slice(&capture).unwrap();
    let mut originals: BTreeMap<_, _> = object(&capture["mccormack"]["files"])
        .unwrap()
        .iter()
        .map(|(path, bytes)| (path.clone(), unb64(s(bytes)).unwrap()))
        .collect();
    // The captured collection supplies the frozen catalog prefix. Give it the
    // same generated-front boundary required by an existing book repository.
    originals
        .get_mut("README.md")
        .unwrap()
        .extend_from_slice(collection::FRONT.as_bytes());
    originals
        .get_mut("README.md")
        .unwrap()
        .extend_from_slice(b"Original repository map\n");
    struct Original<'a>(&'a BTreeMap<String, Vec<u8>>);
    impl Api for Original<'_> {
        fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
            panic!("planning must not mutate GitHub");
        }
        fn blob(&mut self, _: &str, row: &Value) -> Result<Vec<u8>> {
            self.0
                .values()
                .find(|bytes| row["sha"] == blob_sha(bytes))
                .cloned()
                .ok_or_else(|| Error::Invalid("uncaptured ownership input".into()))
        }
    }
    let remote = State {
        branch: "main".into(),
        parent: "a".repeat(40),
        tree: "b".repeat(40),
        entries: originals
            .iter()
            .map(|(path, bytes)| {
                (
                    path.clone(),
                    json!({"path":path,"type":"blob","sha":blob_sha(bytes),"mode":"100644"}),
                )
            })
            .collect(),
    };
    let mut paper: Value = serde_json::from_slice(&originals["paper.json"]).unwrap();
    let name = format!("{}-renamed", s(&paper["work"]["repository_name"]));
    paper["work"]["repository_name"] = json!(name);
    let paper = packed(&paper);
    let mut navigation: Value =
        serde_json::from_slice(&originals[".mathesis/generated.json"]).unwrap();
    navigation["sha256"]["paper.json"] = json!(sha(&paper));
    let temp = tempfile::tempdir().unwrap();
    let projection = temp.path();
    let readme = format!("# Current SDK reference\n{}", crate::guidance::SECTION);
    atomic(&projection.join("README.md"), readme.as_bytes()).unwrap();
    atomic(
        &projection.join("CONTRIBUTING.md"),
        crate::guidance::CONTRIBUTING,
    )
    .unwrap();
    atomic(&projection.join("paper.json"), &paper).unwrap();
    write(&projection.join(".mathesis/generated.json"),&json!({"generated_paths":["README.md","CONTRIBUTING.md"],
        "sha256":{"README.md":sha(readme.as_bytes()),"CONTRIBUTING.md":sha(crate::guidance::CONTRIBUTING)}})).unwrap();
    let guided =
        crate::guidance::plan(&mut Original(&originals), &name, &remote, projection).unwrap();
    let guided_marker: Value = serde_json::from_slice(&guided[".mathesis/generated.json"]).unwrap();
    let mut native_readme = collection::front_prefix(&originals["README.md"])
        .unwrap_or(&originals["README.md"])
        .to_vec();
    native_readme.extend_from_slice(collection::FRONT.as_bytes());
    native_readme.extend_from_slice(b"Native repository map and current reading links\n");
    let mut updates = BTreeMap::from([
        ("paper.json".into(), paper.clone()),
        (".mathesis/generated.json".into(), packed(&navigation)),
        ("README.md".into(), native_readme),
    ]);
    merge_book_guidance(
        &mut Original(&originals),
        &name,
        &remote,
        projection,
        &mut updates,
    )
    .unwrap();
    let marker: Value = serde_json::from_slice(&updates[".mathesis/generated.json"]).unwrap();
    assert_eq!(
        marker["sha256"]["paper.json"],
        sha(&paper),
        "guidance must not restore the old repository metadata hash"
    );
    assert_eq!(
        marker["sha256"]["README.md"],
        sha(collection::front_prefix(&updates["README.md"]).unwrap())
    );
    assert_eq!(
        marker["sha256"]["CONTRIBUTING.md"],
        sha(&updates["CONTRIBUTING.md"])
    );
    assert_eq!(
        marker["snapshot_identity"],
        guided_marker["snapshot_identity"]
    );
    assert!(updates["README.md"].ends_with(b"Native repository map and current reading links\n"));
    let mut restored = marker;
    restored["sha256"]["paper.json"] = guided_marker["sha256"]["paper.json"].clone();
    assert_eq!(
        restored, guided_marker,
        "only the independently planned paper hash joins the guidance manifest"
    );
}

fn ownership() -> (Value, Value, Value, Vec<u8>) {
    let paper = packed(&json!({"work":{"repository_name":"current-paper","version":3}}));
    let base = json!({"generated_paths":["README.md","CONTRIBUTING.md","paper.json","paper.pdf"],
        "sha256":{"README.md":"a".repeat(64),"CONTRIBUTING.md":"b".repeat(64),
            "paper.json":"c".repeat(64),"paper.pdf":"d".repeat(64)},
        "generator_version":"0.1.0","snapshot_identity":"original snapshot"});
    let mut navigation = base.clone();
    navigation["sha256"]["paper.json"] = json!(sha(&paper));
    let mut guide = base.clone();
    guide["sha256"]["README.md"] = json!("e".repeat(64));
    guide["sha256"]["CONTRIBUTING.md"] = json!("f".repeat(64));
    guide["snapshot_identity"] = json!(compact_digest(&guide["sha256"]));
    (base, navigation, guide, paper)
}

#[test]
fn navigation_and_guidance_keep_their_exact_disjoint_ownership_changes() {
    let (base, navigation, guide, paper) = ownership();
    let result = merge_book_guidance_marker(
        &packed(&base),
        &packed(&navigation),
        &packed(&guide),
        Some(&paper),
    )
    .unwrap();
    let merged: Value = serde_json::from_slice(&result).unwrap();
    assert_eq!(merged["sha256"]["paper.json"], sha(&paper));
    for name in ["README.md", "CONTRIBUTING.md"] {
        assert_eq!(merged["sha256"][name], guide["sha256"][name]);
    }
    assert_eq!(merged["snapshot_identity"], guide["snapshot_identity"]);
    assert_ne!(
        merged["snapshot_identity"],
        compact_digest(&merged["sha256"]),
        "navigation must preserve the actual prior guidance snapshot identity"
    );
    let mut restored = merged;
    restored["sha256"]["paper.json"] = base["sha256"]["paper.json"].clone();
    for name in ["README.md", "CONTRIBUTING.md"] {
        restored["sha256"][name] = base["sha256"][name].clone();
    }
    restored["snapshot_identity"] = base["snapshot_identity"].clone();
    assert_eq!(
        restored, base,
        "all scientific hashes, ownership paths and provenance survive"
    );
}

#[test]
fn overlapping_unknown_or_partial_ownership_deltas_are_refused() {
    for side in ["navigation", "guidance"] {
        for mutation in [
            "source",
            "unknown",
            "paths",
            "partial",
            "operational_hash",
            "shape",
            "snapshot",
        ] {
            let (base, mut navigation, mut guide, paper) = ownership();
            let changed = if side == "navigation" {
                &mut navigation
            } else {
                &mut guide
            };
            match mutation {
                "source" => changed["sha256"]["paper.pdf"] = json!("0".repeat(64)),
                "unknown" => changed["sha256"]["unowned.lean"] = json!("0".repeat(64)),
                "paths" => changed["generated_paths"] = json!(["paper.json"]),
                "partial" => {
                    changed["sha256"]
                        .as_object_mut()
                        .unwrap()
                        .remove("paper.pdf");
                }
                "operational_hash" => {
                    changed["sha256"]
                        .as_object_mut()
                        .unwrap()
                        .remove("README.md");
                }
                "shape" => *changed = json!(false),
                "snapshot" => changed["snapshot_identity"] = json!("another snapshot"),
                _ => unreachable!(),
            }
            assert!(
                merge_book_guidance_marker(
                    &packed(&base),
                    &packed(&navigation),
                    &packed(&guide),
                    Some(&paper)
                )
                .is_err(),
                "{side}/{mutation}"
            );
        }
    }
    let (base, navigation, guide, _) = ownership();
    for paper in [None, Some(b"unrelated metadata".as_slice())] {
        assert!(merge_book_guidance_marker(
            &packed(&base),
            &packed(&navigation),
            &packed(&guide),
            paper
        )
        .is_err());
    }
}
