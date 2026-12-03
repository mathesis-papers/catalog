use super::*;
use crate::{doi::Fetch, github::State};

const SELECTED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct Git {
    files: BTreeMap<String, Vec<u8>>,
    reads: usize,
    writes: usize,
}
impl Git {
    fn new(selected: Value) -> Self {
        Self {
            files: BTreeMap::from([
                (format!("jobs/{SELECTED}.json"), packed(&selected)),
                (format!("jobs/{OTHER}.json"), packed(&job(OTHER, "intent"))),
            ]),
            reads: 0,
            writes: 0,
        }
    }
}
impl Api for Git {
    fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
        panic!("only original ledger transport is available")
    }
    fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
        assert_eq!(name, "production-state");
        Ok(Some(json!({"private":true})))
    }
    fn state(&mut self, name: &str) -> Result<State> {
        assert_eq!(name, "production-state");
        self.reads += 1;
        Ok(State {
            branch: "main".into(),
            parent: "c".repeat(40),
            tree: "d".repeat(40),
            entries: self
                .files
                .iter()
                .map(|(p, b)| {
                    (
                        p.clone(),
                        json!({"sha":blob_sha(b),"mode":"100644","type":"blob"}),
                    )
                })
                .collect(),
        })
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        Ok(self
            .files
            .values()
            .find(|bytes| entry["sha"] == blob_sha(bytes))
            .unwrap()
            .clone())
    }
    fn sync(
        &mut self,
        name: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        _: &str,
        _: Option<State>,
        _: &BTreeMap<String, String>,
    ) -> Result<Value> {
        assert_eq!(name, "production-state");
        assert_eq!(files.len(), 1);
        assert!(files.contains_key(&format!("jobs/{SELECTED}.json")));
        assert!(files.keys().all(|path| managed(path)));
        self.files.extend(files.clone());
        self.writes += 1;
        Ok(json!({}))
    }
}
struct NoPublic;
impl Fetch for NoPublic {
    fn fetch(&self, _: &str, _: usize) -> Result<Vec<u8>> {
        panic!("no new/public source read")
    }
}
#[derive(Default)]
struct SelectedProvider {
    calls: usize,
}
impl Provider for SelectedProvider {
    fn facts(&mut self, _: &str, workspace: &str) -> Result<String> {
        assert_eq!(workspace, "selected-workspace");
        Ok("selected-sandbox".into())
    }
    fn call(
        &mut self,
        _: &str,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
        key: Option<&str>,
        _: bool,
    ) -> Result<Option<Value>> {
        self.calls += 1;
        match (method, path) {
            ("POST", "/api/v1/agents") => {
                let request: Value = serde_json::from_slice(body.unwrap()).unwrap();
                assert_eq!(request["name"], SELECTED);
                assert_eq!(key, Some(SELECTED));
                Ok(Some(json!({"id":"selected-lifecycle"})))
            }
            ("GET", "/api/v1/agent-lifecycle/selected-lifecycle") => {
                Ok(Some(json!({"status":"pending"})))
            }
            _ => panic!("nonselected provider observation/effect: {method} {path}"),
        }
    }
}
fn job(key: &str, phase: &str) -> Value {
    json!({"schema":"mathesis.cma-content.v1","key":key,"phase":phase,"cleanup_complete":true,
        "identity":{"paper":{"id":key,"version":1,"repository":format!("mathesis-papers/{key}")}},
        "request":{"name":key,"workspace_id":"selected-workspace"},"idempotency_key":key})
}
fn run(
    root: &Path,
    git: &mut Git,
    provider: &mut SelectedProvider,
    key: &str,
    saved_only: bool,
) -> Result<Value> {
    let mut ledger = Ledger::new(git, "production-state")?;
    reconcile_selected_with_readback(
        root,
        root,
        &json!({"authoring_concurrency":1,"toolchain_image":"fixture-renderer"}),
        &mut ledger,
        provider,
        &BTreeMap::new(),
        None,
        &NoPublic,
        saved_only,
        Some(key),
    )
}
#[test]
fn selected_terminal_recovery_preserves_other_jobs_and_global_capacity() {
    for phase in ["published", "needs_attention"] {
        let root = tempfile::tempdir().unwrap();
        write(&root.path().join("works.json"), &json!({"works":[]})).unwrap();
        let mut git = Git::new(job(SELECTED, phase));
        let before = git.files.clone();
        let mut provider = SelectedProvider::default();
        let result = run(root.path(), &mut git, &mut provider, SELECTED, true).unwrap();
        assert_eq!(result["selected_key"], SELECTED);
        assert_eq!(result["state"], "waiting_for_original_job");
        assert_eq!(result["admission_mode"], "saved_only");
        assert_eq!(result["phases"][phase], 1);
        assert_eq!(git.files, before);
        assert_eq!(git.writes, 0);
        assert_eq!(provider.calls, 0);
    }
}
#[test]
fn original_selected_intent_resumes_only_its_original_request() {
    let root = tempfile::tempdir().unwrap();
    write(&root.path().join("works.json"), &json!({"works":[]})).unwrap();
    let mut git = Git::new(job(SELECTED, "intent"));
    let other = git.files[&format!("jobs/{OTHER}.json")].clone();
    let mut provider = SelectedProvider::default();
    let result = run(root.path(), &mut git, &mut provider, SELECTED, true).unwrap();
    assert_eq!(result["phases"]["provisioning"], 1);
    assert_eq!(provider.calls, 2);
    assert_eq!(git.files[&format!("jobs/{OTHER}.json")], other);
    let selected: Value =
        serde_json::from_slice(&git.files[&format!("jobs/{SELECTED}.json")]).unwrap();
    assert_eq!(selected["idempotency_key"], SELECTED);
    assert_eq!(selected["lifecycle_id"], "selected-lifecycle");
}
#[test]
fn invalid_unknown_foreign_and_unbounded_selection_have_zero_effects() {
    let root = tempfile::tempdir().unwrap();
    for (key, saved_only, foreign) in [
        ("../unsafe", true, false),
        (SELECTED, false, false),
        (
            "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            true,
            false,
        ),
        (SELECTED, true, true),
    ] {
        let mut selected = job(SELECTED, "intent");
        if foreign {
            selected["kind"] = json!("mathesis.paper-preparation.v1");
        }
        let mut git = Git::new(selected);
        let before = git.files.clone();
        let mut provider = SelectedProvider::default();
        assert!(run(root.path(), &mut git, &mut provider, key, saved_only).is_err());
        assert_eq!(git.files, before);
        assert_eq!(git.writes, 0);
        assert_eq!(provider.calls, 0);
    }
}
#[test]
fn another_ready_job_is_refused_before_any_ledger_or_provider_observation() {
    let root = tempfile::tempdir().unwrap();
    write(
        &root.path().join("ready.json"),
        &json!({"key":OTHER,"run":"keep-original"}),
    )
    .unwrap();
    let original = fs::read(root.path().join("ready.json")).unwrap();
    let mut git = Git::new(job(SELECTED, "intent"));
    let mut provider = SelectedProvider::default();
    assert!(run(root.path(), &mut git, &mut provider, SELECTED, true)
        .unwrap_err()
        .to_string()
        .contains("another material job"));
    assert_eq!(fs::read(root.path().join("ready.json")).unwrap(), original);
    assert_eq!(git.reads, 0);
    assert_eq!(git.writes, 0);
    assert_eq!(provider.calls, 0);
}

#[test]
fn duplicate_identity_and_a_checkpoint_under_the_wrong_path_cannot_select_work() {
    for duplicate in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let mut git = Git::new(job(SELECTED, "intent"));
        git.files.insert(
            format!("jobs/{OTHER}.json"),
            packed(&job(SELECTED, "intent")),
        );
        if !duplicate {
            git.files.remove(&format!("jobs/{SELECTED}.json"));
        }
        let original = git.files.clone();
        let mut provider = SelectedProvider::default();
        let error = run(root.path(), &mut git, &mut provider, SELECTED, true)
            .unwrap_err()
            .to_string();
        assert!(error.contains(if duplicate {
            "ambiguous"
        } else {
            "path changed"
        }));
        assert_eq!(git.files, original);
        assert_eq!(git.writes, 0);
        assert_eq!(provider.calls, 0);
    }
}
