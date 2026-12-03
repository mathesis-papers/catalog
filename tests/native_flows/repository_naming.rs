use super::*;

// Synthetic deposits exercise the real existing DOI verifier, not a second
// verification policy or a claim that these identifiers belong to real papers.
fn verified_row(root: &Path, title: &str, version_id: u64, concept_id: u64) -> Value {
    let pdf = b"exact frozen PDF";
    let source = b"exact frozen manuscript";
    let mut row = json!({"work":"example", "repository_name":"example", "title":title,
        "current_version":1, "doi":format!("10.5281/zenodo.{version_id}"),
        "concept_doi":format!("10.5281/zenodo.{concept_id}"),
        "authors":[{"name":"A. Researcher","affiliation":"Example University"}],
        "license":"CC-BY-4.0", "pdf":{"sha256":sha(pdf),"bytes":pdf.len()},
        "source":{"sha256":sha(source),"bytes":source.len()}});
    write(
        &root.join("paper.json"),
        &json!({"work":row,"files":{
        "pdf":{"path":"paper.pdf","sha256":sha(pdf)},
        "source":{"path":"source.archive","sha256":sha(source)}}}),
    )
    .unwrap();
    atomic(&root.join("paper.pdf"), pdf).unwrap();
    atomic(&root.join("source.archive"), source).unwrap();
    let record = json!({"id":version_id,"metadata":{"doi":row["doi"],"title":title,
        "version":"1","creators":row["authors"],"license":{"id":"cc-by-4.0"},
        "relations":{"version":[{"parent":{"pid_value":concept_id.to_string()}}]}},
        "files":[{"key":"paper.pdf","size":pdf.len()},{"key":"source.zip","size":source.len()}]});
    let url = format!("https://zenodo.org/api/records/{version_id}");
    let fetch = PublicationFetch(BTreeMap::from([
        (url.clone(), packed(&record)),
        (format!("{url}/files/paper.pdf/content"), pdf.to_vec()),
        (format!("{url}/files/source.zip/content"), source.to_vec()),
    ]));
    let evidence = doi::discover(root, &fetch).unwrap();
    assert_eq!(evidence["status"], "verified");
    row["repository_naming_evidence"] = evidence;
    row
}

fn plan(mapping: &Value, rows: &BTreeMap<String, Value>) -> Result<Value> {
    publisher::plan_repositories(
        mapping,
        &rows.keys().cloned().collect::<Vec<_>>(),
        rows,
        "doi-title-v1",
    )
}

#[test]
fn missing_new_dois_defer_only_their_own_repositories() {
    let temp = tempfile::tempdir().unwrap();
    let ready = verified_row(temp.path(), "A useful theorem", 102, 100);
    let missing = |work: &str, record: &str| json!({"work":work,"record":record,"current_version":1,"title":"Awaiting archive","doi":null,"repository_naming_evidence":{"status":"unconfirmed","limitation":"No exact-version DOI confirmed"}});
    let rows = BTreeMap::from([
        ("example".into(), ready),
        (
            "WP-2026-0007".into(),
            missing("WP-2026-0007", "WP-2026-0007"),
        ),
        ("collected".into(), missing("collected", "legacy-source")),
        ("retained".into(), missing("retained", "legacy-source")),
    ]);
    let mapping = json!({"retained":"original-repository"});
    let requested = vec![
        "example".into(),
        "WP-2026-0007".into(),
        "collected".into(),
        "retained".into(),
    ];
    let (admitted, deferred) =
        publisher::split_doi_publications(&mapping, &requested, &rows).unwrap();
    assert_eq!(admitted, vec!["example", "retained"]);
    assert_eq!(deferred.len(), 2);
    assert_eq!(deferred[0]["responsibility"], "mathesis_accepted_archive");
    assert_eq!(deferred[1]["responsibility"], "upstream_publication");
    let names = publisher::plan_repositories(&mapping, &admitted, &rows, "doi-title-v1").unwrap();
    assert_eq!(names["retained"], "original-repository");
    assert!(names["example"].is_string());
    assert!(names["collected"].is_null());
}

#[test]
fn doi_title_names_use_verified_concepts_and_readable_bounded_words() {
    let temp = tempfile::tempdir().unwrap();
    let row = verified_row(
        temp.path(),
        "Rényi's bound: A / B — an exact result",
        102,
        100,
    );
    let rows = BTreeMap::from([("example".into(), row)]);
    let expected = json!({"example":"10.5281-zenodo.100-renyi-s-bound-a-b-an-exact-result"});
    assert_eq!(plan(&json!({}), &rows).unwrap(), expected);
    assert_eq!(plan(&json!({}), &rows).unwrap(), expected);
    for title in ["Long readable theorem title ".repeat(20), "A".repeat(200)] {
        let row = verified_row(temp.path(), &title, 102, 100);
        let name = plan(&json!({}), &BTreeMap::from([("example".into(), row)])).unwrap();
        let name = s(&name["example"]);
        assert!(name.len() <= 100 && name.starts_with("10.5281-zenodo.100-"));
        assert!(!name.contains("--"));
    }
    let row = verified_row(temp.path(), "纯中文", 102, 100);
    assert!(plan(&json!({}), &BTreeMap::from([("example".into(), row)])).is_err());
    assert!(
        publisher::plan_repositories(&json!({}), &[], &BTreeMap::new(), "title-zenodo-v1").is_err()
    );
}

#[test]
fn doi_title_retains_names_after_ordinary_title_version_or_registry_changes() {
    let temp = tempfile::tempdir().unwrap();
    let original = verified_row(temp.path(), "A useful theorem", 102, 100);
    let mapping = plan(&json!({}), &BTreeMap::from([("example".into(), original)])).unwrap();
    let mut next = verified_row(temp.path(), "A revised title", 103, 100);
    next["current_version"] = json!(2);
    next.as_object_mut()
        .unwrap()
        .remove("repository_naming_evidence");
    next["doi"] = Value::Null; // Retention requires no network or new DOI claim.
    let rows = BTreeMap::from([("example".into(), next)]);
    assert_eq!(plan(&mapping, &rows).unwrap(), mapping);
    assert_eq!(
        plan(&json!({"example":"historical-slug"}), &rows).unwrap(),
        json!({"example":"historical-slug"})
    );
    // Existing modes and the entire current durable mapping remain usable.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mapping = read(&root.join("repositories.json")).unwrap();
    let allowed = object(&mapping)
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    for mode in ["slug", "objectid-v1", "doi-v1", "doi-title-v1"] {
        assert_eq!(
            publisher::plan_repositories(&mapping, &allowed, &BTreeMap::new(), mode).unwrap(),
            mapping
        );
    }
}

#[test]
fn doi_title_rejects_unverified_stale_or_inconsistent_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let row = verified_row(temp.path(), "A useful theorem", 102, 100);
    for (field, value) in [
        ("schema", json!("other")),
        ("status", json!("unconfirmed")),
        ("work", json!("different")),
        ("title", json!("An unrelated title")),
        ("version", json!(2)),
        ("catalog_doi", json!("10.5281/zenodo.999")),
        ("concept_doi", json!("10.1234/nonzenodo")),
        ("concept_doi", json!("10.5281/zenodo.102")),
        ("concept_doi", json!("10.5281/zenodo.101")),
        ("version_doi", json!("10.5281/zenodo.0102")),
        ("files", json!({})),
    ] {
        let mut bad = row.clone();
        bad["repository_naming_evidence"][field] = value;
        assert!(
            plan(&json!({}), &BTreeMap::from([("example".into(), bad)])).is_err(),
            "{field}"
        );
    }
    for doi in [
        Value::Null,
        json!("10.1234/nonzenodo"),
        json!("10.5281/zenodo.102"),
    ] {
        let mut missing = row.clone();
        missing["doi"] = doi;
        missing
            .as_object_mut()
            .unwrap()
            .remove("repository_naming_evidence");
        assert!(
            plan(&json!({}), &BTreeMap::from([("example".into(), missing)]))
                .unwrap_err()
                .to_string()
                .contains("upstream DOI gap")
        );
    }
    let mut stale = row;
    stale["source"]["sha256"] = json!("0".repeat(64));
    assert!(plan(&json!({}), &BTreeMap::from([("example".into(), stale)])).is_err());

    // The production adapter must not promote an edited frozen source to a
    // verified naming input, even when catalog DOI metadata is still present.
    let mut edited = verified_row(temp.path(), "A useful theorem", 102, 100);
    atomic(&temp.path().join("source.archive"), b"changed source").unwrap();
    let evidence = doi::discover(temp.path(), &PublicationFetch::default()).unwrap();
    assert_eq!(evidence["status"], "unconfirmed");
    edited["repository_naming_evidence"] = evidence;
    assert!(plan(&json!({}), &BTreeMap::from([("example".into(), edited)])).is_err());
}

#[test]
fn doi_title_collisions_fail_without_order_dependent_alternative_names() {
    let temp = tempfile::tempdir().unwrap();
    let one = verified_row(temp.path(), "A useful theorem", 102, 100);
    let mut two = verified_row(temp.path(), "Another title for the same deposit", 102, 100);
    two["work"] = json!("second");
    two["repository_naming_evidence"]["work"] = json!("second");
    let rows = BTreeMap::from([("example".into(), one.clone()), ("second".into(), two)]);
    for allowed in [
        vec!["example".into(), "second".into()],
        vec!["second".into(), "example".into()],
    ] {
        assert!(
            publisher::plan_repositories(&json!({}), &allowed, &rows, "doi-title-v1")
                .unwrap_err()
                .to_string()
                .contains("collision")
        );
    }
    let mut two = verified_row(temp.path(), "A useful theorem", 202, 200);
    two["work"] = json!("second");
    two["repository_naming_evidence"]["work"] = json!("second");
    let distinct = BTreeMap::from([("example".into(), one.clone()), ("second".into(), two)]);
    let names = plan(&json!({}), &distinct).unwrap();
    assert_ne!(names["example"], names["second"]);
    let allowed = vec!["second".into(), "example".into()];
    assert_eq!(
        publisher::plan_repositories(&json!({}), &allowed, &distinct, "doi-title-v1").unwrap(),
        names
    );
    for mapping in [
        json!({"retained":"A-USEFUL-THEOREM-ZENODO-100"}),
        json!({"retained":"10.5281-ZENODO.100-OTHER-TITLE"}),
        json!({"retained":"10.5281-zenodo.100"}),
    ] {
        assert!(plan(&mapping, &BTreeMap::from([("example".into(), one.clone())])).is_err());
    }
    collection::validate_aliases(
        &names,
        &json!({"example":["10.5281-zenodo.200-a-useful-theorem"]}),
    )
    .unwrap_err();
}

#[test]
fn doi_title_aliases_relocate_navigation_and_preserve_scientific_and_proof_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let row = verified_row(temp.path(), "A useful theorem", 102, 100);
    let mapping = plan(&json!({}), &BTreeMap::from([("example".into(), row)])).unwrap();
    let name = s(&mapping["example"]);
    collection::validate_aliases(&mapping, &json!({"example":["old-address"]})).unwrap();
    let paper = packed(
        &json!({"work":{"work":"example","repository_name":"old-address","doi":"10.5281/zenodo.102"}}),
    );
    let prefix = b"Original mathematical authors and citation\n";
    let original = BTreeMap::from([
        ("paper.json".into(), paper.clone()),
        (".mathesis/generated.json".into(), packed(&json!({"sha256":{"paper.json":sha(&paper),"README.md":sha(prefix)}}))),
        ("README.md".into(), [prefix.as_slice(), collection::FRONT.as_bytes(), b"https://papers.trureturing.org/old-address/\n"].concat()),
        ("site.toml".into(), b"[site]\nrepo = \"mathesis-papers/old-address\"\nbase_url = \"https://papers.trureturing.org/old-address/\"\n".to_vec()),
        ("versions/v1/paper.json".into(), paper),
        ("manuscript/source.tex".into(), b"original manuscript".to_vec()),
        ("proofs/original.lean".into(), b"original proof".to_vec()),
        ("evidence/receipt.json".into(), b"original durable receipt bytes\n".to_vec()),
    ]);
    let moved = collection::relocate_book(
        &original,
        "old-address",
        name,
        "mathesis-papers/old-address",
    )
    .unwrap();
    for (path, bytes) in &original {
        if ![
            "README.md",
            "site.toml",
            "paper.json",
            ".mathesis/generated.json",
        ]
        .contains(&path.as_str())
        {
            assert_eq!(&moved[path], bytes, "{path}");
        }
    }
    assert_eq!(
        collection::relocate_book(&moved, "old-address", name, "mathesis-papers/old-address")
            .unwrap(),
        moved
    );
    let materials = json!({"repository_url":"https://github.com/mathesis-papers/old-address", "site_url":"https://papers.trureturing.org/old-address/", "reading":{"en":"https://papers.trureturing.org/old-address/book/en/"}});
    let moved = collection::relocate_materials(&materials, "old-address", name).unwrap();
    assert_eq!(
        moved["reading"]["en"],
        format!("https://papers.trureturing.org/{name}/book/en/")
    );
    // Existing collection retention uses original byte/blob ownership on retries.
    let original = BTreeMap::from([(
        "versions/v1/paper.json".into(),
        b"frozen metadata\n".to_vec(),
    )]);
    let marker: Value =
        serde_json::from_slice(&collection::ownership(&original, "example", &json!(1))).unwrap();
    let mut git = Git::default();
    git.files.insert(
        format!("{name}/versions/v1/paper.json"),
        original["versions/v1/paper.json"].clone(),
    );
    let remote = git.state(name).unwrap();
    let mut files = BTreeMap::new();
    let mut modes = BTreeMap::new();
    for _ in 0..2 {
        publisher::carry_collection_history(
            &mut git,
            name,
            &remote.entries,
            &marker,
            &mut files,
            &mut modes,
        )
        .unwrap();
        assert_eq!(
            files["versions/v1/paper.json"],
            original["versions/v1/paper.json"]
        );
    }
}
