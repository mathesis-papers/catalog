use super::*;

const REGISTRY: &str = "https://zenodo.org/api/records/24626946";

fn capture() -> Value {
    serde_json::from_str(include_str!("../fixtures/doi-declared-version.json")).unwrap()
}

fn verify(paper: &Value, record: &Value, fetch: &dyn doi::Fetch) -> Result<Value> {
    doi::verify_record(record, &paper["work"], &paper["files"], fetch)
}

// Retain the actual metadata shape, authors, labels and DOI relations, but bind
// small synthetic payloads explicitly. These bytes are not the published paper.
fn replay() -> (tempfile::TempDir, Value, Value, PublicationFetch) {
    let fixture = capture();
    let mut paper = fixture["paper"].clone();
    let mut record = fixture["record"].clone();
    let root = tempfile::tempdir().unwrap();
    let mut fetch = PublicationFetch::default();
    for (index, kind, key, bytes) in [
        (0, "pdf", "paper.pdf", b"frozen regression PDF".as_slice()),
        (
            1,
            "source",
            "source-v1.zip",
            b"frozen regression source archive".as_slice(),
        ),
    ] {
        paper["work"][kind]["bytes"] = json!(bytes.len());
        paper["work"][kind]["sha256"] = json!(sha(bytes));
        paper["work"]["versions"][0][kind]["bytes"] = json!(bytes.len());
        paper["work"]["versions"][0][kind]["sha256"] = json!(sha(bytes));
        paper["files"][kind]["bytes"] = json!(bytes.len());
        paper["files"][kind]["sha256"] = json!(sha(bytes));
        paper["files"][kind]["public_sha256"] = json!(sha(bytes));
        record["files"][index]["size"] = json!(bytes.len());
        atomic(&root.path().join(s(&paper["files"][kind]["path"])), bytes).unwrap();
        fetch
            .0
            .insert(format!("{REGISTRY}/files/{key}/content"), bytes.to_vec());
    }
    write(&root.path().join("paper.json"), &paper).unwrap();
    fetch.0.insert(REGISTRY.into(), packed(&record));
    (root, paper, record, fetch)
}

#[test]
fn actual_v1_0_metadata_reaches_artifact_verification_without_claiming_missing_bytes() {
    let fixture = capture();
    let paper = &fixture["paper"];
    assert_eq!(paper["work"]["current_version"], 1);
    assert_eq!(paper["work"]["versions"][0]["revision"], "1");
    assert_eq!(paper["work"]["version_label"], "v1.0");
    assert_eq!(fixture["record"]["metadata"]["version"], "v1.0");
    for (kind, bytes, hash) in [
        (
            "pdf",
            896517,
            "e3c392b39a07ec9d60c55753d9ff5140bd24a830343c83e139c94fbb350c9794",
        ),
        (
            "source",
            312433,
            "0da223c03ce19fdb473b6c5b9a8b4be65effc647bc8817e67e7d607ca96ff3d0",
        ),
    ] {
        assert_eq!(paper["files"][kind]["bytes"], bytes);
        assert_eq!(paper["files"][kind]["sha256"], hash);
    }
    // No network or large frozen payload fixture: reaching this existing fetch
    // error proves the actual metadata passed, while missing bytes still fail.
    let error = verify(paper, &fixture["record"], &PublicationFetch::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("retryable read: unpublished: {REGISTRY}/files/paper.pdf/content")
    );
}

#[test]
#[ignore = "requires caller-selected read-only Zenodo artifact access; no local source-only run"]
fn actual_v1_0_published_artifacts_verify_with_native_adapter() {
    let fixture = capture();
    let http = mathesis_catalog_control::github::Http::new().unwrap();
    let bytes = doi::Fetch::fetch(&http, REGISTRY, 2 * 1024 * 1024).unwrap();
    let record: Value = serde_json::from_slice(&bytes).unwrap();
    let paper = &fixture["paper"];
    let report = verify(paper, &record, &http).unwrap();
    assert_eq!(report["status"], "verified");
    assert_eq!(report["doi"], paper["work"]["doi"]);
    assert_eq!(report["concept_doi"], paper["work"]["concept_doi"]);
    for kind in ["pdf", "source"] {
        assert_eq!(
            report["files"][kind]["sha256"],
            paper["files"][kind]["sha256"]
        );
        assert_eq!(
            report["files"][kind]["bytes"],
            paper["files"][kind]["bytes"]
        );
    }
}

#[test]
fn declared_v1_0_discovery_keeps_numeric_identity_and_frozen_projection() {
    let (root, paper, _, fetch) = replay();
    let before = files(root.path(), &[]).unwrap();
    let report = doi::discover(root.path(), &fetch).unwrap();
    assert_eq!(report["status"], "verified");
    assert_eq!(report["version"], 1);
    assert_eq!(report["version_doi"], paper["work"]["doi"]);
    assert_eq!(report["concept_doi"], paper["work"]["concept_doi"]);
    for kind in ["pdf", "source"] {
        assert_eq!(
            report["files"][kind]["sha256"],
            paper["files"][kind]["sha256"]
        );
    }
    assert_eq!(files(root.path(), &[]).unwrap(), before);
}

const CONCEPT: &str = "24626945";
const MAPPING: &str = "10.5281-zenodo.24626945-example-paper";
const CONCEPT_SEARCH: &str =
    "https://zenodo.org/api/records?q=conceptrecid%3A24626945&all_versions=true&size=10";

fn published_candidate(mut record: Value, id: u64) -> Value {
    let doi = format!("10.5281/zenodo.{id}");
    record["id"] = json!(id);
    record["doi"] = json!(doi);
    record["metadata"]["doi"] = json!(doi);
    record["submitted"] = json!(true);
    record["state"] = json!("done");
    record["conceptrecid"] = json!(CONCEPT);
    record["conceptdoi"] = json!(format!("10.5281/zenodo.{CONCEPT}"));
    record
}

fn concept_inventory(fetch: &mut PublicationFetch, ids: &[u64]) {
    let hits: Vec<_> = ids
        .iter()
        .map(|id| json!({"id":id,"conceptrecid":CONCEPT}))
        .collect();
    fetch.0.insert(
        CONCEPT_SEARCH.into(),
        packed(&json!({"hits":{"total":ids.len(),"hits":hits}})),
    );
}

#[test]
fn mapped_concept_discovers_the_older_exact_frozen_version_without_datacite() {
    let (root, mut paper, record, mut fetch) = replay();
    paper["work"]["doi"] = Value::Null;
    paper["work"]["concept_doi"] = Value::Null;
    write(&root.path().join("paper.json"), &paper).unwrap();
    let mut newer = published_candidate(record.clone(), 24626947);
    newer["metadata"]["version"] = json!("2");
    fetch.0.insert(
        "https://zenodo.org/api/records/24626947".into(),
        packed(&newer),
    );
    fetch.0.insert(
        REGISTRY.into(),
        packed(&published_candidate(record, 24626946)),
    );
    concept_inventory(&mut fetch, &[24626947, 24626946]);
    let before = files(root.path(), &[]).unwrap();
    let report = doi::discover_with_mapping(root.path(), Some(MAPPING), &fetch).unwrap();
    assert_eq!(report["status"], "verified");
    assert_eq!(report["version"], 1);
    assert_eq!(report["version_doi"], "10.5281/zenodo.24626946");
    assert_eq!(report["concept_doi"], "10.5281/zenodo.24626945");
    for kind in ["pdf", "source"] {
        assert_eq!(
            report["files"][kind]["sha256"],
            paper["files"][kind]["sha256"]
        );
        assert_eq!(
            report["files"][kind]["bytes"],
            paper["files"][kind]["bytes"]
        );
    }
    assert_eq!(files(root.path(), &[]).unwrap(), before);
}

#[test]
fn mapped_concept_skips_unpublished_old_or_inexact_candidates() {
    let (root, mut paper, record, mut fetch) = replay();
    paper["work"]["doi"] = Value::Null;
    paper["work"]["concept_doi"] = Value::Null;
    write(&root.path().join("paper.json"), &paper).unwrap();
    concept_inventory(&mut fetch, &[24626946]);
    let record = published_candidate(record, 24626946);
    for (field, value) in [
        ("/submitted", json!(false)),
        ("/metadata/version", json!("v0.9")),
        ("/files/0/size", json!(1)),
        ("/conceptrecid", json!("82")),
        (
            "/metadata/relations/version/0/parent/pid_value",
            json!("82"),
        ),
    ] {
        let mut changed = record.clone();
        *changed.pointer_mut(field).unwrap() = value;
        fetch.0.insert(REGISTRY.into(), packed(&changed));
        let report = doi::discover_with_mapping(root.path(), Some(MAPPING), &fetch).unwrap();
        assert_eq!(report["status"], "unconfirmed", "{field}");
        assert!(report["version_doi"].is_null(), "{field}");
    }
    fetch.0.insert(REGISTRY.into(), packed(&record));
    let source = format!("{REGISTRY}/files/source-v1.zip/content");
    let bytes = fetch.0.get_mut(&source).unwrap();
    bytes[0] ^= 1;
    let report = doi::discover_with_mapping(root.path(), Some(MAPPING), &fetch).unwrap();
    assert_eq!(report["status"], "unconfirmed");
}

#[test]
fn mapped_concept_skips_ambiguous_truncated_or_unavailable_searches() {
    let (root, mut paper, record, mut fetch) = replay();
    paper["work"]["doi"] = Value::Null;
    paper["work"]["concept_doi"] = Value::Null;
    paper["work"]["versions"][0]["archive"]["doi"] = Value::Null;
    write(&root.path().join("paper.json"), &paper).unwrap();
    fetch.0.insert(
        REGISTRY.into(),
        packed(&published_candidate(record.clone(), 24626946)),
    );
    let other = "https://zenodo.org/api/records/24626947";
    fetch
        .0
        .insert(other.into(), packed(&published_candidate(record, 24626947)));
    for key in ["paper.pdf", "source-v1.zip"] {
        let bytes = fetch.0[&format!("{REGISTRY}/files/{key}/content")].clone();
        fetch
            .0
            .insert(format!("{other}/files/{key}/content"), bytes);
    }
    concept_inventory(&mut fetch, &[24626946, 24626947]);
    let ambiguous = doi::discover_with_mapping(root.path(), Some(MAPPING), &fetch).unwrap();
    assert_eq!(ambiguous["status"], "unconfirmed");
    assert_eq!(
        ambiguous["limitation"],
        "Multiple matching public deposits require operator reconciliation"
    );
    fetch.0.insert(
        CONCEPT_SEARCH.into(),
        packed(&json!({"hits":{"total":11,"hits":[{"id":24626946,"conceptrecid":CONCEPT}]}})),
    );
    let bounded = doi::discover_with_mapping(root.path(), Some(MAPPING), &fetch).unwrap();
    assert_eq!(bounded["status"], "unconfirmed");
    assert!(bounded["concept_search_limitation"].is_string());
    concept_inventory(&mut fetch, &[24626946, 24626946]);
    let duplicate = doi::discover_with_mapping(root.path(), Some(MAPPING), &fetch).unwrap();
    assert_eq!(duplicate["status"], "unconfirmed");
    assert_eq!(
        duplicate["concept_search_limitation"],
        "Zenodo concept inventory repeats a record"
    );
    fetch.0.remove(CONCEPT_SEARCH);
    let transient = doi::discover_with_mapping(root.path(), Some(MAPPING), &fetch).unwrap();
    assert_eq!(transient["status"], "unconfirmed");
    assert!(transient["concept_search_limitation"].is_string());
}

#[test]
fn absent_empty_or_similar_labels_do_not_infer_registry_versions() {
    let (_, paper, record, fetch) = replay();
    let mut absent = paper.clone();
    absent["work"]
        .as_object_mut()
        .unwrap()
        .remove("version_label");
    assert!(verify(&absent, &record, &fetch).is_err());
    for label in [
        Value::Null,
        json!(""),
        json!(" "),
        json!("1.0"),
        json!("V1.0"),
        json!("v1"),
        json!("v1.0 "),
        json!("v2.0"),
    ] {
        let mut changed = paper.clone();
        changed["work"]["version_label"] = label.clone();
        assert!(
            verify(&changed, &record, &fetch).is_err(),
            "accepted label {label}"
        );
        let mut changed = record.clone();
        changed["metadata"]["version"] = label.clone();
        assert!(
            verify(&paper, &changed, &fetch).is_err(),
            "accepted registry version {label}"
        );
    }
    let mut changed = paper.clone();
    changed["work"]["version_label"] = json!(1);
    assert!(verify(&changed, &record, &fetch).is_err());
}

#[test]
fn label_must_belong_to_one_exact_numeric_source_edition() {
    let (_, paper, record, fetch) = replay();
    for edition in [
        Value::Null,
        json!(0),
        json!(-1),
        json!("1"),
        json!(1.5),
        json!(2),
    ] {
        let mut changed = paper.clone();
        changed["work"]["current_version"] = edition.clone();
        assert!(
            verify(&changed, &record, &fetch).is_err(),
            "accepted edition {edition}"
        );
    }
    for (pointer, value) in [
        ("/work/versions", Value::Null),
        ("/work/versions", json!([])),
        ("/work/versions/0/version_label", Value::Null),
        ("/work/versions/0/version_label", json!("")),
        ("/work/versions/0/version_label", json!("v2.0")),
        ("/work/versions/0/revision", json!("2")),
        ("/work/versions/0/revision", json!("01")),
    ] {
        let mut changed = paper.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        assert!(
            verify(&changed, &record, &fetch).is_err(),
            "accepted {pointer}"
        );
    }
    let mut duplicate = paper.clone();
    duplicate["work"]["versions"]
        .as_array_mut()
        .unwrap()
        .push(paper["work"]["versions"][0].clone());
    assert!(verify(&duplicate, &record, &fetch).is_err());
    let mut conflicting = paper.clone();
    conflicting["work"]["versions"][0]["version"] = json!(2);
    assert!(verify(&conflicting, &record, &fetch).is_err());
    // Other editions are not label authorities for this edition.
    let mut other = paper["work"]["versions"][0].clone();
    other["revision"] = json!("2");
    other["version_label"] = json!("v2.0");
    let mut history = paper.clone();
    history["work"]["versions"]
        .as_array_mut()
        .unwrap()
        .push(other);
    assert!(verify(&history, &record, &fetch).is_ok());
}

#[test]
fn source_history_and_current_artifacts_and_archive_cannot_be_relabelled() {
    let (_, paper, record, fetch) = replay();
    for owner in ["/work", "/work/versions/0"] {
        for kind in ["pdf", "source"] {
            for (field, value) in [("bytes", json!(1)), ("sha256", json!("a".repeat(64)))] {
                let pointer = format!("{owner}/{kind}/{field}");
                let mut changed = paper.clone();
                *changed.pointer_mut(&pointer).unwrap() = value;
                assert!(
                    verify(&changed, &record, &fetch).is_err(),
                    "accepted {pointer}"
                );
            }
        }
    }
    for owner in ["/work", "/work/versions/0/archive"] {
        for field in ["doi", "concept_doi"] {
            let pointer = format!("{owner}/{field}");
            let mut changed = paper.clone();
            *changed.pointer_mut(&pointer).unwrap() = json!("10.5281/zenodo.999");
            assert!(
                verify(&changed, &record, &fetch).is_err(),
                "accepted {pointer}"
            );
        }
    }
}

#[test]
fn exact_label_cannot_bypass_registry_identity_or_either_artifact_hash() {
    let (root, paper, record, fetch) = replay();
    for pointer in [
        "/id",
        "/metadata/doi",
        "/metadata/title",
        "/metadata/creators/0/name",
        "/metadata/creators/15/affiliation",
        "/metadata/license/id",
        "/metadata/relations/version/0/parent/pid_value",
        "/files/0/size",
        "/files/1/size",
    ] {
        let mut changed = record.clone();
        *changed.pointer_mut(pointer).unwrap() = json!("wrong registry identity");
        assert!(
            verify(&paper, &changed, &fetch).is_err(),
            "accepted {pointer}"
        );
    }
    for key in ["paper.pdf", "source-v1.zip"] {
        let mut changed = PublicationFetch(fetch.0.clone());
        changed
            .0
            .get_mut(&format!("{REGISTRY}/files/{key}/content"))
            .unwrap()[0] ^= 1;
        assert!(
            verify(&paper, &record, &changed).is_err(),
            "accepted altered {key}"
        );
    }
    for kind in ["pdf", "source"] {
        let path = root.path().join(s(&paper["files"][kind]["path"]));
        let original = std::fs::read(&path).unwrap();
        atomic(&path, b"changed frozen file").unwrap();
        let report = doi::discover(root.path(), &fetch).unwrap();
        assert_eq!(report["status"], "unconfirmed");
        assert_eq!(report["limitation"], format!("frozen {kind} hash differs"));
        atomic(&path, &original).unwrap();
    }
}

#[test]
fn existing_numeric_registry_versions_remain_exact_without_label_history() {
    let (_, mut paper, mut record, fetch) = replay();
    paper["work"]
        .as_object_mut()
        .unwrap()
        .remove("version_label");
    paper["work"].as_object_mut().unwrap().remove("versions");
    for edition in [1_u64, 2, 6] {
        paper["work"]["current_version"] = json!(edition);
        for version in [json!(edition), json!(edition.to_string())] {
            record["metadata"]["version"] = version;
            assert!(verify(&paper, &record, &fetch).is_ok());
        }
        record["metadata"]["version"] = json!(edition + 1);
        assert!(verify(&paper, &record, &fetch).is_err());
    }
}

#[test]
fn apostrophe_title_variant_discovers_existing_version_without_changing_source_metadata() {
    let (root, mut paper, mut record, mut fetch) = replay();
    let title = "Hägele’s (3,3) refined BMV lower bound in all dimensions";
    let registry_title = "Hägele's (3,3) refined BMV lower bound in all dimensions";
    paper["work"]["title"] = json!(title);
    paper["work"]["doi"] = Value::Null;
    record["metadata"]["title"] = json!(registry_title);
    write(&root.path().join("paper.json"), &paper).unwrap();
    fetch.0.insert(REGISTRY.into(), packed(&record));
    let search = |title: &str| {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("query", &format!("titles.title:\"{title}\""))
            .append_pair("page[size]", "10")
            .finish();
        format!("https://api.datacite.org/dois?{query}")
    };
    fetch.0.insert(search(title), packed(&json!({"data":[]})));
    fetch.0.insert(search(registry_title), packed(&json!({"data":[
        {"attributes":{"doi":record["metadata"]["doi"],"titles":[{"title":registry_title}],"relatedIdentifiers":[]}},
        {"attributes":{"doi":paper["work"]["concept_doi"],"titles":[{"title":registry_title}],"relatedIdentifiers":[{"relationType":"HasVersion"}]}}
    ]})));
    let before = files(root.path(), &[]).unwrap();
    let report = doi::discover(root.path(), &fetch).unwrap();
    assert_eq!(report["status"], "verified");
    assert_eq!(report["title"], title);
    assert_eq!(report["version_doi"], record["metadata"]["doi"]);
    assert_eq!(report["search_fallback_url"], search(registry_title));
    assert_eq!(files(root.path(), &[]).unwrap(), before);
    let mut wrong_title = record.clone();
    wrong_title["metadata"]["title"] =
        json!("Hägele's (8,4) refined BMV lower bound in all dimensions");
    assert!(verify(&paper, &wrong_title, &fetch).is_err());
    fetch
        .0
        .get_mut(&format!("{REGISTRY}/files/source-v1.zip/content"))
        .unwrap()[0] ^= 1;
    assert_eq!(
        doi::discover(root.path(), &fetch).unwrap()["status"],
        "unconfirmed"
    );
}
