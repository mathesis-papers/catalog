use super::*;

fn fixture() -> (Value, Value) {
    let origin = "fixture/paper";
    let revision = "a".repeat(40);
    let id = "result";
    let url = format!("https://github.com/{origin}/blob/{revision}/note.tex");
    let environment = json!({"lean_toolchain":"fixture","mathlib_revision":"b".repeat(40)});
    let evidence = json!({"owner_pull_request":1,"proposal_sha256":"c".repeat(64),"audit_sha256":"d".repeat(64)});
    let prepared = json!({"identity":format!("{origin}/{id}"),"status":"prepared","work":"fixture","version":2,"archive_sha256":"e".repeat(64),
        "repository":{"origin":origin,"current":origin,"id":123},"source":{"sha256":"f".repeat(64),"locator":"Theorem 1","path":"note.tex","revision":revision,"url":url,"authors":["Example"],"prior_credit":"Original work"},
        "target":{"id":id,"kind":"written-result","sha256":"1".repeat(64),"environment":environment},"provenance":{"proposal_sha256":evidence["proposal_sha256"],"audit_sha256":evidence["audit_sha256"]},"package":{"path":"prepared-paper-targets/fixture.json","sha256":sha(b"original packet")}});
    let ready = json!({"identity":prepared["identity"],"id":id,"state":"ready","work":"fixture","version":2,"source_sha256":prepared["archive_sha256"],"source_blob_sha256":prepared["source"]["sha256"],"source_location":prepared["source"]["locator"],"source_authors":prepared["source"]["authors"],"prior_credit":prepared["source"]["prior_credit"],"source_url":url,"kind":"written_result","repository_url":format!("https://github.com/{origin}"),"environment":environment,"target_sha256":prepared["target"]["sha256"],"registry_revision":revision,"proofs":[],"admission":{"evidence":evidence,"owner_admission":{"kind":"protected-owner-maintenance-merge","head":"c".repeat(40),"merge_commit":revision,"evidence":evidence}},"elaboration":{"record":{"revision":revision},"original_elaboration":{"closed_prop_guard":true,"targets":{(id):prepared["target"]["sha256"]}}}});
    (prepared, ready)
}

fn checked(targets: Vec<Value>) -> Value {
    json!({"schema":"mathesis.paper-targets-index.v1","targets":targets})
}

fn metadata(repo: &str) -> Result<Value> {
    assert_eq!(repo, "fixture/paper");
    Ok(json!({"id":123,"full_name":repo,"private":false,"archived":false}))
}

#[test]
fn exact_ready_replaces_active_entry_only_and_keeps_package_bytes() {
    use crate::paper_pipeline::whole::publication::FEED;
    let (prepared, ready) = fixture();
    let package = s(&prepared["package"]["path"]).to_owned();
    let mut files = BTreeMap::from([
        (
            FEED.to_owned(),
            packed(
                &json!({"schema":"mathesis.prepared-paper-targets-index.v1","generated_at":"fixture","targets":[prepared]}),
            ),
        ),
        (package.clone(), b"original packet".to_vec()),
    ]);
    let original = files[&package].clone();
    let document = checked(vec![ready]);
    let sealed = packed(&document);
    filter_with(&mut files, &document, metadata, |_, _, _, _| {
        panic!("exact matching does not read history")
    })
    .unwrap();
    let projected: Value = serde_json::from_slice(&files[FEED]).unwrap();
    assert_eq!(projected["targets"], json!([]));
    assert_eq!(files[&package], original);
    assert_eq!(packed(&document), sealed);
    filter_with(&mut files, &document, metadata, |_, _, _, _| unreachable!()).unwrap();
    assert_eq!(files[&package], original);
}

#[test]
fn holds_mismatch_new_version_or_unavailable_history_retain_original_preparation() {
    use crate::paper_pipeline::whole::publication::FEED;
    let (prepared, ready) = fixture();
    for (key, value) in [
        ("state", json!("preparing")),
        ("state", json!("verified")),
        ("work", json!("other")),
        ("version", json!(3)),
        ("kind", json!("open_question")),
        ("source_sha256", json!("0".repeat(64))),
        ("source_blob_sha256", json!("0".repeat(64))),
        ("source_location", json!("Different theorem")),
        (
            "source_url",
            json!("https://github.com/fixture/paper/blob/other/note.tex"),
        ),
        ("environment", json!({"lean_toolchain":"other"})),
        ("admission", Value::Null),
        ("elaboration", Value::Null),
    ] {
        let mut mismatch = ready.clone();
        mismatch[key] = value;
        assert!(
            admitted_predecessor(
                &prepared,
                &mismatch,
                None,
                |_| panic!("unmatched scope reads no provider identity"),
                |_, _, _, _| panic!("unmatched scope reads no owner history")
            )
            .unwrap()
            .is_none(),
            "{key}"
        );
    }
    let mut changed = ready.clone();
    changed["target_sha256"] = json!("2".repeat(64));
    changed["elaboration"]["original_elaboration"]["targets"]["result"] =
        changed["target_sha256"].clone();
    assert!(
        admitted_predecessor(&prepared, &changed, None, metadata, |_, _, _, _| Ok(None))
            .unwrap()
            .is_none()
    );
    let original_head = "7".repeat(40);
    assert_eq!(
        admitted_predecessor(&prepared, &changed, None, metadata, |old, new, _, head| {
            assert_eq!(old, &prepared);
            assert_eq!(new, &changed);
            assert!(head.is_none());
            Ok(Some(original_head.clone()))
        })
        .unwrap(),
        Some(original_head)
    );
    let initial = packed(&json!({"targets":[prepared]}));
    for feed in [checked(vec![]), checked(vec![changed])] {
        let mut files = BTreeMap::from([(FEED.to_owned(), initial.clone())]);
        filter_with(&mut files, &feed, metadata, |_, _, _, _| {
            Err(Error::Dependency("history unavailable".into()))
        })
        .unwrap();
        assert_eq!(files[FEED], initial);
    }
}

#[test]
fn exact_preparation_on_a_different_owner_head_requires_the_pinned_predecessor() {
    let (prepared, ready) = fixture();
    let predecessor = "2".repeat(40);
    assert!(admitted_predecessor(
        &prepared,
        &ready,
        Some(&predecessor),
        metadata,
        |_, _, _, required| {
            assert_eq!(required, Some(predecessor.as_str()));
            Ok(None)
        }
    )
    .unwrap()
    .is_none());
    assert!(admitted_predecessor(
        &prepared,
        &ready,
        Some(&predecessor),
        metadata,
        |_, _, _, _| Ok(Some("3".repeat(40)))
    )
    .unwrap()
    .is_none());
    let head = s(&ready["admission"]["owner_admission"]["head"]);
    assert_eq!(
        admitted_predecessor(&prepared, &ready, Some(head), metadata, |_, _, _, _| {
            panic!("exact original head needs no ancestor lookup")
        })
        .unwrap()
        .as_deref(),
        Some(head)
    );
}

#[test]
fn verified_target_keeps_prepared_entry_retired_with_original_proof_and_credit() {
    use crate::paper_pipeline::whole::publication::FEED;
    let (prepared, mut verified) = fixture();
    let base = "7".repeat(40);
    let receipt = json!({"schema":"mathesis.paper-contribution.v1","target":verified["id"],"kind":prepared["target"]["kind"],"source":prepared["source"],"identity":{"base":base},"receipt":{"verdict":"proved","target_digest":verified["target_sha256"]}});
    verified["state"] = json!("verified");
    verified["elaboration"] = Value::Null;
    verified["proofs"] = json!([{"outcome":"proved","original_registry_revision":base,"original_environment":verified["environment"],"contributor":{"id":42},"ranked":true,"original_receipt":receipt,"receipt_sha256":sha(&packed(&receipt))}]);
    let proof = packed(&verified["proofs"]);
    let index = packed(&json!({"targets":[prepared]}));
    let mut files = BTreeMap::from([(FEED.to_owned(), index.clone())]);
    let document = checked(vec![verified.clone()]);
    filter_with(&mut files, &document, metadata, |_, _, _, _| {
        panic!("proof for the exact admitted preparation needs no ancestor packet lookup")
    })
    .unwrap();
    let retired: Value = serde_json::from_slice(&files[FEED]).unwrap();
    assert!(arr(&retired["targets"]).is_empty());
    assert_eq!(packed(&document["targets"][0]["proofs"]), proof);
    for (pointer, changed) in [
        ("/state", json!("disproved")),
        ("/state", json!("source_conflict")),
        ("/admission/owner_admission", Value::Null),
        (
            "/proofs/0/original_receipt/receipt/target_digest",
            json!("0".repeat(64)),
        ),
        (
            "/proofs/0/original_receipt/source/sha256",
            json!("0".repeat(64)),
        ),
        (
            "/proofs/0/original_registry_revision",
            json!("0".repeat(40)),
        ),
        (
            "/proofs/0/original_environment",
            json!({"lean_toolchain":"different"}),
        ),
    ] {
        let mut mismatch = verified.clone();
        *mismatch.pointer_mut(pointer).unwrap() = changed;
        files.insert(FEED.into(), index.clone());
        filter_with(
            &mut files,
            &checked(vec![mismatch]),
            |_| panic!("unbound proof cannot reach provider lookup"),
            |_, _, _, _| unreachable!(),
        )
        .unwrap();
        assert_eq!(files[FEED], index, "{pointer}");
    }
}

#[test]
fn exact_target_retirement_requires_live_immutable_provider_identity() {
    use crate::paper_pipeline::whole::publication::FEED;
    let (prepared, ready) = fixture();
    let index = packed(&json!({"targets":[prepared]}));
    let document = checked(vec![ready]);
    for identity in [
        Ok(json!({"id":999,"full_name":"fixture/paper","private":false,"archived":false})),
        Ok(json!({"id":123,"full_name":"fixture/other","private":false,"archived":false})),
        Err(Error::Dependency("provider unavailable".into())),
    ] {
        let mut files = BTreeMap::from([(FEED.to_owned(), index.clone())]);
        let mut identity = Some(identity);
        filter_with(
            &mut files,
            &document,
            |repo| {
                assert_eq!(repo, "fixture/paper");
                identity.take().unwrap()
            },
            |_, _, _, _| unreachable!(),
        )
        .unwrap();
        assert!(identity.is_none());
        assert_eq!(files[FEED], index);
    }
}

/// Select explicitly while the two production candidates are still published
/// in the active preparation index. All input records are the public bytes;
/// the production filter's provider reads authenticate Ortega's owner history.
#[test]
#[ignore = "reads the actual public pilot packages, checked target feed and GitHub owner history; no writes"]
fn actual_public_pilots_retire_only_the_prepared_entries() {
    use crate::paper_pipeline::whole::publication::FEED;
    let http = Http::new().unwrap().paper_source_reader().unwrap();
    let site = "https://papers.trureturing.org";
    let prepared = http
        .get(&format!("{site}/{FEED}"), feed::MAX_BYTES)
        .unwrap();
    let checked_bytes = http
        .get(&format!("{site}/{}", super::super::FEED), feed::MAX_BYTES)
        .unwrap();
    let document: Value = serde_json::from_slice(&prepared).unwrap();
    let checked_document: Value = serde_json::from_slice(&checked_bytes).unwrap();
    let checked_feed = feed::Feed::new(&checked_document).unwrap();
    let mut files = BTreeMap::from([(FEED.to_owned(), prepared)]);
    let mut pilots = BTreeSet::new();
    for (work, source_version, changed) in [
        ("shevelev-2012-conjecture-40", 2, false),
        ("ortega-pena-ancavil-2026-question-5-2-straight", 3, true),
    ] {
        let row = arr(&document["targets"])
            .iter()
            .find(|row| row["work"] == work && row["version"] == source_version)
            .expect("live prepared pilot required");
        let identity = s(&row["identity"]);
        let admitted = checked_feed
            .target(identity)
            .unwrap()
            .expect("live admitted pilot required");
        assert_eq!(admitted["state"], "ready", "{work}");
        assert!(arr(&admitted["proofs"]).is_empty());
        assert!(
            scope_matches(row, &admitted),
            "{work}: exact source and environment must match"
        );
        assert!(
            admitted_owner(&admitted),
            "{work}: intact owner and elaboration evidence required"
        );
        assert_eq!(
            row["target"]["sha256"] != admitted["target_sha256"],
            changed,
            "{work}: original preparation lineage"
        );
        let path = s(&row["package"]["path"]);
        assert!(matches(
            r"^prepared-paper-targets/[a-f0-9]{64}\.json$",
            path
        ));
        let package = http
            .get(&format!("{site}/{path}"), feed::MAX_BYTES)
            .unwrap();
        assert_eq!(
            sha(&package),
            row["package"]["sha256"],
            "{work}: original package digest"
        );
        files.insert(path.to_owned(), package);
        pilots.insert(identity.to_owned());
    }
    let originals = files.clone();
    let checked_path = tempfile::NamedTempFile::new().unwrap();
    fs::write(checked_path.path(), &checked_bytes).unwrap();
    filter(&mut files, checked_path.path(), &http).unwrap();
    let filtered: Value = serde_json::from_slice(&files[FEED]).unwrap();
    for identity in pilots {
        assert!(
            arr(&filtered["targets"])
                .iter()
                .all(|row| row["identity"] != identity),
            "live duplicate remains for {identity}"
        );
    }
    assert_eq!(files.len(), originals.len());
    for (path, bytes) in originals.iter().filter(|(name, _)| name.as_str() != FEED) {
        assert_eq!(&files[path], bytes, "original package changed: {path}");
    }
    assert_eq!(
        fs::read(checked_path.path()).unwrap(),
        checked_bytes,
        "checked proof and credit feed changed"
    );
}
