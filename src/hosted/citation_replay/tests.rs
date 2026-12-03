use super::*;
use std::io::Read;

struct Fixture {
    _temp: tempfile::TempDir,
    original: content::Tree,
    projection: PathBuf,
    provenance: Value,
    final_history: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(
            include_bytes!(
                "../../../tests/fixtures/material-recovery/morken-v3-citation-history.json.gz"
            )
            .as_slice(),
        )
        .read_to_end(&mut bytes)
        .unwrap();
        let captured: Value = serde_json::from_slice(&bytes).unwrap();
        let blobs: BTreeMap<_, _> = object(&captured["blobs"])
            .unwrap()
            .iter()
            .map(|(hash, value)| {
                let bytes = unb64(s(value)).unwrap();
                assert_eq!(*hash, sha(&bytes));
                (hash.clone(), bytes)
            })
            .collect();
        let original = object(&captured["original"])
            .unwrap()
            .iter()
            .map(|(path, row)| {
                (
                    path.clone(),
                    (blobs[s(&row["sha256"])].clone(), s(&row["mode"]).into()),
                )
            })
            .collect();
        let temp = tempfile::tempdir().unwrap();
        let repo = captured["provenance"]["repository"]
            .as_str()
            .unwrap()
            .strip_prefix("mathesis-papers/")
            .unwrap();
        let projection = temp.path().join("output/papers").join(repo);
        for (path, row) in object(&captured["projection"]).unwrap() {
            atomic(&projection.join(path), &blobs[s(&row["sha256"])]).unwrap();
        }
        let work = s(&captured["provenance"]["work"]);
        write(
            &temp.path().join("plan.json"),
            &json!({"mapping":{work:repo},"config":{"repository_aliases":{work:[work]}}}),
        )
        .unwrap();
        Self {
            _temp: temp,
            original,
            projection,
            provenance: captured["provenance"].clone(),
            final_history: blobs[s(&captured["final_history_sha256"])].clone(),
        }
    }

    fn remote(&self, tree: &content::Tree) -> crate::github::State {
        crate::github::State {
            branch: "main".into(),
            parent: s(&self.provenance["saved_base"]).into(),
            tree: String::new(),
            entries: tree_entries(tree),
        }
    }

    fn snapshot(&self, tree: &content::Tree) -> Result<BTreeMap<String, Vec<u8>>> {
        crate::publisher::publication_snapshot(
            &mut SavedBook(tree),
            self.provenance["repository"]
                .as_str()
                .unwrap()
                .strip_prefix("mathesis-papers/")
                .unwrap(),
            &self.remote(tree),
            &self.projection,
        )
    }
}

#[test]
fn actual_morken_saved_base_replays_only_the_sealed_first_archive() {
    let f = Fixture::new();
    assert_eq!(f.provenance["run"], 47007847575u64);
    assert_eq!(
        sha(&fs::read(f.projection.join("paper.json")).unwrap()),
        f.provenance["stage_metadata_sha256"]
    );
    assert_eq!(
        sha(&fs::read(f.projection.join(".mathesis/publication-citation.json")).unwrap()),
        f.provenance["stage_citation_sha256"]
    );
    assert!(f
        .snapshot(&f.original)
        .unwrap_err()
        .to_string()
        .contains("citation immutable history differs"));
    let before = f.original.clone();
    let replay = baseline(&f.original, &f.projection).unwrap().unwrap();
    assert_eq!(f.original, before);
    assert_eq!(replay.len(), f.original.len() + 3);
    assert_eq!(replay[HISTORY].0, f.final_history);
    let old: Value = serde_json::from_slice(&f.original[HISTORY].0).unwrap();
    let new: Value = serde_json::from_slice(&replay[HISTORY].0).unwrap();
    assert_eq!(old["sha256"].as_object().unwrap().len(), 16);
    assert_eq!(new["sha256"].as_object().unwrap().len(), 19);
    assert_eq!(old["source_commit"], new["source_commit"]);
    for (path, value) in &f.original {
        if path != HISTORY {
            assert_eq!(replay[path], *value, "{path}");
        }
    }
    let updates = f.snapshot(&replay).unwrap();
    assert_eq!(updates[HISTORY], f.final_history);
    for path in ["paper.json", "paper.pdf", "source.archive"] {
        let path = format!("versions/v3/publication/{path}");
        assert_eq!(updates[&path], replay[&path].0);
    }
    assert!(baseline(&replay, &f.projection).unwrap().is_none());
}

#[test]
fn historical_hashes_source_commit_and_extra_versions_cannot_be_reinterpreted() {
    for mutation in ["historical_hash", "source_commit", "extra_version"] {
        let mut f = Fixture::new();
        let mut history: Value = serde_json::from_slice(&f.original[HISTORY].0).unwrap();
        match mutation {
            "historical_hash" => history["sha256"]["versions/v3/README.md"] = json!("0".repeat(64)),
            "source_commit" => history["source_commit"] = json!("0".repeat(40)),
            "extra_version" => {
                history["sha256"]["versions/v4/publication/paper.json"] = json!("0".repeat(64))
            }
            _ => unreachable!(),
        }
        f.original.get_mut(HISTORY).unwrap().0 = packed(&history);
        assert!(
            baseline(&f.original, &f.projection)
                .unwrap_err()
                .to_string()
                .contains("not the sealed three-file archive extension"),
            "{mutation}"
        );
    }
}

#[test]
fn partial_archives_and_changed_same_version_metadata_or_binary_stay_rejected() {
    let mut f = Fixture::new();
    f.original.insert(
        "versions/v3/publication/paper.pdf".into(),
        (
            fs::read(f.projection.join("paper.pdf")).unwrap(),
            "100644".into(),
        ),
    );
    assert!(baseline(&f.original, &f.projection)
        .unwrap_err()
        .to_string()
        .contains("entirely absent"));
    let f = Fixture::new();
    let mut metadata = read(&f.projection.join("paper.json")).unwrap();
    metadata["work"]["title"] = json!("A changed same-version mathematical result");
    write(&f.projection.join("paper.json"), &metadata).unwrap();
    assert!(baseline(&f.original, &f.projection).is_err());
    let f = Fixture::new();
    atomic(&f.projection.join("source.archive"), b"changed source").unwrap();
    assert!(baseline(&f.original, &f.projection).is_err());
}

#[test]
fn replay_does_not_bypass_historical_file_or_full_remote_tree_checks() {
    let mut f = Fixture::new();
    f.original
        .get_mut("versions/v3/README.md")
        .unwrap()
        .0
        .push(b'!');
    let replay = baseline(&f.original, &f.projection).unwrap().unwrap();
    assert!(f
        .snapshot(&replay)
        .unwrap_err()
        .to_string()
        .contains("historical manuscript changed"));
    let f = Fixture::new();
    let replay = baseline(&f.original, &f.projection).unwrap().unwrap();
    let mut remote = f.remote(&replay);
    assert!(checked_book_rebase(&f.original, &replay, &remote).is_ok());
    remote.entries.insert("unrelated-human-file.txt".into(), json!({"path":"unrelated-human-file.txt","sha":"0".repeat(40),"mode":"100644","type":"blob"}));
    assert!(checked_book_rebase(&f.original, &replay, &remote).is_err());
}
