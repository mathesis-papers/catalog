use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const RECORD: &str = "WP-2026-0007";
const BUCKET: &str = "https://zenodo.org/api/files/11111111-1111-4111-8111-111111111111";
#[derive(Default)]
struct Store {
    jobs: BTreeMap<String, Value>,
    writes: usize,
}
impl Checkpoints for Store {
    fn jobs(&mut self) -> Result<Vec<Value>> {
        Ok(self.jobs.values().cloned().collect())
    }
    fn get(&mut self, key: &str) -> Result<Option<Value>> {
        Ok(self.jobs.get(key).cloned())
    }
    fn create(&mut self, job: &Value) -> Result<()> {
        ensure(!self.jobs.contains_key(s(&job["key"])), "already exists")?;
        self.save(job)
    }
    fn save(&mut self, job: &Value) -> Result<()> {
        self.writes += 1;
        self.jobs.insert(s(&job["key"]).into(), job.clone());
        Ok(())
    }
}
#[derive(Default)]
struct Remote {
    deposits: BTreeMap<u64, Value>,
    files: BTreeMap<u64, BTreeMap<String, Vec<u8>>>,
    creates: usize,
    newversions: usize,
    publishes: usize,
    uploads: usize,
    metadata_puts: usize,
    calls: usize,
    lose_create: bool,
    hide_created: bool,
    lose_publish: bool,
    lose_newversion: bool,
    async_publish: bool,
    reject_create: bool,
    fail_upload: bool,
}
struct FakeRegistry {
    remote: Rc<RefCell<Remote>>,
    configured: bool,
}
impl FakeRegistry {
    fn new(remote: Rc<RefCell<Remote>>) -> Self {
        Self {
            remote,
            configured: true,
        }
    }
}
fn response(body: Value) -> Receipt {
    let bytes = packed(&body);
    Receipt {
        body,
        status: 200,
        sha256: sha(&bytes),
        bytes: bytes.len(),
    }
}
fn draft(id: u64, concept: u64, metadata: Value) -> Value {
    json!({"id":id,"conceptrecid":concept.to_string(),"submitted":false,"state":"unsubmitted","metadata":metadata,
    "files":[],"links":{"bucket":BUCKET}})
}
impl Registry for FakeRegistry {
    fn configured(&self) -> bool {
        self.configured
    }
    fn json(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<Receipt> {
        let mut remote = self.remote.borrow_mut();
        remote.calls += 1;
        if method == "GET" && path.starts_with("/api/deposit/depositions?") {
            let found = if remote.hide_created {
                vec![]
            } else {
                remote.deposits.values().cloned().collect::<Vec<_>>()
            };
            return Ok(response(json!(found)));
        }
        if method == "POST" && path == "/api/deposit/depositions" {
            remote.creates += 1;
            if remote.reject_create {
                remote.reject_create = false;
                return Err(Error::Http {
                    service: "Zenodo".into(),
                    method: method.into(),
                    path: path.into(),
                    status: 429,
                    code: None,
                    field: None,
                    diagnostic: String::new(),
                });
            }
            let id = 51;
            remote
                .deposits
                .insert(id, draft(id, 50, body.unwrap()["metadata"].clone()));
            if remote.lose_create {
                remote.lose_create = false;
                return Err(Error::Uncertain("lost create response".into()));
            }
            return Ok(response(remote.deposits[&id].clone()));
        }
        let parts: Vec<_> = path.trim_start_matches('/').split('/').collect();
        let id: u64 = parts[3].parse().unwrap();
        if method == "POST" && path.ends_with("/actions/newversion") {
            remote.newversions += 1;
            let mut next = remote.deposits[&id].clone();
            next["id"] = json!(id + 1);
            next["submitted"] = json!(false);
            next["state"] = json!("unsubmitted");
            next["links"]
                .as_object_mut()
                .unwrap()
                .remove("latest_draft");
            remote.deposits.insert(id + 1, next);
            let files = remote.files[&id].clone();
            remote.files.insert(id + 1, files);
            remote.deposits.get_mut(&id).unwrap()["links"]["latest_draft"] = json!(format!(
                "https://zenodo.org/api/deposit/depositions/{}",
                id + 1
            ));
            if remote.lose_newversion {
                remote.lose_newversion = false;
                return Err(Error::Uncertain("lost new-version response".into()));
            }
            return Ok(response(remote.deposits[&id].clone()));
        }
        if method == "POST" && path.ends_with("/actions/publish") {
            remote.publishes += 1;
            if remote.async_publish {
                return Err(Error::Uncertain(
                    "publication is asynchronously admitted".into(),
                ));
            }
            let deposit = remote.deposits.get_mut(&id).unwrap();
            deposit["submitted"] = json!(true);
            deposit["state"] = json!("done");
            if remote.lose_publish {
                remote.lose_publish = false;
                return Err(Error::Uncertain("lost publication response".into()));
            }
            return Ok(response(remote.deposits[&id].clone()));
        }
        if method == "PUT" {
            remote.metadata_puts += 1;
            remote.deposits.get_mut(&id).unwrap()["metadata"] = body.unwrap()["metadata"].clone();
        }
        Ok(response(remote.deposits[&id].clone()))
    }
    fn upload(&mut self, _: &str, name: &str, bytes: &[u8]) -> Result<Receipt> {
        let mut remote = self.remote.borrow_mut();
        remote.calls += 1;
        remote.uploads += 1;
        if remote.fail_upload {
            remote.fail_upload = false;
            return Err(Error::Uncertain("lost upload".into()));
        }
        let id = *remote.deposits.keys().max().unwrap();
        remote
            .files
            .entry(id)
            .or_default()
            .insert(name.into(), bytes.to_vec());
        let files: Vec<_> = remote.files[&id]
            .iter()
            .map(|(n, b)| json!({"filename":n,"filesize":b.len()}))
            .collect();
        remote.deposits.get_mut(&id).unwrap()["files"] = json!(files);
        Ok(response(json!({})))
    }
    fn file(&mut self, url: &str, _: usize) -> Result<Vec<u8>> {
        let remote = self.remote.borrow();
        let id = *remote.deposits.keys().max().unwrap();
        Ok(remote.files[&id][url.rsplit('/').next().unwrap()].clone())
    }
}
struct Source {
    detail: RefCell<Value>,
    remote: Rc<RefCell<Remote>>,
    reads: Cell<usize>,
    revoke_at: Cell<usize>,
    pdf: Vec<u8>,
    source: RefCell<Vec<u8>>,
}
fn source(remote: Rc<RefCell<Remote>>) -> Source {
    let pdf = b"%PDF-1.4 exact accepted manuscript".to_vec();
    let source = b"\\documentclass{article} exact accepted source".to_vec();
    Source {
        detail: RefCell::new(
            json!({"summary":{"record":RECORD,"public":true,"title":"A precise theorem","authors":[{"name":"Wenlin Zhang","affiliation":"National University of Singapore; Chrono AI, Singapore"},{"name":"Haobo Ma","affiliation":"Chrono AI, Singapore"}],"abstract_text":"A self-contained mathematical result.","kind":"paper","archive_consent":true,"accepted_at":"2026-12-01T00:00:00Z"},
        "publication":{"version":1},"archive":{"marker":CONSENT,"licence":"CC-BY-4.0","consent_time":"2026-12-01T00:01:00Z",
            "pdf":{"url":"/api/v1/papers/files/pdf","sha256":sha(&pdf),"bytes":pdf.len()},
            "source":{"url":"/api/v1/papers/files/source","sha256":sha(&source),"bytes":source.len()}}}),
        ),
        remote,
        reads: Cell::new(0),
        revoke_at: Cell::new(usize::MAX),
        pdf,
        source: RefCell::new(source),
    }
}
impl Fetch for Source {
    fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
        if url.starts_with(&format!("{APP}/api/v1/papers?")) {
            return Ok(packed(
                &json!({"items":if self.detail.borrow()["summary"]["public"]==true {vec![self.detail.borrow()["summary"].clone()]}else{vec![]},"next_before":null}),
            ));
        }
        if url == format!("{APP}/api/v1/papers/{RECORD}") {
            let n = self.reads.get() + 1;
            self.reads.set(n);
            if n >= self.revoke_at.get() {
                self.detail.borrow_mut()["summary"]["archive_consent"] = json!(false);
            }
            return Ok(packed(&self.detail.borrow()));
        }
        if url == format!("{APP}/api/v1/papers/files/pdf") {
            return Ok(self.pdf.clone());
        }
        if url == format!("{APP}/api/v1/papers/files/source") {
            return Ok(self.source.borrow().clone());
        }
        let suffix = url.strip_prefix("https://zenodo.org/api/records/").unwrap();
        let parts: Vec<_> = suffix.split('/').collect();
        let id: u64 = parts[0].parse().unwrap();
        let remote = self.remote.borrow();
        let Some(deposit) = remote
            .deposits
            .get(&id)
            .filter(|deposit| deposit["submitted"] == true)
        else {
            return Err(Error::Http {
                service: "Zenodo".into(),
                method: "GET".into(),
                path: url.into(),
                status: 404,
                code: None,
                field: None,
                diagnostic: String::new(),
            });
        };
        if parts.len() > 1 {
            return Ok(remote.files[&id][parts[2]].clone());
        }
        let mut metadata = deposit["metadata"].clone();
        metadata["doi"] = json!(format!("10.5281/zenodo.{id}"));
        metadata["license"] = json!({"id":"cc-by-4.0"});
        metadata["relations"] =
            json!({"version":[{"parent":{"pid_value":deposit["conceptrecid"]}}]});
        let files: Vec<_> = remote.files[&id]
            .iter()
            .map(|(name, data)| json!({"key":name,"size":data.len()}))
            .collect();
        Ok(packed(
            &json!({"id":id,"doi":format!("10.5281/zenodo.{id}"),"conceptdoi":format!("10.5281/zenodo.{}",s(&deposit["conceptrecid"])),"submitted":true,"state":"done","metadata":metadata,"files":files}),
        ))
    }
}
fn setup() -> (FakeRegistry, Source, Store) {
    let remote = Rc::new(RefCell::new(Remote::default()));
    (
        FakeRegistry::new(remote.clone()),
        source(remote),
        Store::default(),
    )
}

#[test]
fn dry_run_and_missing_credential_write_nothing() {
    let (mut registry, source, mut store) = setup();
    assert_eq!(
        reconcile_record(RECORD, false, &mut registry, &source, &mut store).unwrap()["status"],
        "planned"
    );
    registry.configured = false;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "configuration_required"
    );
    assert!(store.jobs.is_empty());
    assert_eq!(store.writes, 0);
    assert_eq!(registry.remote.borrow().calls, 0);
}
#[test]
fn publishes_exact_author_metadata_and_original_files_once() {
    let (mut registry, source, mut store) = setup();
    let report = reconcile(true, &mut registry, &source, &mut store).unwrap();
    assert_eq!(report["entries"][0]["status"], "verified");
    assert_eq!(
        report["archive_index"]["entries"][0],
        json!({"kind":"record","id":RECORD,"version":1,"doi":"10.5281/zenodo.51"})
    );
    let again = reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    assert_eq!(again["status"], "verified");
    let remote = registry.remote.borrow();
    assert_eq!((remote.creates, remote.publishes), (1, 1));
    assert_eq!(remote.files[&51]["paper.pdf"], source.pdf);
    assert_eq!(remote.files[&51]["source.archive"], *source.source.borrow());
    assert_eq!(
        remote.deposits[&51]["metadata"]["creators"],
        source.detail.borrow()["summary"]["authors"]
    );
    assert!(remote.files[&51].contains_key("mathesis-archive.json"));
}
#[test]
fn lost_create_recovers_original_deposition_without_second_post() {
    let (mut registry, source, mut store) = setup();
    registry.remote.borrow_mut().lose_create = true;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "verified"
    );
    assert_eq!(registry.remote.borrow().creates, 1);
}
#[test]
fn uncertain_create_with_no_search_hit_never_recreates() {
    let (mut registry, source, mut store) = setup();
    {
        let mut r = registry.remote.borrow_mut();
        r.lose_create = true;
        r.hide_created = true;
    }
    for _ in 0..3 {
        assert_eq!(
            reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
            "uncertain"
        );
    }
    assert_eq!(registry.remote.borrow().creates, 1);
    assert_eq!(registry.remote.borrow().publishes, 0);
}
#[test]
fn lost_publish_recovers_public_receipt_without_republishing() {
    let (mut registry, source, mut store) = setup();
    registry.remote.borrow_mut().lose_publish = true;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "verified"
    );
    assert_eq!(registry.remote.borrow().publishes, 1);
}
#[test]
fn known_rejection_and_idempotent_upload_can_resume() {
    let (mut registry, source, mut store) = setup();
    registry.remote.borrow_mut().reject_create = true;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "retry_required"
    );
    registry.remote.borrow_mut().fail_upload = true;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "verified"
    );
    let remote = registry.remote.borrow();
    assert_eq!((remote.creates, remote.publishes), (2, 1));
}
#[test]
fn new_manuscript_edition_reuses_owned_concept() {
    let (mut registry, source, mut store) = setup();
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    source.detail.borrow_mut()["publication"]["version"] = json!(2);
    let result = reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    assert_eq!(result["verified"]["doi"], "10.5281/zenodo.52");
    assert_eq!(result["verified"]["concept_doi"], "10.5281/zenodo.50");
    let remote = registry.remote.borrow();
    assert_eq!(
        (remote.creates, remote.newversions, remote.publishes),
        (1, 1, 2)
    );
    assert_eq!(remote.deposits[&52]["metadata"]["version"], "2");
}

#[test]
fn lost_newversion_does_not_claim_an_unmarked_inherited_draft() {
    let (mut registry, source, mut store) = setup();
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    source.detail.borrow_mut()["publication"]["version"] = json!(2);
    registry.remote.borrow_mut().lose_newversion = true;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    let result = reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    assert_eq!(result["status"], "uncertain");
    assert_eq!(registry.remote.borrow().newversions, 1);
    assert_eq!(registry.remote.borrow().publishes, 1);
}

#[test]
fn preexisting_manual_version_draft_is_never_claimed_or_changed() {
    let (mut registry, source, mut store) = setup();
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    registry
        .json(
            "POST",
            "/api/deposit/depositions/51/actions/newversion",
            None,
        )
        .unwrap();
    let before = {
        let remote = registry.remote.borrow();
        (remote.uploads, remote.metadata_puts, remote.publishes)
    };
    source.detail.borrow_mut()["publication"]["version"] = json!(2);
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    let remote = registry.remote.borrow();
    assert_eq!(
        (remote.uploads, remote.metadata_puts, remote.publishes),
        before
    );
}

#[test]
fn acknowledged_version_id_survives_a_later_upload_failure() {
    let (mut registry, source, mut store) = setup();
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    source.detail.borrow_mut()["publication"]["version"] = json!(2);
    registry.remote.borrow_mut().fail_upload = true;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    let job = store
        .jobs
        .values()
        .find(|job| job["identity"]["version"] == 2)
        .unwrap();
    assert_eq!(job["deposit_id"], 52);
    assert_eq!(job["draft_identity"]["id"], 52);
    assert!(job["steps"]["new_version"]["receipt"].is_object());
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "verified"
    );
    assert_eq!(registry.remote.borrow().newversions, 1);
}

#[test]
fn uncertain_publish_allows_reads_only_even_if_draft_files_changed() {
    let (mut registry, source, mut store) = setup();
    registry.remote.borrow_mut().async_publish = true;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    let before = {
        let mut remote = registry.remote.borrow_mut();
        remote
            .files
            .get_mut(&51)
            .unwrap()
            .insert("paper.pdf".into(), b"changed externally".to_vec());
        (remote.uploads, remote.metadata_puts, remote.publishes)
    };
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    let remote = registry.remote.borrow();
    assert_eq!(
        (remote.uploads, remote.metadata_puts, remote.publishes),
        before
    );
}

#[test]
fn superseded_or_private_sources_allow_only_original_publication_readback() {
    let (mut registry, source, mut store) = setup();
    registry.remote.borrow_mut().lose_publish = true;
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["status"],
        "uncertain"
    );
    source.detail.borrow_mut()["publication"]["version"] = json!(2);
    let report = reconcile(true, &mut registry, &source, &mut store).unwrap();
    assert_eq!(report["recovered_originals"][0]["status"], "verified");
    assert_eq!(report["entries"][0]["status"], "verified");
    assert_eq!(registry.remote.borrow().publishes, 2);
    let (mut registry, source, mut store) = setup();
    registry.remote.borrow_mut().lose_publish = true;
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    source.detail.borrow_mut()["summary"]["public"] = json!(false);
    registry.configured = false;
    let before = registry.remote.borrow().calls;
    let report = reconcile(true, &mut registry, &source, &mut store).unwrap();
    assert_eq!(report["recovered_originals"][0]["status"], "verified");
    assert!(arr(&report["entries"]).is_empty());
    assert_eq!(registry.remote.borrow().calls, before);
}

#[test]
fn public_record_shape_file_classes_and_producer_work_identity_are_required() {
    let (mut registry, source, mut store) = setup();
    *source.source.borrow_mut() = source.pdf.clone();
    {
        let mut detail = source.detail.borrow_mut();
        detail["archive"]["source"]["sha256"] = json!(sha(&source.pdf));
        detail["archive"]["source"]["bytes"] = json!(source.pdf.len());
    }
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    let publication = load(RECORD, &source).unwrap();
    registry
        .remote
        .borrow_mut()
        .files
        .get_mut(&51)
        .unwrap()
        .remove("source.archive");
    assert!(verify_public(51, &publication, &source)
        .unwrap_err()
        .to_string()
        .contains("class is missing or ambiguous"));
    registry
        .remote
        .borrow_mut()
        .files
        .get_mut(&51)
        .unwrap()
        .insert("source.archive".into(), source.pdf.clone());
    registry
        .remote
        .borrow_mut()
        .files
        .get_mut(&51)
        .unwrap()
        .insert("duplicate.zip".into(), source.pdf.clone());
    assert!(verify_public(51, &publication, &source).is_err());
    registry
        .remote
        .borrow_mut()
        .files
        .get_mut(&51)
        .unwrap()
        .remove("duplicate.zip");
    let mut wrong = publication.work.clone();
    wrong["work"] = json!("WP-2026-0008");
    let record: Value = serde_json::from_slice(
        &source
            .fetch("https://zenodo.org/api/records/51", CAP)
            .unwrap(),
    )
    .unwrap();
    let expected =
        json!({"pdf":publication.identity["pdf"],"source":publication.identity["source"]});
    assert!(verify_registry_record(&record, &wrong, &expected, &source)
        .unwrap_err()
        .to_string()
        .contains("another work"));
    let mut invalid = record.clone();
    invalid["submitted"] = json!(false);
    assert!(verify_registry_record(&invalid, &publication.work, &expected, &source).is_err());
}

#[test]
fn resumed_checkpoint_binds_the_original_exact_consent_time() {
    let (mut registry, source, mut store) = setup();
    registry.remote.borrow_mut().fail_upload = true;
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    source.detail.borrow_mut()["archive"]["consent_time"] = json!("2026-12-02T00:00:00Z");
    let before = registry.remote.borrow().calls;
    assert!(reconcile_record(RECORD, true, &mut registry, &source, &mut store).is_err());
    assert_eq!(registry.remote.borrow().calls, before);
}

#[test]
fn naming_and_index_reuse_the_existing_public_verifier() {
    let (mut registry, source, mut store) = setup();
    let report = reconcile(true, &mut registry, &source, &mut store).unwrap();
    let publication = load(RECORD, &source).unwrap();
    let temp = tempfile::tempdir().unwrap();
    for (name, bytes) in &publication.files {
        fs::write(temp.path().join(name), bytes).unwrap();
    }
    write(
        &temp.path().join("paper.json"),
        &json!({"work":publication.work,"files":publication.identity}),
    )
    .unwrap();
    let evidence = naming_evidence(temp.path(), &report, &source)
        .unwrap()
        .unwrap();
    assert_eq!(evidence["version_doi"], "10.5281/zenodo.51");
    assert_eq!(evidence["catalog_doi"], Value::Null);
    let empty = json!({"schema":"mathesis.archive-index.v1","entries":[]});
    let merged = merge_index(&empty, &report).unwrap();
    assert_eq!(merged["entries"].as_array().unwrap().len(), 1);
    let mut changed = report.clone();
    changed["archive_index"]["entries"][0]["doi"] = json!("10.5281/zenodo.99");
    assert!(merge_index(&merged, &changed).is_err());
    registry.remote.borrow_mut().deposits.get_mut(&51).unwrap()["metadata"]["title"] =
        json!("An unrelated paper");
    assert!(naming_evidence(temp.path(), &report, &source).is_err());
}
#[test]
fn changed_source_same_version_and_revoked_consent_stop_publication() {
    let (mut registry, source, mut store) = setup();
    registry.remote.borrow_mut().fail_upload = true;
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    *source.source.borrow_mut() = b"different source".to_vec();
    {
        let mut d = source.detail.borrow_mut();
        d["archive"]["source"]["sha256"] = json!(sha(&source.source.borrow()));
        d["archive"]["source"]["bytes"] = json!(source.source.borrow().len());
    }
    assert!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store)
            .unwrap_err()
            .to_string()
            .contains("changed frozen artifacts")
    );
    assert_eq!(registry.remote.borrow().creates, 1);
    let (mut registry, source, mut store) = setup();
    source.revoke_at.set(4);
    assert!(reconcile_record(RECORD, true, &mut registry, &source, &mut store).is_err());
    assert_eq!(registry.remote.borrow().publishes, 0);
}
#[test]
fn existing_doi_is_preserved_and_collected_records_are_never_produced() {
    let (mut registry, source, mut store) = setup();
    reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    {
        let mut d = source.detail.borrow_mut();
        d["archive"]["doi"] = json!("10.5281/zenodo.51");
        d["archive"]["concept_doi"] = json!("10.5281/zenodo.50");
    }
    registry.configured = false;
    let result = reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap();
    assert_eq!(result["publication"], "retained");
    assert_eq!(registry.remote.borrow().creates, 1);
    assert!(record_id("upstream-collected-paper").is_err());
    for bad in [
        "https://evil.test/api/deposit/depositions/1",
        "https://zenodo.org/api/deposit/depositions/1?access_token=hidden",
    ] {
        assert!(client::deposit_link(bad).is_err());
    }
    assert!(client::bucket_link(
        "https://evil.test/api/files/11111111-1111-4111-8111-111111111111"
    )
    .is_err());
}

#[test]
fn reusing_a_legacy_doi_does_not_grant_ownership_or_create_a_second_concept() {
    let (mut registry, source, mut original) = setup();
    reconcile_record(RECORD, true, &mut registry, &source, &mut original).unwrap();
    let mut store = Store::default();
    {
        let mut detail = source.detail.borrow_mut();
        detail["archive"]["doi"] = json!("10.5281/zenodo.51");
        detail["archive"]["concept_doi"] = json!("10.5281/zenodo.50");
    }
    assert_eq!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store).unwrap()["publication"],
        "retained"
    );
    assert_eq!(
        store.jobs.values().next().unwrap()["ownership"],
        "reference_only"
    );
    {
        let mut detail = source.detail.borrow_mut();
        detail["publication"]["version"] = json!(2);
        detail["archive"]["doi"] = Value::Null;
        detail["archive"]["concept_doi"] = Value::Null;
    }
    assert!(
        reconcile_record(RECORD, true, &mut registry, &source, &mut store)
            .unwrap_err()
            .to_string()
            .contains("original concept lineage")
    );
    assert_eq!(registry.remote.borrow().creates, 1);
    assert_eq!(registry.remote.borrow().newversions, 0);
}
#[test]
fn saved_publication_stage_rechecks_live_archive_authority() {
    let (mut registry, source, mut store) = setup();
    let report = reconcile(true, &mut registry, &source, &mut store).unwrap();
    let mut publication = load(RECORD, &source).unwrap();
    publication.work["repository_name"] = json!(RECORD);
    let output = tempfile::tempdir().unwrap();
    let projection = output.path().join("papers").join(RECORD);
    fs::create_dir_all(&projection).unwrap();
    for (name, bytes) in &publication.files {
        fs::write(projection.join(name), bytes).unwrap();
    }
    write(
        &projection.join("paper.json"),
        &json!({"work":publication.work,"files":publication.identity}),
    )
    .unwrap();
    write(
        &output.path().join("catalog/works.json"),
        &json!({"works":[publication.work]}),
    )
    .unwrap();
    guard_report(output.path(), &report, None, &source).unwrap();
    source.detail.borrow_mut()["archive"]["doi"] = json!("10.5281/zenodo.999");
    assert!(guard_report(output.path(), &report, None, &source).is_err());
    source.detail.borrow_mut()["archive"]["doi"] = Value::Null;
    source.detail.borrow_mut()["summary"]["archive_consent"] = json!(false);
    assert!(guard_report(output.path(), &report, Some(RECORD), &source).is_err());
}

#[test]
fn real_ledger_fences_competing_archive_intents() {
    use crate::github::ledger_tests::Git;
    let mut api = Git::new(&BTreeMap::new());
    let mut peer = api.peer();
    let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
    let mut other = Ledger::new(&mut peer, "production-state").unwrap();
    let (registry, source, _) = setup();
    let p = load(RECORD, &source).unwrap();
    drop(registry);
    let mut job = json!({"kind":KIND,"key":p.key,"identity":p.identity,"phase":"ready","steps":{}});
    ledger.create(&job).unwrap();
    let mut held = other.get(&p.key).unwrap().unwrap();
    assert!(intent(&mut job, "create", &p.metadata, &mut ledger).unwrap());
    assert!(intent(&mut held, "create", &p.metadata, &mut other).is_err());
}
