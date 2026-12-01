use super::*;
use mathesis_catalog_control::guidance;
use std::{collections::BTreeSet, io::Read};

const WORK: &str = "hardin-barker-a209723-edge-differences";
const REPO: &str = "10.5281-zenodo.23903300";
const RAW: &str = "https://raw.githubusercontent.com/mathesis-papers/10.5281-zenodo.23903300/main/";
const SITE: &str = "https://papers.trureturing.org/10.5281-zenodo.23903300/";
const EXPECTATION: &str =
    "output/papers/10.5281-zenodo.23903300/.mathesis/publication-citation.json";

fn capture() -> Value {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(
        include_bytes!("../fixtures/publication-doi-enrichment.json.gz").as_slice(),
    )
    .read_to_end(&mut bytes)
    .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

struct Replay {
    _temp: tempfile::TempDir,
    source: std::path::PathBuf,
    stage: std::path::PathBuf,
    git: Git,
    public: PublicationFetch,
    mapping: Value,
    original: Vec<u8>,
    current: Vec<u8>,
}

#[test]
fn ordinary_publisher_refuses_a_paper_target_origin_rename_before_paper_writes() {
    let mut replay = Replay::new(false);
    let mut plan = read(&replay.stage.join("plan.json")).unwrap();
    plan["config"]["repository_aliases"] = json!({WORK:["original-paper-address"]});
    write(&replay.stage.join("plan.json"), &plan).unwrap();
    write(&replay.source.join("publisher.json"), &plan["config"]).unwrap();
    replay
        .git
        .files
        .insert("catalog/publisher.json".into(), packed(&plan["config"]));
    replay.seal();
    let registry = packed(
        &json!({"schema":"mathesis.paper-targets.v1", "repository":"mathesis-papers/original-paper-address", "targets":{}}),
    );
    replay
        .git
        .files
        .insert(format!("{REPO}/lean/targets.json"), registry.clone());
    let before = replay.git.files.clone();
    let error = publisher::apply(
        &mut replay.git,
        &replay.source,
        &replay.stage,
        &mut json!({}),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("requires installed owner-admitted continuity"),
        "{error}"
    );
    assert_eq!(replay.git.files, before);
    assert!(replay
        .git
        .calls
        .iter()
        .all(|(method, _, _)| method == "GET"));
    assert_eq!(
        replay.git.files[&format!("{REPO}/lean/targets.json")],
        registry
    );
}

#[test]
fn immutable_same_version_publication_metadata_is_not_an_address_alias() {
    let mut replay = Replay::new(false);
    let renamed = "10.5281-zenodo.23903300-zeros-and-ones-proof-of-beck-s-conjectures";
    // Simulate the same repository at another transport address in memory only.
    // Its original version metadata, history and hashes remain exact.
    let original = replay.git.files.clone();
    for (path, bytes) in &original {
        if let Some(path) = path.strip_prefix(&format!("{REPO}/")) {
            replay
                .git
                .files
                .insert(format!("{renamed}/{path}"), bytes.clone());
        }
    }
    let projection = replay.projection();
    let mut paper = read(&projection.join("paper.json")).unwrap();
    paper["work"]["repository_name"] = json!(renamed);
    write(&projection.join("paper.json"), &paper).unwrap();
    let remote = replay.git.state(renamed).unwrap();
    let error = publisher::publication_snapshot(&mut replay.git, renamed, &remote, &projection)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("immutable current manuscript differs"),
        "{error}"
    );
    for (path, bytes) in original {
        assert_eq!(replay.git.files[&path], bytes);
    }
    assert!(replay.git.calls.is_empty());
}

impl Replay {
    fn new(enriched: bool) -> Self {
        let f = capture();
        assert_eq!(f["commit"], "3e92420038b068d1ae73034e1f6b4cba779b6272");
        assert_eq!(f["run_id"], 46562751085u64);
        assert_eq!(
            f["seal"]["sha256"],
            "aee250c91a3b2e64d1f37e0fe1e34aa7a391b2628bdecc20c4ed2bf229d8c730"
        );
        let original = unb64(s(&f["original_metadata_base64"])).unwrap();
        let current = unb64(s(&f["sealed_current_metadata_base64"])).unwrap();
        assert_eq!(
            sha(&original),
            "e7f9bdfbc04da4f6b3b3f3b8398d6ebcd6df1b085d53718fba29bf599f55b9a3"
        );
        assert_eq!(
            sha(&current),
            "a1999d811aa7926c77d6b73f0788a1ee3c04d7f092098738d875e495d852944a"
        );
        assert_eq!(sha(&current), f["seal"]["entry"]["sha256"]);
        let temp = tempfile::tempdir().unwrap();
        let stage = temp.path().join("stage");
        let source = temp.path().join("source");
        let output = stage.join("output");
        let projection = output.join("papers").join(REPO);
        let mut git = Git::default();
        let mut public = PublicationFetch::default();
        for (name, entry) in object(&f["trees"]).unwrap() {
            // The runtime and its owned workflow are outside this partial
            // source snapshot. Their real updater has its own existing tests.
            if name.starts_with(".github/workflows/layer-mathesis-") {
                continue;
            }
            let bytes = unb64(s(&f["blobs"][s(&entry["sha"])])).unwrap();
            assert_eq!(
                blob_sha(&bytes),
                entry["sha"],
                "pinned captured blob {name}"
            );
            git.files.insert(format!("{REPO}/{name}"), bytes.clone());
            git.modes
                .insert(format!("{REPO}/{name}"), s(&entry["mode"]).into());
            public.0.insert(format!("{RAW}{name}"), bytes);
        }
        git.heads.insert(REPO.into(), s(&f["commit"]).into());
        for name in ["paper.pdf", "source.archive"] {
            let bytes = &git.files[&format!("{REPO}/versions/v6/publication/{name}")];
            atomic(&projection.join(name), bytes).unwrap();
            public.0.insert(
                format!("{SITE}versions/v6/publication/{name}"),
                bytes.clone(),
            );
        }
        public.0.insert(
            format!("{SITE}versions/v6/publication/paper.json"),
            original.clone(),
        );
        let record = unb64(s(&f["registry_base64"])).unwrap();
        let registry = s(&f["registry_url"]);
        public.0.insert(registry.into(), record);
        for (name, key) in [
            ("paper.pdf", "note-v6.pdf"),
            ("source.archive", "source-v6.zip"),
        ] {
            public.0.insert(
                format!("{registry}/files/{key}/content"),
                git.files[&format!("{REPO}/versions/v6/publication/{name}")].clone(),
            );
        }
        atomic(
            &projection.join("paper.json"),
            if enriched { &current } else { &original },
        )
        .unwrap();
        let paper = read(&projection.join("paper.json")).unwrap();
        // Exercise the existing guide adapter too, using its admitted producer
        // bytes while retaining the captured original scientific README front.
        let readme = format!("# Current SDK projection\n{}", guidance::SECTION);
        atomic(&projection.join("README.md"), readme.as_bytes()).unwrap();
        atomic(&projection.join("CONTRIBUTING.md"), guidance::CONTRIBUTING).unwrap();
        write(&projection.join(".mathesis/generated.json"), &json!({"generated_paths":["README.md","CONTRIBUTING.md"],"sha256":{"README.md":sha(readme.as_bytes()),"CONTRIBUTING.md":sha(guidance::CONTRIBUTING)}})).unwrap();
        let mapping = json!({WORK:REPO});
        let config = json!({"book_works":[WORK],"repository_aliases":{}});
        for (name, value) in [
            ("publisher.json", config.clone()),
            ("repositories.json", mapping.clone()),
            ("publish.json", json!([])),
        ] {
            write(&source.join(name), &value).unwrap();
            git.files.insert(format!("catalog/{name}"), packed(&value));
        }
        write(&stage.join("plan.json"), &json!({"original_mapping":mapping,"mapping":mapping,"allow_list":[],"config":config,"new_works":[],"collection_works":[]})).unwrap();
        write(&output.join("catalog/repositories.json"), &mapping).unwrap();
        write(
            &output.join("catalog/works.json"),
            &json!({"works":[paper["work"]]}),
        )
        .unwrap();
        write(
            &output.join("catalog/snapshot.json"),
            &json!({"time":"2026-12-01T02:39:39Z"}),
        )
        .unwrap();
        let index = json!({"schema":"mathesis.archive-index.v1","generated_at":"2026-12-01T02:39:39Z","entries":if enriched {json!([{"kind":"collected","id":WORK,"version":6,"doi":paper["work"]["doi"]}])} else {json!([])}});
        write(&output.join("catalog/archive-index.json"), &index).unwrap();
        write(
            &output
                .join("catalog/materials")
                .join(WORK)
                .join("materials.json"),
            &json!({"reading":{},"slides":[],"videos":[],"visualizations":[]}),
        )
        .unwrap();
        // A synthetic empty old-products manifest isolates the publication
        // boundary; captured authored source/books/workflows remain real bytes.
        let materials = json!({"schema":"mathesis.materials.v1","work":WORK,"version":2,"repository_url":format!("https://github.com/mathesis-papers/{REPO}"),"site_url":SITE,"reading":{},"slides":[],"videos":[],"visualizations":[]});
        write(
            &stage
                .join("historical-materials")
                .join(format!("{REPO}.json")),
            &materials,
        )
        .unwrap();
        public
            .0
            .insert(SITE.into(), b"<html>Existing book".to_vec());
        public
            .0
            .insert(format!("{SITE}mathesis-materials.json"), packed(&materials));
        atomic(
            &output.join("site/index.html"),
            format!("<html><a href=\"{SITE}\">Reading and materials</a></html>").as_bytes(),
        )
        .unwrap();
        atomic(&output.join("site/CNAME"), b"papers.trureturing.org\n").unwrap();
        atomic(&output.join("profile/README.md"), b"profile").unwrap();
        atomic(&stage.join("checklist.md"), b"existing checklist").unwrap();
        write(
            &output.join("formalization/snapshot.json"),
            &json!({"schema":"mathesis.formalization-repository.v1"}),
        )
        .unwrap();
        write(
            &output.join("formalization/.mathesis/generated.json"),
            &json!({}),
        )
        .unwrap();
        publisher::factory(
            &output,
            &mapping,
            &BTreeMap::new(),
            &BTreeSet::from([WORK.into()]),
        )
        .unwrap();
        Self {
            _temp: temp,
            source,
            stage,
            git,
            public,
            mapping,
            original,
            current,
        }
    }
    fn projection(&self) -> std::path::PathBuf {
        self.stage
            .join("output/papers")
            .join(s(&self.mapping[WORK]))
    }
    fn rename_transport(&mut self, renamed: &str) {
        let old_projection = self.projection();
        self.mapping[WORK] = json!(renamed);
        std::fs::rename(old_projection, self.projection()).unwrap();
        let mut paper = read(&self.projection().join("paper.json")).unwrap();
        paper["work"]["repository_name"] = json!(renamed);
        write(&self.projection().join("paper.json"), &paper).unwrap();
        let mut plan = read(&self.stage.join("plan.json")).unwrap();
        plan["mapping"] = self.mapping.clone();
        plan["config"]["repository_aliases"] = json!({WORK:[REPO]});
        write(&self.stage.join("plan.json"), &plan).unwrap();
        for (path, bytes) in self.git.files.clone() {
            if let Some(path) = path.strip_prefix(&format!("{REPO}/")) {
                self.git.files.insert(format!("{renamed}/{path}"), bytes);
            }
        }
        for (url, bytes) in self.public.0.clone() {
            if let Some(path) = url.strip_prefix(RAW) {
                self.public.0.insert(
                    format!(
                        "https://raw.githubusercontent.com/mathesis-papers/{renamed}/main/{path}"
                    ),
                    bytes,
                );
            }
        }
    }
    fn prepare(&self) -> Result<()> {
        publisher::prepare_publication_citations(
            &self.stage.join("output"),
            &self.mapping,
            &BTreeSet::from([WORK.into()]),
            &self.public,
        )
    }
    fn seal(&self) {
        write(
            &self.stage.join("seal.json"),
            &publisher::seal_files(&self.stage).unwrap(),
        )
        .unwrap();
    }
    fn apply(&mut self) -> Result<Value> {
        let mut receipts = json!({});
        publisher::apply(&mut self.git, &self.source, &self.stage, &mut receipts)?;
        Ok(receipts)
    }
    fn deploy_to_fake(&mut self) {
        for (path, bytes) in &self.git.files {
            let (repo, path) = path.split_once('/').unwrap();
            self.public.0.insert(
                format!("https://raw.githubusercontent.com/mathesis-papers/{repo}/main/{path}"),
                bytes.clone(),
            );
        }
    }
    fn verify(&self) -> Value {
        publisher::verify(&self.stage, &self.public).unwrap()
    }
}

#[test]
fn authorized_same_work_navigation_preserves_original_publication_with_or_without_doi_enrichment() {
    let renamed = "10.5281-zenodo.23903300-zeros-and-ones-proof-of-beck-s-conjectures";
    for enriched in [false, true] {
        let mut replay = Replay::new(enriched);
        replay.rename_transport(renamed);
        if !enriched {
            // Address compatibility confers no DOI verification. No registry
            // call is needed when every citation field remains exactly frozen.
            replay
                .public
                .0
                .retain(|url, _| !url.starts_with("https://zenodo.org/"));
        }
        replay.prepare().unwrap();
        let evidence = read(
            &replay
                .projection()
                .join(".mathesis/publication-citation.json"),
        )
        .unwrap();
        let binding = &evidence["immutable_publication"];
        assert_eq!(
            unb64(s(&binding["metadata_base64"])).unwrap(),
            replay.original
        );
        assert_eq!(
            binding["repository_alias"],
            json!({"from":REPO,"to":renamed})
        );
        assert_eq!(
            evidence["schema"],
            if enriched {
                "mathesis.paper-doi-discovery.v1"
            } else {
                "mathesis.publication-navigation.v1"
            }
        );
        let before = replay.git.files.clone();
        let remote = replay.git.state(renamed).unwrap();
        let projection = replay.projection();
        let updates =
            publisher::publication_snapshot(&mut replay.git, renamed, &remote, &projection)
                .unwrap();
        assert_eq!(
            updates["versions/v6/publication/paper.json"],
            replay.original
        );
        for (path, bytes) in &updates {
            assert_eq!(
                *bytes,
                before[&format!("{renamed}/{path}")],
                "changed {path}"
            );
        }
        assert_eq!(
            replay.git.files, before,
            "snapshot planning wrote a repository"
        );
        assert_eq!(
            publisher::publication_snapshot(&mut replay.git, renamed, &remote, &projection)
                .unwrap(),
            updates
        );

        // Revoke or reassign the alias after prepare: sealed evidence cannot
        // authorize itself, even with all original metadata and hashes intact.
        let plan_path = replay.stage.join("plan.json");
        let plan = read(&plan_path).unwrap();
        for aliases in [
            json!({}),
            json!({"another-work":[REPO]}),
            json!({WORK:["unrelated-address"]}),
        ] {
            let mut changed = plan.clone();
            changed["config"]["repository_aliases"] = aliases;
            write(&plan_path, &changed).unwrap();
            assert!(publisher::publication_snapshot(
                &mut replay.git,
                renamed,
                &remote,
                &projection
            )
            .is_err());
        }
        write(&plan_path, &plan).unwrap();
        let expectation_path = projection.join(".mathesis/publication-citation.json");
        let expectation = std::fs::read(&expectation_path).unwrap();
        let mut forged: Value = serde_json::from_slice(&expectation).unwrap();
        forged["immutable_publication"]["repository_alias"]["from"] = json!("unrelated-address");
        write(&expectation_path, &forged).unwrap();
        assert!(
            publisher::publication_snapshot(&mut replay.git, renamed, &remote, &projection)
                .is_err()
        );
        atomic(&expectation_path, &expectation).unwrap();
        let current = std::fs::read(projection.join("paper.json")).unwrap();
        let paper: Value = serde_json::from_slice(&current).unwrap();
        for pointer in [
            "/work/work",
            "/work/current_version",
            "/work/title",
            "/work/authors/0/name",
            "/work/lean_source/revision",
            "/work/source/sha256",
            "/source_identity",
        ] {
            let mut changed = paper.clone();
            *changed.pointer_mut(pointer).unwrap() = json!("unrelated identity");
            write(&projection.join("paper.json"), &changed).unwrap();
            assert!(replay.prepare().is_err(), "alias accepted {pointer}");
        }
        atomic(&projection.join("paper.json"), &current).unwrap();
        let history_path = format!("{renamed}/.mathesis/collection-history.json");
        replay.git.files.get_mut(&history_path).unwrap().push(b' ');
        let remote = replay.git.state(renamed).unwrap();
        assert!(
            publisher::publication_snapshot(&mut replay.git, renamed, &remote, &projection)
                .is_err()
        );
        assert_eq!(
            replay.git.files[&format!("{renamed}/versions/v6/publication/paper.json")],
            replay.original
        );
    }
}

#[test]
fn exact_v6_replay_preserves_immutable_bytes_enriches_catalog_and_retries() {
    for enriched in [false, true] {
        let mut replay = Replay::new(enriched);
        replay.prepare().unwrap();
        assert_eq!(replay.stage.join(EXPECTATION).is_file(), enriched);
        if enriched {
            // Already sealed DOI-only expectations predate the optional address
            // binding. Retain their original interpretation without requiring
            // any migration, registry/receipt edit or new metadata bytes.
            let path = replay.stage.join(EXPECTATION);
            let mut legacy = read(&path).unwrap();
            legacy["immutable_publication"]
                .as_object_mut()
                .unwrap()
                .remove("repository_alias");
            write(&path, &legacy).unwrap();
        }
        let before = replay.git.files.clone();
        let modes = replay.git.modes.clone();
        replay.seal();
        replay.apply().unwrap();
        for (path, bytes) in &before {
            if path.starts_with(&format!("{REPO}/"))
                && !["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"]
                    .iter()
                    .any(|n| path == &format!("{REPO}/{n}"))
            {
                assert_eq!(&replay.git.files[path], bytes, "original changed: {path}");
            }
        }
        assert_eq!(replay.git.modes, modes);
        assert_eq!(
            replay.git.files[&format!("{REPO}/versions/v6/publication/paper.json")],
            replay.original
        );
        assert_eq!(
            std::fs::read(replay.projection().join("paper.json")).unwrap(),
            if enriched {
                &replay.current
            } else {
                &replay.original
            }
            .clone()
        );
        assert_eq!(
            replay.git.files[&format!("{REPO}/CONTRIBUTING.md")],
            guidance::CONTRIBUTING
        );
        let marker_path = format!("{REPO}/.mathesis/generated.json");
        let old_marker: Value = serde_json::from_slice(&before[&marker_path]).unwrap();
        let mut guide_marker: Value =
            serde_json::from_slice(&replay.git.files[&marker_path]).unwrap();
        for name in ["README.md", "CONTRIBUTING.md"] {
            guide_marker["sha256"][name] = old_marker["sha256"][name].clone();
        }
        guide_marker["snapshot_identity"] = old_marker["snapshot_identity"].clone();
        assert_eq!(
            guide_marker, old_marker,
            "guide refresh changed original scientific ownership"
        );
        let before_readme =
            String::from_utf8(before[&format!("{REPO}/README.md")].clone()).unwrap();
        let after_readme =
            String::from_utf8(replay.git.files[&format!("{REPO}/README.md")].clone()).unwrap();
        assert_eq!(
            before_readme.split("\n## Contributions\n").next(),
            after_readme
                .split("\n## Prove a result from this paper\n")
                .next()
        );
        replay.deploy_to_fake();
        let report = replay.verify();
        assert_eq!(report["passed"], 1, "{report}");
        if enriched {
            let citation = &report["entries"][0]["citation"];
            assert_eq!(citation["doi"], "10.5281/zenodo.24692908");
            assert_eq!(citation["immutable_metadata_sha256"], sha(&replay.original));
            assert_eq!(
                citation["current_projection_metadata_sha256"],
                sha(&replay.current)
            );
            let catalog: Value =
                serde_json::from_slice(&replay.git.files["catalog/archive-index.json"]).unwrap();
            assert_eq!(catalog["entries"][0]["doi"], citation["doi"]);
        }
        let stable = replay.git.files.clone();
        replay.apply().unwrap();
        assert_eq!(
            replay.git.files, stable,
            "retry changed publication/history/guidance"
        );
        // Exercise the production Git transaction's actual no-op path, rather
        // than infer idempotency from this integration fake's equal file map.
        struct NoWrites;
        impl Api for NoWrites {
            fn call(
                &mut self,
                _: &str,
                _: &str,
                _: Option<&Value>,
                _: bool,
            ) -> Result<Option<Value>> {
                panic!("unchanged publication must not create a Git object or update a ref")
            }
        }
        let remote = replay.git.state(REPO).unwrap();
        let projection = replay.projection();
        let updates =
            publisher::publication_snapshot(&mut replay.git, REPO, &remote, &projection).unwrap();
        let receipt = NoWrites
            .sync(
                REPO,
                &updates,
                &|n| updates.contains_key(n),
                "retry",
                Some(remote),
                &BTreeMap::new(),
            )
            .unwrap();
        assert_eq!(receipt["changed_paths"], 0);
        assert_eq!(receipt["before"], receipt["after"]);
    }
}

#[test]
fn enrichment_refuses_science_attribution_identity_and_citation_mismatches() {
    let replay = Replay::new(true);
    let paper: Value = serde_json::from_slice(&replay.current).unwrap();
    for pointer in [
        "/work/abstract_text",
        "/work/title",
        "/work/authors/0/name",
        "/work/authors/1/affiliation",
        "/work/current_version",
        "/work/lean_source/revision",
        "/work/lean_source/url",
        "/work/published_on",
        "/work/versions/0/revision",
        "/work/license",
        "/work/work",
        "/work/repository_name",
        "/files/source/sha256",
        "/work/source/sha256",
        "/source_identity",
    ] {
        let mut changed = paper.clone();
        *changed.pointer_mut(pointer).unwrap() = json!("changed input");
        write(&replay.projection().join("paper.json"), &changed).unwrap();
        assert!(replay.prepare().is_err(), "accepted {pointer}");
    }
    atomic(&replay.projection().join("paper.json"), &replay.current).unwrap();
    let index_path = replay.stage.join("output/catalog/archive-index.json");
    let index = read(&index_path).unwrap();
    let mut foreign_kind = index.clone();
    foreign_kind["entries"][0]["kind"] = json!("record");
    write(&index_path, &foreign_kind).unwrap();
    assert!(
        replay.prepare().is_err(),
        "accepted another archive origin kind"
    );
    for field in ["id", "version", "doi", "kind"] {
        let mut wrong = index.clone();
        wrong["entries"][0][field] = json!("wrong citation identity");
        write(&index_path, &wrong).unwrap();
        assert!(replay.prepare().is_err(), "accepted archive {field}");
    }
    let mut duplicate = index.clone();
    duplicate["entries"].as_array_mut().unwrap().push(
        json!({"kind":"collected","id":"another-work","version":6,"doi":"10.5281/zenodo.24692908"}),
    );
    write(&index_path, &duplicate).unwrap();
    assert!(replay.prepare().is_err());
    write(&index_path, &index).unwrap();
    let pdf = std::fs::read(replay.projection().join("paper.pdf")).unwrap();
    atomic(&replay.projection().join("paper.pdf"), b"wrong PDF").unwrap();
    assert!(replay.prepare().is_err());
    atomic(&replay.projection().join("paper.pdf"), &pdf).unwrap();
    let record_url = "https://zenodo.org/api/records/24692908";
    let record: Value = serde_json::from_slice(&replay.public.0[record_url]).unwrap();
    for pointer in [
        "/id",
        "/metadata/doi",
        "/metadata/title",
        "/metadata/version",
        "/metadata/creators/0/name",
        "/metadata/creators/1/affiliation",
        "/metadata/license/id",
        "/metadata/relations/version/0/parent/pid_value",
        "/files/0/size",
    ] {
        let mut wrong = record.clone();
        *wrong.pointer_mut(pointer).unwrap() = json!("wrong registry identity");
        let mut fetch = PublicationFetch(replay.public.0.clone());
        fetch.0.insert(record_url.into(), packed(&wrong));
        assert!(
            publisher::prepare_publication_citations(
                &replay.stage.join("output"),
                &replay.mapping,
                &BTreeSet::from([WORK.into()]),
                &fetch
            )
            .is_err(),
            "accepted registry {pointer}"
        );
    }
    assert!(!replay.stage.join(EXPECTATION).exists());
    // A new hash or formatting change alone cannot authorize substitution.
    let mut formatting = replay.original.clone();
    formatting.push(b' ');
    atomic(&replay.projection().join("paper.json"), &formatting).unwrap();
    assert!(replay.prepare().is_err());
    atomic(&replay.projection().join("paper.json"), &replay.current).unwrap();
    let mut already_cited: Value = serde_json::from_slice(&replay.original).unwrap();
    already_cited["work"]["doi"] = json!("10.5281/zenodo.23903301");
    let mut fetch = PublicationFetch(replay.public.0.clone());
    fetch.0.insert(
        format!("{RAW}versions/v6/publication/paper.json"),
        packed(&already_cited),
    );
    assert!(
        publisher::prepare_publication_citations(
            &replay.stage.join("output"),
            &replay.mapping,
            &BTreeSet::from([WORK.into()]),
            &fetch
        )
        .is_err(),
        "replaced an existing version DOI"
    );
}

#[test]
fn enriched_apply_keeps_stage_seal_history_guard_partial_receipt_and_readback_strength() {
    let mut replay = Replay::new(true);
    replay.prepare().unwrap();
    replay.seal();
    let expectation = std::fs::read(replay.stage.join(EXPECTATION)).unwrap();
    atomic(&replay.stage.join(EXPECTATION), b"edited expectation").unwrap();
    assert!(replay
        .apply()
        .unwrap_err()
        .to_string()
        .contains("staged bytes changed"));
    atomic(&replay.stage.join(EXPECTATION), &expectation).unwrap();
    let before = replay.git.files.clone();
    for name in [
        "versions/v6/publication/paper.json",
        "versions/v6/publication/paper.pdf",
        "versions/v6/publication/source.archive",
        "versions/v2/manuscript/note.tex",
        ".mathesis/collection-history.json",
    ] {
        let path = format!("{REPO}/{name}");
        replay.git.files.get_mut(&path).unwrap().push(b' ');
        let changed = replay.git.files.clone();
        let mut receipts = json!({});
        assert!(
            publisher::apply(
                &mut replay.git,
                &replay.source,
                &replay.stage,
                &mut receipts
            )
            .is_err(),
            "accepted modified {name}"
        );
        assert_eq!(replay.git.files, changed, "failure mutated repository");
        assert_eq!(receipts[REPO]["changed_paths"], 0);
        assert_eq!(receipts[REPO]["before"], receipts[REPO]["after"]);
        replay.git.files = before.clone();
    }
    // Replacing both history and its target hash cannot adopt a new baseline.
    let history_path = format!("{REPO}/.mathesis/collection-history.json");
    let metadata_path = format!("{REPO}/versions/v6/publication/paper.json");
    replay
        .git
        .files
        .insert(metadata_path, replay.current.clone());
    let mut changed: Value = serde_json::from_slice(&replay.git.files[&history_path]).unwrap();
    changed["sha256"]["versions/v6/publication/paper.json"] = json!(sha(&replay.current));
    replay.git.files.insert(history_path, packed(&changed));
    assert!(replay
        .apply()
        .unwrap_err()
        .to_string()
        .contains("citation immutable history differs"));
    replay.git.files = before;
    replay.apply().unwrap();
    replay.deploy_to_fake();
    assert_eq!(replay.verify()["passed"], 1);
    for url in [
        format!("{RAW}versions/v6/publication/paper.json"),
        format!("{SITE}versions/v6/publication/paper.json"),
        format!("{RAW}versions/v6/publication/paper.pdf"),
        format!("{SITE}versions/v6/publication/source.archive"),
        format!("{RAW}.mathesis/collection-history.json"),
        "https://raw.githubusercontent.com/mathesis-papers/catalog/main/archive-index.json".into(),
        "https://zenodo.org/api/records/24692908/files/source-v6.zip/content".into(),
    ] {
        let original = replay.public.0[&url].clone();
        replay.public.0.remove(&url);
        assert_eq!(replay.verify()["passed"], 0, "missing {url}");
        replay.public.0.insert(url.clone(), replay.current.clone());
        assert_eq!(replay.verify()["passed"], 0, "wrong {url}");
        replay.public.0.insert(url, original);
    }
    assert_eq!(replay.verify()["passed"], 1);
}
