// Run the actual engineering entry point, native installer and Ledger fences
// against a simulated GitHub account. No CI or model process is launched.
use super::*;
use crate::{doi::Fetch, github::State};

const REPO: &str = "mathesis-papers/fixture";
const PREFIX: &str = "/repos/mathesis-papers/fixture/";
const HOST: &str = ".github/workflows/layer-mathesis-check.yml";
const NATIVE: &str = ".github/workflows/paper-proof.yml";
const PAGES: &str = ".github/workflows/pages.yml";
const CHECKER: &str = "7eccaaf39cfc136b7ac516f7017cc637c55c3c5f";
const LEDGER: &str = "engineering/123.json";

struct Public {
    detail: Value,
    archive: Vec<u8>,
    host: Vec<u8>,
}
impl Fetch for Public {
    fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
        if url == format!("{}/api/v1/collected-papers/fixture", crate::github::APP) {
            return Ok(packed(&self.detail));
        }
        if url == format!("https://raw.githubusercontent.com/the-omega-institute/mathesis-paper-template/{}/{HOST}", "f".repeat(40)) {
            return Ok(self.host.clone());
        }
        assert_eq!(
            url,
            format!("{}/api/v1/fixture/archive", crate::github::APP)
        );
        Ok(self.archive.clone())
    }
}

struct Fixture {
    root: tempfile::TempDir,
    public: Public,
    originals: BTreeMap<String, Vec<u8>>,
    api: Git,
}

struct Git {
    git: PaperApi,
    bytes: BTreeMap<String, Vec<u8>>,
    ledger: BTreeMap<String, Vec<u8>>,
    ledger_revision: u64,
    effects: BTreeMap<String, usize>,
    uncertain: Option<(&'static str, bool)>,
    protection: Option<Value>,
    actions: Option<Value>,
    native_passed: bool,
    native_run_override: Option<Value>,
    native_jobs_override: Option<Value>,
    historical_native: Option<Value>,
    host_passed: bool,
    host_pr_association: bool,
    post_merge_host: Option<Value>,
    post_merge_attempt_branch: Option<String>,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let archive = b"fixture exact published source".to_vec();
        let pdf = b"fixture published PDF";
        let source =
            json!({"sha256":sha(&archive),"bytes":archive.len(),"url":"/api/v1/fixture/archive"});
        let work = json!({"work":"fixture","current_version":1,"publication":"public","license":"CC-BY-4.0",
            "authors":[{"name":"Original Author"}],"title":"Original paper","source":source,"pdf":{"sha256":sha(pdf),"bytes":pdf.len()}});
        write(
            &root.path().join("repositories.json"),
            &json!({"fixture":"fixture"}),
        )
        .unwrap();
        write(
            &root.path().join("publisher.json"),
            &json!({"mathesis_commit":CHECKER,"template_commit":"f".repeat(40)}),
        )
        .unwrap();
        write(&root.path().join("publish.json"), &json!(["fixture"])).unwrap();
        write(&root.path().join("works.json"), &json!({"works":[work]})).unwrap();
        let originals: BTreeMap<String, Vec<u8>> = BTreeMap::from([
            (
                "paper.json".into(),
                packed(&json!({"work":work,"files":{
                    "source":{"path":"source.archive","sha256":source["sha256"]},
                    "pdf":{"path":"paper.pdf","sha256":sha(pdf)}
                }})),
            ),
            ("source.archive".into(), archive.clone()),
            ("paper.pdf".into(), pdf.to_vec()),
            ("owner-data.txt".into(), b"Owner authored bytes".to_vec()),
            (HOST.into(), b"name: Existing host checks\n".to_vec()),
        ]);
        let mut git = PaperApi::new();
        git.info["full_name"] = json!(REPO);
        git.requested = REPO.into();
        git.draft = false;
        git.trees.insert(
            "c".repeat(40),
            originals
                .iter()
                .map(|(path, bytes)| (path.clone(), ("100644".into(), blob_sha(bytes))))
                .collect(),
        );
        let bytes = originals
            .values()
            .map(|bytes| (blob_sha(bytes), bytes.clone()))
            .collect();
        Self {
            root,
            public: Public {
                detail: json!({"id":"fixture","revision":"1","license":work["license"],"authors":work["authors"],"title":work["title"],"source":source}),
                archive,
                host: originals[HOST].clone(),
            },
            originals,
            api: Git {
                git,
                bytes,
                ledger: BTreeMap::from([(
                    "jobs/original-provider.json".into(),
                    packed(
                        &json!({"key":"original-provider","phase":"authoring","kind":"mathesis.paper-preparation.v1","agent_id":"original-handle"}),
                    ),
                )]),
                ledger_revision: 1,
                effects: BTreeMap::new(),
                uncertain: None,
                protection: None,
                actions: None,
                native_passed: false,
                native_run_override: None,
                native_jobs_override: None,
                historical_native: None,
                host_passed: true,
                host_pr_association: true,
                post_merge_host: None,
                post_merge_attempt_branch: None,
            },
        }
    }
    fn collection() -> Self {
        let mut fixture = Self::new();
        fixture.originals.remove(HOST);
        fixture
            .originals
            .insert(PAGES.into(), b"name: Existing collection Pages\n".to_vec());
        let marker = crate::collection::ownership(&fixture.originals, "fixture", &json!(1));
        fixture
            .originals
            .insert(crate::collection::MARKER.into(), marker);
        let tree = fixture.api.git.commits[&fixture.api.git.revision].clone();
        fixture.api.git.trees.insert(
            tree,
            fixture
                .originals
                .iter()
                .map(|(path, bytes)| (path.clone(), ("100644".into(), blob_sha(bytes))))
                .collect(),
        );
        fixture.api.bytes.extend(
            fixture
                .originals
                .values()
                .map(|bytes| (blob_sha(bytes), bytes.clone())),
        );
        fixture.api.host_passed = false;
        fixture
    }
    fn run(&mut self, action: &str) -> Result<Value> {
        engineering::run(
            self.root.path(),
            "fixture",
            123,
            1,
            action,
            true,
            &mut self.api,
            &self.public,
        )
    }
    fn lost(&mut self, action: &str, endpoint: &'static str, committed: bool) {
        self.api.uncertain = Some((endpoint, committed));
        assert!(
            matches!(self.run(action), Err(Error::Uncertain(_))),
            "{endpoint}"
        );
        assert_eq!(self.api.count(endpoint), 1);
    }
}

#[test]
fn collection_engineering_requires_real_native_ci_and_recovers_original_effects() {
    let mut f = Fixture::collection();
    let original_job = f.api.ledger["jobs/original-provider.json"].clone();
    let prepared = f.run("prepare").unwrap();
    assert_eq!(prepared["schema"], "mathesis.paper-engineering.v3");
    assert_eq!(prepared["intent"]["host_kind"], "collection");
    assert!(prepared["intent"]["host_sha256"].is_null());
    assert_eq!(object(&prepared["intent"]["files"]).unwrap().len(), 10);
    f.lost("propose", "git/refs", true);
    f.lost("propose", "pulls", true);
    f.run("propose").unwrap();
    f.api.merge();
    let before = f.api.effects.clone();
    let waiting = f.run("complete").unwrap();
    assert_eq!(waiting["phase"], "awaiting_native_ci");
    assert!(waiting["admission"].is_null());
    assert_eq!(f.api.effects, before);
    assert_eq!(f.run("complete").unwrap(), waiting);
    f.api.native_passed = true;
    f.lost("complete", "rulesets", true);
    f.lost("complete", "actions/policies", true);
    let installed = f.run("complete").unwrap();
    assert_eq!(installed["phase"], "installed");
    assert_eq!(installed["proof_credit"], false);
    assert_eq!(installed["admission"]["host_kind"], "collection");
    assert!(installed["admission"]["host_ci"].is_null());
    assert_eq!(
        installed["admission"]["native_ci"]["revision"],
        f.api.git.revision
    );
    assert_eq!(installed["admission"]["native_ci"]["run_id"], 21);
    assert_eq!(installed["intent"], prepared["intent"]);
    assert_eq!(f.api.ledger["jobs/original-provider.json"], original_job);
    for (path, bytes) in &f.originals {
        assert_eq!(f.api.actual_entries()[path].1, blob_sha(bytes));
    }
    for path in ["git/refs", "pulls", "rulesets", "actions/policies"] {
        assert_eq!(f.api.count(path), 1);
    }
    let before = f.api.effects.clone();
    assert_eq!(f.run("complete").unwrap(), installed);
    assert_eq!(f.run("status").unwrap(), installed);
    assert_eq!(f.api.effects, before);
}

#[test]
fn collection_engineering_refuses_partial_hosts_and_false_collection_markers() {
    for path in [
        ".CHRONO-HARNESS/config.json",
        "Books/partial/chapter.md",
        "docs/layer-mathesis/tool",
        "site.toml",
        ".mathesis/book.json",
        ".mathesis/paper-harness-bootstrap.json",
        ".mathesis/paper-harness-protection.json",
        ".mathesis/paper-harness-actions-policy.json",
        ".github/workflows/LAYER-MATHESIS-CHECK.yml",
    ] {
        let mut f = Fixture::collection();
        let tree = f.api.git.commits[&f.api.git.revision].clone();
        let changed = b"changed existing workflow".to_vec();
        let hash = blob_sha(&changed);
        f.api.bytes.insert(hash.clone(), changed);
        f.api
            .git
            .trees
            .get_mut(&tree)
            .unwrap()
            .insert(path.into(), ("100644".into(), hash));
        assert!(f.run("prepare").is_err(), "{path}");
        assert!(f.api.effects.is_empty());
        assert!(!f.api.ledger.contains_key(LEDGER));
    }
    for field in ["schema", "work", "version", "git_blobs", "sha256"] {
        let mut f = Fixture::collection();
        let mut marker: Value =
            serde_json::from_slice(&f.originals[crate::collection::MARKER]).unwrap();
        marker[field] = json!("wrong");
        let bytes = packed(&marker);
        let hash = blob_sha(&bytes);
        let tree = f.api.git.commits[&f.api.git.revision].clone();
        f.api.git.trees.get_mut(&tree).unwrap().insert(
            crate::collection::MARKER.into(),
            ("100644".into(), hash.clone()),
        );
        f.api.bytes.insert(hash, bytes);
        assert!(f.run("prepare").is_err(), "{field}");
        assert!(f.api.effects.is_empty());
        assert!(!f.api.ledger.contains_key(LEDGER));
    }
}

#[test]
fn collection_engineering_preserves_pages_and_rejects_host_insertion_after_merge() {
    for path in [PAGES, HOST] {
        let mut f = Fixture::collection();
        f.run("prepare").unwrap();
        f.run("propose").unwrap();
        f.api.merge();
        f.api.native_passed = true;
        let tree = f.api.git.commits[&f.api.git.revision].clone();
        let changed = b"changed existing workflow".to_vec();
        let hash = blob_sha(&changed);
        f.api.bytes.insert(hash.clone(), changed);
        f.api
            .git
            .trees
            .get_mut(&tree)
            .unwrap()
            .insert(path.into(), ("100644".into(), hash));
        let before = f.api.effects.clone();
        assert!(f.run("complete").is_err(), "{path}");
        assert_eq!(f.api.effects, before);
        assert_ne!(f.api.checkpoint()["phase"], "installed");
    }
}

#[test]
fn collection_engineering_refuses_success_without_exact_native_evidence() {
    for (field, wrong) in [
        ("head_sha", json!("d".repeat(40))),
        ("event", json!("pull_request")),
        ("head_branch", json!("unrelated")),
        ("path", json!(HOST)),
        ("repository", json!({"id":999})),
    ] {
        let mut f = Fixture::collection();
        f.run("prepare").unwrap();
        f.run("propose").unwrap();
        f.api.merge();
        f.api.native_passed = true;
        let mut wrong_run = f.api.ci_run(true);
        wrong_run[field] = wrong;
        f.api.native_run_override = Some(wrong_run);
        let before = f.api.effects.clone();
        let waiting = f.run("complete").unwrap();
        assert_eq!(waiting["phase"], "awaiting_native_ci", "{field}");
        assert!(waiting["admission"].is_null());
        assert_eq!(f.api.effects, before);
    }
    let mut f = Fixture::collection();
    f.run("prepare").unwrap();
    f.run("propose").unwrap();
    f.api.merge();
    f.api.native_passed = true;
    let mut jobs = f.api.jobs(true);
    jobs["jobs"][0]["steps"][0]["conclusion"] = json!("skipped");
    f.api.native_jobs_override = Some(jobs);
    let before = f.api.effects.clone();
    assert!(f.run("complete").is_err());
    assert_eq!(f.api.effects, before);
    assert!(f.api.checkpoint()["admission"].is_null());
}

#[test]
fn collection_engineering_requires_current_native_ci_before_proof_policies() {
    let mut f = Fixture::collection();
    f.run("prepare").unwrap();
    f.run("propose").unwrap();
    f.api.merge();
    let merge = f.api.git.revision.clone();
    let mut run = f.api.ci_run(true);
    run["id"] = json!(22);
    f.api.historical_native = Some(run);
    let current = "d".repeat(40);
    f.api
        .git
        .commits
        .insert(current.clone(), f.api.git.commits[&merge].clone());
    f.api.git.revision = current.clone();
    let before = f.api.effects.clone();
    let waiting = f.run("complete").unwrap();
    assert_eq!(waiting["phase"], "awaiting_native_ci");
    assert_eq!(waiting["native_verification"]["revision"], current);
    assert!(waiting["admission"].is_null());
    assert_eq!(f.api.effects, before);
    f.api.native_passed = true;
    let installed = f.run("complete").unwrap();
    assert_eq!(installed["phase"], "installed");
    assert_eq!(installed["admission"]["native_ci"]["revision"], merge);
    assert_eq!(
        installed["admission"]["current_native_ci"]["revision"],
        current
    );
    assert_eq!(installed["completion"]["native_ci"]["revision"], current);
}

impl Git {
    fn count(&self, path: &str) -> usize {
        self.effects.get(path).copied().unwrap_or(0)
    }
    fn checkpoint(&self) -> Value {
        serde_json::from_slice(&self.ledger[LEDGER]).unwrap()
    }
    fn actual_entries(&self) -> &Entries {
        &self.git.trees[&self.git.commits[&self.git.revision]]
    }
    fn merge(&mut self) {
        let head = self.git.head.clone().unwrap();
        self.git.revision = head.clone();
        let pr = self.git.pull.as_mut().unwrap();
        pr["state"] = json!("closed");
        pr["merged"] = json!(true);
        pr["merged_at"] = json!("2026-12-04T10:00:00Z");
        pr["merged_by"] = json!({"type":"User","id":456,"login":"owner"});
        pr["merge_commit_sha"] = json!(head);
    }
    fn ci_run(&self, native: bool) -> Value {
        let head = if native {
            self.git.revision.as_str()
        } else {
            self.git.head.as_deref().unwrap()
        };
        json!({"id":if native {21}else{11},"run_attempt":1,"workflow_id":if native {20}else{10},
            "head_sha":head,"event":if native {"workflow_dispatch"}else{"pull_request"},
            "path":if native {NATIVE}else{HOST},"status":"completed","conclusion":"success",
            "repository":{"id":123},"head_branch":if native {"main"}else{"mathesis/enroll-fixture"},
            "pull_requests":if native || self.host_pr_association {json!([{"number":3}])} else {json!([])}})
    }
    fn jobs(&self, native: bool) -> Value {
        let names: Vec<&str> = if native {
            vec![
                "Exercise real proof acceptance and rejection in the sandbox",
                "Extract target statements for maintenance validation",
                "Preserve actual inputs and receipts",
            ]
        } else {
            vec![
                "Check and test the native layer",
                "Check four-zone layout, paper record and bilingual book mapping",
            ]
        };
        json!({"total_count":1,"jobs":[{"name":if native {"Paper contribution checks"}else{"check"},
            "conclusion":"success","steps":names.iter().map(|name|json!({"name":name,"conclusion":if native||self.host_passed {"success"}else{"skipped"}})).collect::<Vec<_>>() }]})
    }
}

impl Api for Git {
    fn publisher_app_actor(&mut self) -> Result<u64> {
        Ok(4567)
    }
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        missing: bool,
    ) -> Result<Option<Value>> {
        let endpoint = path.strip_prefix(PREFIX).expect("one selected repository");
        let mut lost = false;
        if method != "GET" {
            *self.effects.entry(endpoint.into()).or_default() += 1;
            if self.uncertain.is_some_and(|(target, _)| target == endpoint) {
                let (_, commit) = self.uncertain.take().unwrap();
                if !commit {
                    return Err(Error::Uncertain("unobserved mutation".into()));
                }
                lost = true;
            }
        }
        let value = match (method, endpoint) {
            ("GET", "branches/main/protection") => None,
            ("GET", "branches/main") => Some(
                json!({"protected":self.protection.is_some(),"commit":{"sha":self.git.revision}}),
            ),
            ("GET", "rulesets?includes_parents=true&per_page=100") => Some(json!(self
                .protection
                .as_ref()
                .into_iter()
                .map(|rule| json!({"id":71,"name":rule["name"],"source_type":"Repository"}))
                .collect::<Vec<_>>())),
            ("GET", "rulesets/71") => self.protection.clone(),
            ("GET", "rules/branches/main") => {
                Some(self.protection.as_ref().unwrap()["rules"].clone())
            }
            ("POST", "rulesets") => {
                assert!(self.protection.is_none());
                let mut policy = body.unwrap().clone();
                policy["id"] = json!(71);
                self.protection = Some(policy.clone());
                Some(policy)
            }
            ("GET", "actions/policies?has_parents=true&per_page=100&page=1") => Some(
                json!({"total_count":usize::from(self.actions.is_some()),"policies":self.actions.as_ref().into_iter().collect::<Vec<_>>()}),
            ),
            ("GET", "actions/policies/81") => self.actions.clone(),
            ("POST", "actions/policies") => {
                assert!(self.actions.is_none());
                let mut policy = body.unwrap().clone();
                policy["id"] = json!(81);
                policy["target"] = json!("actions");
                policy["source_type"] = json!("Repository");
                policy["source"] = json!(REPO);
                self.actions = Some(policy.clone());
                Some(policy)
            }
            ("GET", "pulls/3") => self.git.pull.clone(),
            ("GET", "collaborators/owner/permission") => {
                Some(json!({"user":{"id":456},"permission":"admin"}))
            }
            ("GET", path) if path.starts_with("compare/") => {
                let merge = &self.git.pull.as_ref().unwrap()["merge_commit_sha"];
                Some(
                    json!({"status":if merge==&self.git.revision {"identical"} else {"ahead"},"behind_by":0,"merge_base_commit":{"sha":merge}}),
                )
            }
            ("GET", "actions/workflows/layer-mathesis-check.yml") => {
                Some(json!({"id":10,"state":"active","path":HOST}))
            }
            ("GET", "actions/workflows/paper-proof.yml") => {
                Some(json!({"id":20,"state":"active","path":NATIVE}))
            }
            ("GET", path) if path.starts_with("actions/workflows/10/runs?") => {
                let rows = [Some(self.ci_run(false)), self.post_merge_host.clone()]
                    .into_iter()
                    .flatten()
                    .filter(|row| {
                        path.contains(&format!("head_sha={}", row["head_sha"].as_str().unwrap()))
                    })
                    .collect::<Vec<_>>();
                Some(json!({"total_count":rows.len(),"workflow_runs":rows}))
            }
            ("GET", path) if path.starts_with("actions/workflows/20/runs?") => {
                let rows = [
                    self.historical_native.clone(),
                    self.native_passed.then(|| {
                        self.native_run_override
                            .clone()
                            .unwrap_or_else(|| self.ci_run(true))
                    }),
                ]
                .into_iter()
                .flatten()
                .filter(|row| path.contains(&format!("head_sha={}", s(&row["head_sha"]))))
                .collect::<Vec<_>>();
                Some(json!({"total_count":rows.len(),"workflow_runs":rows}))
            }
            ("GET", "actions/runs/11/attempts/1") => Some(self.ci_run(false)),
            ("GET", "actions/runs/12/attempts/1") => self.post_merge_host.clone().map(|mut run| {
                if let Some(branch) = &self.post_merge_attempt_branch {
                    run["head_branch"] = json!(branch);
                }
                run
            }),
            ("GET", "actions/runs/21/attempts/1") => Some(
                self.native_run_override
                    .clone()
                    .unwrap_or_else(|| self.ci_run(true)),
            ),
            ("GET", "actions/runs/22/attempts/1") => self.historical_native.clone(),
            ("GET", "actions/runs/11/attempts/1/jobs?per_page=100") => Some(self.jobs(false)),
            ("GET", "actions/runs/12/attempts/1/jobs?per_page=100") => Some(self.jobs(false)),
            ("GET", "actions/runs/21/attempts/1/jobs?per_page=100") => Some(
                self.native_jobs_override
                    .clone()
                    .unwrap_or_else(|| self.jobs(true)),
            ),
            ("GET", "actions/runs/22/attempts/1/jobs?per_page=100") => Some(self.jobs(true)),
            ("POST", "git/blobs") => {
                let bytes = unb64(s(&body.unwrap()["content"]))?;
                self.bytes.insert(blob_sha(&bytes), bytes);
                self.git.call(method, path, body, missing)?
            }
            _ => self.git.call(method, path, body, missing)?,
        };
        if lost {
            Err(Error::Uncertain("committed mutation response lost".into()))
        } else {
            Ok(value)
        }
    }
    fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
        if name == "production-state" {
            Ok(Some(json!({"private":true})))
        } else {
            assert_eq!(name, "fixture");
            Ok(Some(self.git.info.clone()))
        }
    }
    fn state(&mut self, name: &str) -> Result<State> {
        if name == "production-state" {
            let entries = self
                .ledger
                .iter()
                .map(|(path, bytes)| {
                    (
                        path.clone(),
                        json!({"type":"blob","mode":"100644","sha":blob_sha(bytes)}),
                    )
                })
                .collect();
            Ok(State {
                branch: "main".into(),
                parent: format!("{:040x}", self.ledger_revision),
                tree: "9".repeat(40),
                entries,
            })
        } else {
            assert_eq!(name, "fixture");
            let revision = &self.git.revision;
            let entries = self
                .actual_entries()
                .iter()
                .map(|(path, (mode, sha))| {
                    (path.clone(), json!({"type":"blob","mode":mode,"sha":sha}))
                })
                .collect();
            Ok(State {
                branch: "main".into(),
                parent: revision.clone(),
                tree: self.git.commits[revision].clone(),
                entries,
            })
        }
    }
    fn blob(&mut self, name: &str, entry: &Value) -> Result<Vec<u8>> {
        let hash = s(&entry["sha"]);
        if name == "production-state" {
            Ok(self
                .ledger
                .values()
                .find(|bytes| blob_sha(bytes) == hash)
                .expect("ledger blob")
                .clone())
        } else {
            assert_eq!(name, "fixture");
            Ok(self.bytes[hash].clone())
        }
    }
    fn sync(
        &mut self,
        name: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        _: &str,
        state: Option<State>,
        _: &BTreeMap<String, String>,
    ) -> Result<Value> {
        assert_eq!(name, "production-state");
        assert_eq!(
            state.unwrap().parent,
            format!("{:040x}", self.ledger_revision)
        );
        assert_eq!(
            files.keys().map(String::as_str).collect::<Vec<_>>(),
            [LEDGER]
        );
        assert!(managed(LEDGER) && !managed("jobs/original-provider.json"));
        self.ledger.extend(files.clone());
        self.ledger_revision += 1;
        Ok(json!({}))
    }
}

#[test]
fn engineering_recovers_every_committed_lost_response_and_preserves_originals() {
    let mut f = Fixture::new();
    let original_job = f.api.ledger["jobs/original-provider.json"].clone();
    let prepared = f.run("prepare").unwrap();
    assert_eq!(prepared["phase"], "prepared");
    assert!(f.api.effects.is_empty());
    f.lost("propose", "git/refs", true);
    f.lost("propose", "pulls", true);
    let proposed = f.run("propose").unwrap();
    assert_eq!(proposed["pull"], 3);
    assert_eq!(proposed["intent"], prepared["intent"]);
    assert_eq!(proposed["head"], f.api.git.head.as_ref().unwrap().as_str());
    f.api.merge();
    f.lost("complete", "rulesets", true);
    f.lost("complete", "actions/policies", true);
    let awaiting = f.run("complete").unwrap();
    assert_eq!(awaiting["phase"], "awaiting_native_ci");
    assert_eq!(
        awaiting["native_verification"]["revision"],
        f.api.git.revision
    );
    assert_eq!(f.run("complete").unwrap(), awaiting);
    assert_eq!(f.api.count("actions/workflows/20/dispatches"), 0);
    f.api.native_passed = true;
    let installed = f.run("complete").unwrap();
    assert_eq!(installed["phase"], "installed");
    assert_eq!(installed["intent"], prepared["intent"]);
    assert_eq!(installed["proof_credit"], false);
    assert_eq!(installed["completion"]["native_ci"]["run_id"], 21);
    assert_eq!(installed["admission"]["pull"]["merged_by"]["id"], 456);
    assert_eq!(installed["admission"]["pull"]["number"], 3);
    assert_eq!(f.api.ledger["jobs/original-provider.json"], original_job);
    assert_eq!(f.api.ledger.len(), 2);
    for (path, bytes) in &f.originals {
        assert_eq!(f.api.actual_entries()[path].1, blob_sha(bytes));
    }
    for (path, entry) in object(&prepared["intent"]["files"]).unwrap() {
        let actual = &f.api.bytes[&f.api.actual_entries()[path].1];
        assert_eq!(sha(actual), entry["sha256"]);
    }
    let registry = &f.api.bytes[&f.api.actual_entries()["lean/targets.json"].1];
    assert_eq!(
        serde_json::from_slice::<Value>(registry).unwrap()["targets"],
        json!({})
    );
    for path in ["git/refs", "pulls", "rulesets", "actions/policies"] {
        assert_eq!(f.api.count(path), 1, "{path}");
    }
    let effects = f.api.effects.clone();
    assert_eq!(f.run("complete").unwrap(), installed);
    assert_eq!(f.run("status").unwrap(), installed);
    assert_eq!(f.api.effects, effects);
}

#[test]
fn engineering_unknown_mutations_never_post_a_second_time() {
    for endpoint in ["git/refs", "pulls", "rulesets", "actions/policies"] {
        let mut f = Fixture::new();
        f.run("prepare").unwrap();
        let action = if matches!(endpoint, "git/refs" | "pulls") {
            "propose"
        } else {
            "complete"
        };
        if action == "complete" {
            f.run("propose").unwrap();
            f.api.merge();
        }
        f.lost(action, endpoint, false);
        let count = f.api.effects.clone();
        assert!(f.run(action).is_err(), "{endpoint}");
        assert_eq!(f.api.effects, count, "{endpoint}");
        assert_ne!(f.api.checkpoint()["phase"], "installed");
    }
}

#[test]
fn engineering_rejects_an_extra_saved_overlay_before_any_owner_write() {
    let mut f = Fixture::new();
    f.run("prepare").unwrap();
    let mut state = f.api.checkpoint();
    let unrelated = b"unrelated owner data replacement";
    state["intent"]["files"]["owner-data.txt"] =
        json!({"sha256":sha(unrelated),"base64":b64(unrelated)});
    state["key"] = json!(digest(&state["intent"]));
    f.api.ledger.insert(LEDGER.into(), packed(&state));

    let error = f.run("propose").unwrap_err();
    assert!(error
        .to_string()
        .contains("original installation overlay differs from the admitted host ownership"));
    assert!(f.api.effects.is_empty());
    assert_eq!(
        f.api.actual_entries()["owner-data.txt"].1,
        blob_sha(&f.originals["owner-data.txt"])
    );
}

#[test]
fn engineering_rejects_drift_and_skipped_checks_before_effects() {
    let mut f = Fixture::new();
    f.run("prepare").unwrap();
    f.public.archive.push(0);
    assert!(f.run("propose").is_err());
    assert!(f.api.effects.is_empty());
    f.public.archive.pop();
    f.run("propose").unwrap();
    f.api.merge();
    let before = f.api.effects.clone();
    f.api.host_passed = false;
    assert!(f.run("complete").is_err());
    assert_eq!(f.api.effects, before);
    f.api.host_passed = true;
    let original = f.api.actual_entries()[NATIVE].clone();
    let tree = f.api.git.commits[&f.api.git.revision].clone();
    f.api
        .git
        .trees
        .get_mut(&tree)
        .unwrap()
        .insert(NATIVE.into(), ("100644".into(), "a".repeat(40)));
    assert!(f.run("complete").is_err());
    assert_eq!(f.api.effects, before);
    f.api
        .git
        .trees
        .get_mut(&tree)
        .unwrap()
        .insert(NATIVE.into(), original);
    f.api.protection = Some(json!({"name":"Owner's unrelated rules","id":71}));
    assert!(f.run("complete").is_err());
    assert_eq!(f.api.effects, before);
}

#[test]
fn engineering_recovers_host_ci_at_exact_merge_when_pr_association_disappears() {
    let mut f = Fixture::new();
    let prepared = f.run("prepare").unwrap();
    f.run("propose").unwrap();
    f.api.merge();
    let pr_head = f.api.git.head.clone().unwrap();
    let merge = "7".repeat(40);
    let merged_tree = f.api.git.commits[&pr_head].clone();
    f.api.git.commits.insert(merge.clone(), merged_tree);
    f.api.git.revision = merge.clone();
    f.api.git.pull.as_mut().unwrap()["merge_commit_sha"] = json!(merge);
    f.api.host_pr_association = false;
    let before = f.api.effects.clone();
    // A successful PR run that lost its PR association is insufficient.
    assert!(f.run("complete").is_err());
    assert_eq!(f.api.effects, before);

    let correct = json!({"id":12,"run_attempt":1,"workflow_id":10,
        "head_sha":merge,"event":"push","path":HOST,"status":"completed","conclusion":"success",
        "repository":{"id":123},"head_branch":"main","pull_requests":[]});
    for (field, wrong) in [
        ("head_sha", json!(pr_head)),
        ("event", json!("pull_request")),
        ("head_branch", json!("unrelated")),
        ("workflow_id", json!(20)),
        ("path", json!(NATIVE)),
    ] {
        let mut row = correct.clone();
        row[field] = wrong;
        f.api.post_merge_host = Some(row);
        assert!(f.run("complete").is_err(), "{field}");
        assert_eq!(f.api.effects, before, "{field}");
    }
    f.api.post_merge_host = Some(correct);
    f.api.post_merge_attempt_branch = Some("unrelated".into());
    assert!(f.run("complete").is_err());
    assert_eq!(f.api.effects, before);
    f.api.post_merge_attempt_branch = None;
    f.api.host_passed = false;
    assert!(f.run("complete").is_err());
    assert_eq!(f.api.effects, before);
    f.api.host_passed = true;
    let awaiting = f.run("complete").unwrap();
    assert_eq!(awaiting["phase"], "awaiting_native_ci");
    let receipt = &awaiting["admission"]["host_ci"];
    assert_eq!(receipt["scope"], "post_merge_default_branch");
    assert_eq!(receipt["event"], "push");
    assert_eq!(receipt["revision"], merge);
    assert_eq!(receipt["run_id"], 12);
    assert_eq!(awaiting["admission"]["pull"]["head"]["sha"], pr_head);
    assert_eq!(awaiting["intent"], prepared["intent"]);
    f.api.native_passed = true;
    let installed = f.run("complete").unwrap();
    assert_eq!(installed["phase"], "installed");
    assert_eq!(
        installed["completion"]["native_ci"]["scope"],
        "native_default_branch"
    );
    assert_eq!(installed["completion"]["native_ci"]["revision"], merge);
    assert_eq!(installed["admission"]["host_ci"], *receipt);
    assert_eq!(f.api.count("rulesets"), 1);
    assert_eq!(f.api.count("actions/policies"), 1);
}
