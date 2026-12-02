use super::*;
use crate::github::State;

const OLD: &str = "old-paper";
const NEW: &str = "10.5281-zenodo.100-a-useful-theorem";

struct Fetcher(BTreeMap<String, Vec<u8>>);
impl Fetch for Fetcher {
    fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
        self.0
            .get(url)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("uncaptured public URL: {url}")))
    }
}

struct Git {
    name: String,
    files: BTreeMap<String, Vec<u8>>,
    hub: BTreeMap<String, Vec<u8>>,
    revision: String,
    tree: String,
    writes: usize,
    lost_response: bool,
    live_publisher: bool,
    hub_built: bool,
}

impl Git {
    fn info(&self) -> Value {
        json!({"id":42,"name":self.name,"full_name":format!("{ORG}/{}",self.name),
            "private":false,"archived":false,"default_branch":"main"})
    }
}
impl Api for Git {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        _: bool,
    ) -> Result<Option<Value>> {
        if path.contains("/actions/workflows/publish.yml/runs?") {
            return Ok(Some(json!({"total_count":u64::from(self.live_publisher)})));
        }
        if method == "GET" && path == "/repositories/42" {
            return Ok(Some(self.info()));
        }
        if method == "GET" && path.ends_with("/pages/builds/latest") {
            return Ok(Some(
                json!({"status":if self.hub_built {"built"} else {"building"},"commit":"b".repeat(40)}),
            ));
        }
        if method == "GET" && path == format!("/repos/{ORG}/{HUB}/git/ref/heads/main") {
            return Ok(Some(json!({"object":{"sha":"b".repeat(40)}})));
        }
        if method == "GET" && path == format!("/repos/{ORG}/{}/branches/main", self.name) {
            return Ok(Some(
                json!({"name":"main","commit":{"sha":self.revision,"commit":{"tree":{"sha":self.tree}}}}),
            ));
        }
        if method == "PATCH" && path == format!("/repos/{ORG}/{OLD}") {
            assert_eq!(body.unwrap(), &json!({"name":NEW}));
            self.writes += 1;
            self.name = NEW.into();
            if self.lost_response {
                self.lost_response = false;
                return Err(Error::Uncertain("lost rename response".into()));
            }
            return Ok(Some(self.info()));
        }
        Err(Error::Invalid(format!(
            "uncaptured GitHub request: {method} {path}"
        )))
    }
    fn repo(&mut self, name: &str, missing: bool) -> Result<Option<Value>> {
        if name == self.name {
            return Ok(Some(self.info()));
        }
        assert!(missing);
        Ok(None)
    }
    fn state(&mut self, name: &str) -> Result<State> {
        let hub = name == HUB;
        let files = if hub {
            &self.hub
        } else {
            assert_eq!(name, self.name);
            &self.files
        };
        Ok(State {
            branch: "main".into(),
            parent: if hub {
                "b".repeat(40)
            } else {
                self.revision.clone()
            },
            tree: self.tree.clone(),
            entries: files
                .iter()
                .map(|(path, bytes)| {
                    (
                        path.clone(),
                        json!({"path":path,"type":"blob","mode":"100644","sha":blob_sha(bytes)}),
                    )
                })
                .collect(),
        })
    }
    fn blob(&mut self, name: &str, entry: &Value) -> Result<Vec<u8>> {
        let files = if name == HUB { &self.hub } else { &self.files };
        Ok(files[s(&entry["path"])].clone())
    }
}

fn fixture(root: &Path) -> (Git, Fetcher, Value) {
    let pdf = b"frozen PDF".to_vec();
    let source = b"frozen TeX".to_vec();
    let work = json!({"work":"example","title":"A useful theorem","current_version":1,
        "doi":"10.5281/zenodo.102","concept_doi":"10.5281/zenodo.100",
        "authors":[{"name":"A. Researcher","affiliation":"Example University"}],"license":"CC-BY-4.0",
        "pdf":{"bytes":pdf.len(),"sha256":sha(&pdf)},"source":{"bytes":source.len(),"sha256":sha(&source)}});
    let record = json!({"id":102,"metadata":{"doi":work["doi"],"title":work["title"],"version":"1",
        "creators":work["authors"],"license":{"id":"cc-by-4.0"},"relations":{"version":[{"parent":{"pid_value":"100"}}]}},
        "files":[{"key":"paper.pdf","size":pdf.len()},{"key":"source.zip","size":source.len()}]});
    let fetch = Fetcher(BTreeMap::from([
        ("https://zenodo.org/api/records/102".into(), packed(&record)),
        (
            "https://zenodo.org/api/records/102/files/paper.pdf/content".into(),
            pdf.clone(),
        ),
        (
            "https://zenodo.org/api/records/102/files/source.zip/content".into(),
            source,
        ),
        (original_pdf_url(OLD, &"a".repeat(40)), pdf),
    ]));
    write(&root.join("repositories.json"), &json!({"example":OLD})).unwrap();
    write(&root.join("works.json"), &json!({"works":[work.clone()]})).unwrap();
    write(
        &root.join("publisher.json"),
        &json!({"repository_aliases":{}}),
    )
    .unwrap();
    let git = Git {
        name: OLD.into(),
        files: BTreeMap::from([
            ("paper.json".into(), packed(&json!({"work":work.clone()}))),
            ("paper.pdf".into(), b"frozen PDF".to_vec()),
            ("source.archive".into(), b"frozen TeX".to_vec()),
        ]),
        hub: BTreeMap::new(),
        revision: "a".repeat(40),
        tree: "c".repeat(40),
        writes: 0,
        lost_response: false,
        live_publisher: false,
        hub_built: true,
    };
    (git, fetch, work)
}

fn staged(root: &Path, git: &mut Git, fetch: &Fetcher) -> (std::path::PathBuf, std::path::PathBuf) {
    let path = root.join("migration.json");
    prepare(root, &path, git, fetch).unwrap();
    let output = root.join("aliases");
    redirects(&path, &output, fetch).unwrap();
    git.hub = files(&output, &[]).unwrap();
    assert!(git.hub.contains_key("404.html"));
    (path, root.join("receipts.json"))
}

#[test]
fn immutable_identity_rename_recovers_a_lost_response_without_another_write() {
    let temp = tempfile::tempdir().unwrap();
    let (mut git, fetch, _) = fixture(temp.path());
    let (path, journal) = staged(temp.path(), &mut git, &fetch);
    git.lost_response = true;
    assert!(apply(&path, &journal, "example", &mut git, &fetch).is_err());
    assert_eq!(
        read(&journal).unwrap()["rows"]["example"]["state"],
        "intent"
    );
    assert_eq!(git.writes, 1);
    let observed = apply(&path, &journal, "example", &mut git, &fetch).unwrap();
    assert_eq!(observed["state"], "renamed");
    assert_eq!(observed["repository_id"], 42);
    assert_eq!(observed["revision"], "a".repeat(40));
    apply(&path, &journal, "example", &mut git, &fetch).unwrap();
    assert_eq!(git.writes, 1);
    let repeated = apply_pending(&path, &journal, 10, &mut git, &fetch).unwrap();
    assert_eq!(repeated["observed"], json!([]));
    assert_eq!(git.writes, 1);
    let result = controls(&path, &journal, temp.path(), &mut git).unwrap();
    assert_eq!(result["mapping"]["example"], NEW);
    assert_eq!(result["aliases"]["example"], json!([OLD]));
    assert_eq!(
        result["material_locations"]["example"]["provider_repository_id"],
        42
    );
    assert_eq!(
        result["material_locations"]["example"]["original_repository"],
        format!("{ORG}/{OLD}")
    );
    assert_eq!(
        result["material_locations"]["example"]["current_repository"],
        format!("{ORG}/{NEW}")
    );
    assert_eq!(
        result["material_locations"]["example"]["observation"],
        observed
    );
}

#[test]
fn active_publisher_stale_source_and_missing_alias_build_all_prevent_a_write() {
    for failure in [
        "publisher",
        "source",
        "pages",
        "alias",
        "pdf",
        "enrolled",
        "doi",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let (mut git, mut fetch, _) = fixture(temp.path());
        let (path, journal) = staged(temp.path(), &mut git, &fetch);
        match failure {
            "publisher" => git.live_publisher = true,
            "source" => git.revision = "d".repeat(40),
            "pages" => git.hub_built = false,
            "alias" => {
                git.hub
                    .insert(format!("{OLD}/index.html"), b"unrelated HTML".to_vec());
            }
            "pdf" => {
                git.hub
                    .insert(format!("{OLD}/paper.pdf"), b"different PDF".to_vec());
            }
            "enrolled" => {
                git.files.insert(REGISTRY.into(), b"{}".to_vec());
            }
            "doi" => {
                fetch.0.insert(
                    "https://zenodo.org/api/records/102/files/source.zip/content".into(),
                    b"changed source".to_vec(),
                );
            }
            _ => unreachable!(),
        }
        assert!(
            apply(&path, &journal, "example", &mut git, &fetch).is_err(),
            "{failure}"
        );
        assert_eq!(git.writes, 0, "{failure}");
    }
}

#[test]
fn empty_enrolled_registry_still_requires_owner_admission_and_unknown_doi_stays_put() {
    let temp = tempfile::tempdir().unwrap();
    let (mut git, fetch, mut work) = fixture(temp.path());
    git.files.insert(
        REGISTRY.into(),
        packed(&json!({"repository":format!("{ORG}/{OLD}"),"targets":{}})),
    );
    let plan = prepare(
        temp.path(),
        &temp.path().join("migration.json"),
        &mut git,
        &fetch,
    )
    .unwrap();
    assert_eq!(
        plan["rows"]["example"]["status"],
        "owner_admission_required"
    );
    assert_eq!(plan["proposed_mapping"]["example"], OLD);
    work["doi"] = Value::Null;
    write(&temp.path().join("works.json"), &json!({"works":[work]})).unwrap();
    assert!(prepare(
        temp.path(),
        &temp.path().join("migration.json"),
        &mut git,
        &fetch
    )
    .is_err());
    let next = prepare(
        temp.path(),
        &temp.path().join("new-migration.json"),
        &mut git,
        &fetch,
    )
    .unwrap();
    assert_eq!(next["rows"]["example"]["status"], "blocked");
    assert_eq!(next["proposed_mapping"]["example"], OLD);
    assert_eq!(git.writes, 0);
}

#[test]
fn a_later_verified_doi_can_name_original_bytes_without_rewriting_legacy_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let (mut git, fetch, _) = fixture(temp.path());
    let mut paper: Value = serde_json::from_slice(&git.files["paper.json"]).unwrap();
    paper["work"]["doi"] = Value::Null;
    paper["work"]["concept_doi"] = Value::Null;
    paper["work"]["title"] = json!("An earlier bibliographic title");
    let original = packed(&paper);
    git.files.insert("paper.json".into(), original.clone());
    let (path, journal) = staged(temp.path(), &mut git, &fetch);
    let frozen_plan = read(&path).unwrap();
    assert_eq!(
        frozen_plan["rows"]["example"]["original_title"],
        "An earlier bibliographic title"
    );
    assert_eq!(
        frozen_plan["rows"]["example"]["catalog_title"],
        "A useful theorem"
    );
    apply(&path, &journal, "example", &mut git, &fetch).unwrap();
    assert_eq!(git.files["paper.json"], original);
    assert_eq!(git.writes, 1);
}

#[test]
fn changed_repository_archive_is_rejected_and_explicit_retry_preserves_original_failure() {
    let temp = tempfile::tempdir().unwrap();
    let (mut git, fetch, _) = fixture(temp.path());
    let path = temp.path().join("migration.json");
    git.files
        .insert("source.archive".into(), b"altered original".to_vec());
    let blocked = prepare(temp.path(), &path, &mut git, &fetch).unwrap();
    assert_eq!(blocked["rows"]["example"]["status"], "blocked");
    git.files
        .insert("source.archive".into(), b"frozen TeX".to_vec());
    let unchanged = prepare(temp.path(), &path, &mut git, &fetch).unwrap();
    assert_eq!(unchanged, blocked);
    struct InspectCheckpoint<'a> {
        path: &'a Path,
        inner: &'a Fetcher,
    }
    impl Fetch for InspectCheckpoint<'_> {
        fn fetch(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
            let partial = read(self.path)?;
            assert_eq!(partial["completed"], false);
            assert!(partial.get("proposed_mapping").is_none());
            assert!(partial.get("proposed_aliases").is_none());
            assert!(plan(self.path).is_err());
            self.inner.fetch(url, cap)
        }
    }
    let checked = InspectCheckpoint {
        path: &path,
        inner: &fetch,
    };
    let retried = retry_blocked(temp.path(), &path, &mut git, &checked).unwrap();
    assert_eq!(retried["rows"]["example"]["status"], "ready");
    assert_eq!(
        retried["rows"]["example"]["previous_discoveries"][0],
        blocked["rows"]["example"]
    );
    assert_eq!(git.writes, 0);
}

#[test]
fn exact_later_publication_can_name_a_repo_while_preserving_its_older_root() {
    let temp = tempfile::tempdir().unwrap();
    let (mut git, mut fetch, mut work) = fixture(temp.path());
    let original_root = git.files["paper.json"].clone();
    let original_pdf = git.files["paper.pdf"].clone();
    let current_pdf = b"second edition PDF with new results".to_vec();
    let current_source = b"second edition TeX with new proofs".to_vec();
    work["current_version"] = json!(2);
    work["pdf"] = json!({"sha256":sha(&current_pdf),"bytes":current_pdf.len()});
    work["source"] = json!({"sha256":sha(&current_source),"bytes":current_source.len()});
    write(
        &temp.path().join("works.json"),
        &json!({"works":[work.clone()]}),
    )
    .unwrap();
    let url = "https://zenodo.org/api/records/102";
    let mut deposit: Value = serde_json::from_slice(&fetch.0[url]).unwrap();
    deposit["metadata"]["version"] = json!("2");
    deposit["files"][0]["size"] = json!(current_pdf.len());
    deposit["files"][1]["size"] = json!(current_source.len());
    fetch.0.insert(url.into(), packed(&deposit));
    fetch.0.insert(
        "https://zenodo.org/api/records/102/files/paper.pdf/content".into(),
        current_pdf.clone(),
    );
    fetch.0.insert(
        "https://zenodo.org/api/records/102/files/source.zip/content".into(),
        current_source.clone(),
    );
    fetch.0.insert(
        format!(
            "https://raw.githubusercontent.com/{ORG}/{OLD}/{}/paper.pdf",
            git.revision
        ),
        original_pdf.clone(),
    );
    git.files.insert(
        "versions/v2/publication/paper.json".into(),
        packed(&json!({"work":work})),
    );
    git.files.insert(
        "versions/v2/publication/paper.pdf".into(),
        current_pdf.clone(),
    );
    git.files.insert(
        "versions/v2/publication/source.archive".into(),
        current_source,
    );
    let (path, journal) = staged(temp.path(), &mut git, &fetch);
    let pinned = read(&path).unwrap();
    let mut legacy = pinned.clone();
    legacy["rows"]["example"]
        .as_object_mut()
        .unwrap()
        .remove("root_pdf");
    write(&path, &legacy).unwrap();
    assert!(redirects(&path, &temp.path().join("unsafe-aliases"), &fetch).is_err());
    assert!(!temp.path().join("unsafe-aliases").exists());
    assert!(apply(&path, &journal, "example", &mut git, &fetch).is_err());
    let upgraded = retry_blocked(temp.path(), &path, &mut git, &fetch).unwrap();
    assert_eq!(
        upgraded["rows"]["example"]["root_pdf"],
        pinned["rows"]["example"]["root_pdf"]
    );
    assert_eq!(git.writes, 0);
    assert_eq!(
        read(&path).unwrap()["rows"]["example"]["edition_paper_path"],
        "versions/v2/publication/paper.json"
    );
    assert_eq!(git.hub[&format!("{OLD}/paper.pdf")], original_pdf);
    // Current-edition bytes must never replace the original public PDF.
    git.hub
        .insert(format!("{OLD}/paper.pdf"), current_pdf.clone());
    assert!(apply(&path, &journal, "example", &mut git, &fetch).is_err());
    assert_eq!(git.writes, 0);
    git.hub
        .insert(format!("{OLD}/paper.pdf"), original_pdf.clone());
    git.files
        .insert("paper.pdf".into(), b"wrong old PDF".to_vec());
    assert!(apply(&path, &journal, "example", &mut git, &fetch).is_err());
    assert_eq!(git.writes, 0);
    git.files.insert("paper.pdf".into(), original_pdf.clone());
    // Recovery uses the current repository name for API reads while retaining
    // the exact original revision/path in the frozen compatibility descriptor.
    git.lost_response = true;
    assert!(apply(&path, &journal, "example", &mut git, &fetch).is_err());
    apply(&path, &journal, "example", &mut git, &fetch).unwrap();
    assert_eq!(git.files["paper.json"], original_root);
    assert_eq!(git.files["paper.pdf"], original_pdf);
    assert_eq!(git.hub[&format!("{OLD}/paper.pdf")], original_pdf);
    assert_eq!(git.writes, 1);

    // A subsequent ordinary publisher first prepares the current edition, then
    // restores the checked migration binding before sealing. Its public
    // readback must independently detect an overwritten historical PDF.
    controls(&path, &journal, temp.path(), &mut git).unwrap();
    let config = read(&temp.path().join("publisher.json")).unwrap();
    let mapping = read(&temp.path().join("repositories.json")).unwrap();
    let site = temp.path().join("ordinary-site");
    let projections = temp.path().join("ordinary-projections");
    atomic(&projections.join(NEW).join("paper.pdf"), &current_pdf).unwrap();
    collection::redirects(&site, &mapping, &config["repository_aliases"], &projections).unwrap();
    assert_eq!(
        std::fs::read(site.join(OLD).join("paper.pdf")).unwrap(),
        current_pdf
    );
    fetch
        .0
        .insert(original_pdf_url(NEW, &git.revision), original_pdf.clone());
    stage_alias_pdfs(&site, &config, &mapping, &fetch).unwrap();
    assert_eq!(
        std::fs::read(site.join(OLD).join("paper.pdf")).unwrap(),
        original_pdf
    );
    let public = format!("{SITE}/{OLD}/paper.pdf");
    fetch.0.insert(public.clone(), original_pdf);
    let published = json!({"config":config,"mapping":mapping});
    verify_alias_pdf("example", &published, &fetch).unwrap();
    fetch.0.insert(public, current_pdf);
    assert!(verify_alias_pdf("example", &published, &fetch).is_err());
}

#[test]
fn a_preoperation_refresh_preserves_the_original_discovery_and_fences_started_journals() {
    let temp = tempfile::tempdir().unwrap();
    let (mut git, fetch, _) = fixture(temp.path());
    let (path, journal) = staged(temp.path(), &mut git, &fetch);
    git.revision = "d".repeat(40);
    assert!(apply(&path, &journal, "example", &mut git, &fetch).is_err());
    let mut interrupted = read(&path).unwrap();
    interrupted["completed"] = json!(false);
    for field in ["proposed_mapping", "proposed_aliases"] {
        interrupted.as_object_mut().unwrap().remove(field);
    }
    write(&path, &interrupted).unwrap();
    let refreshed =
        refresh_work(temp.path(), &path, &journal, "example", &mut git, &fetch).unwrap();
    assert_eq!(refreshed["rows"]["example"]["revision"], "d".repeat(40));
    assert_eq!(
        refreshed["rows"]["example"]["previous_discoveries"][0]["revision"],
        "a".repeat(40)
    );
    apply(&path, &journal, "example", &mut git, &fetch).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(refresh_work(temp.path(), &path, &journal, "example", &mut git, &fetch).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(git.writes, 1);
}

#[test]
fn a_versioned_descriptor_cannot_hide_a_conflicting_root_doi() {
    for field in ["doi", "concept_doi"] {
        let temp = tempfile::tempdir().unwrap();
        let (mut git, fetch, work) = fixture(temp.path());
        let mut root: Value = serde_json::from_slice(&git.files["paper.json"]).unwrap();
        root["work"]["pdf"]["sha256"] = Value::Null;
        root["work"][field] = json!("10.5281/zenodo.999");
        git.files.insert("paper.json".into(), packed(&root));
        git.files.insert(
            "versions/v1/publication/paper.json".into(),
            packed(&json!({"work":work})),
        );
        git.files.insert(
            "versions/v1/publication/paper.pdf".into(),
            b"frozen PDF".to_vec(),
        );
        git.files.insert(
            "versions/v1/publication/source.archive".into(),
            b"frozen TeX".to_vec(),
        );
        let plan = prepare(
            temp.path(),
            &temp.path().join("plan.json"),
            &mut git,
            &fetch,
        )
        .unwrap();
        assert_eq!(plan["rows"]["example"]["status"], "blocked", "{field}");
        assert_eq!(git.writes, 0);
    }
}

#[test]
fn actual_late_citation_requires_the_same_source_and_preserves_the_snapshot() {
    let temp = tempfile::tempdir().unwrap();
    let (mut git, mut fetch, mut work) = fixture(temp.path());
    work["doi"] = Value::Null;
    work["concept_doi"] = Value::Null;
    let original = work.clone();
    let url = "https://venue.example/api/v1/collected-papers/example";
    let current = json!({"id":"example","revision":"1","license":work["license"],"pdf":work["pdf"],"source":work["source"],
        "archive":{"doi":"10.5281/zenodo.102","concept_doi":"10.5281/zenodo.100"}});
    fetch.0.insert(url.into(), packed(&current));
    let row =
        candidate_with_citation(&mut git, &fetch, &work, OLD, "https://venue.example/").unwrap();
    assert_eq!(row["status"], "ready");
    assert_eq!(row["work"]["doi"], "10.5281/zenodo.102");
    assert_eq!(work, original);
    assert_eq!(row["citation_observation"]["sha256"], sha(&fetch.0[url]));
    for field in ["revision", "source", "license"] {
        let mut changed = current.clone();
        match field {
            "revision" => changed[field] = json!(2),
            "source" => changed[field]["sha256"] = json!("0".repeat(64)),
            "license" => changed[field] = json!("different"),
            _ => unreachable!(),
        }
        fetch.0.insert(url.into(), packed(&changed));
        assert!(
            candidate_with_citation(&mut git, &fetch, &work, OLD, "https://venue.example/")
                .is_err(),
            "{field}"
        );
    }
    assert_eq!(git.writes, 0);
}
