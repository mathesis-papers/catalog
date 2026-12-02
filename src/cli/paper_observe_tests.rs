//! Actual CLI dispatch over captured anonymous HTTP. No model, proof or credit.
use super::*;
use crate::paper_pipeline::{self, Checkpoints, Rehearsal};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

struct CapturedPublic {
    base: String,
    http: Http,
}
impl crate::doi::Fetch for CapturedPublic {
    fn fetch(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
        let path = if url == format!("{}/{}", crate::github::SITE, crate::paper_targets::FEED) {
            "/paper-targets-index.json"
        } else if url == format!("{}/api/v1/formalization-requests", crate::github::APP) {
            "/api/v1/formalization-requests"
        } else {
            panic!("observation may only read the two existing public endpoints: {url}")
        };
        self.http.get(&format!("{}{path}", self.base), cap)
    }
}

struct Server {
    public: CapturedPublic,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Server {
    fn new(feed: Value, snapshot: Value) -> Self {
        let responses: Arc<Mutex<BTreeMap<String, Value>>> =
            Arc::new(Mutex::new(BTreeMap::from([
                ("/paper-targets-index.json".into(), feed),
                ("/api/v1/formalization-requests".into(), snapshot),
            ])));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let (stop, stopped) = mpsc::channel();
        let replies = responses.clone();
        let calls = requests.clone();
        let thread = std::thread::spawn(move || loop {
            if stopped.recv_timeout(Duration::from_millis(5)).is_ok() {
                break;
            }
            let (mut stream, _) = match listener.accept() {
                Ok(value) => value,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                Err(e) => panic!("{e}"),
            };
            crate::test_loopback::blocking_reader(&stream, Duration::from_secs(3)).unwrap();
            let mut header = vec![];
            let mut byte = [0; 1];
            while !header.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                header.push(byte[0]);
                assert!(header.len() < 16384);
            }
            let header = String::from_utf8(header).unwrap();
            assert!(!header.to_ascii_lowercase().contains("authorization:"));
            let line = header.lines().next().unwrap().to_owned();
            assert!(line.starts_with("GET "));
            let path = line.split_whitespace().nth(1).unwrap();
            calls.lock().unwrap().push(line.clone());
            let bytes = packed(&replies.lock().unwrap()[path]);
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len()).unwrap();
            stream.write_all(&bytes).unwrap();
        });
        Self {
            public: CapturedPublic {
                base,
                http: Http::new().unwrap(),
            },
            requests,
            stop: Some(stop),
            thread: Some(thread),
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        self.thread.take().unwrap().join().unwrap();
    }
}

fn fixture(root: &Path) -> (Value, Value, Value, BTreeMap<String, Vec<u8>>) {
    let source =
        "Synthetic original paper. Every natural number n satisfies n + 0 = n. No research credit.";
    let proposal = json!({"target":{"target_digest":"c".repeat(64),"lean":"import Mathlib\ndef wishpool_target_prop : Prop := ∀ n : Nat, n + 0 = n\n"}});
    let audit = b"\n{\"disposition\":\"supported\",\"fixture\":\"transport only\"}\n";
    let registry = json!({"environment":{"lean_toolchain":"leanprover/lean4:v4.35.0","mathlib_revision":"b".repeat(40)},"targets":{}});
    let mut run = json!({"schema":paper_pipeline::KIND,"kind":paper_pipeline::KIND,"key":"a".repeat(64),"phase":"awaiting_owner_admission",
        "identity":{"intake":{"repository":"fixture/paper","target_id":"add-zero","source":{"sha256":sha(source.as_bytes())}}},
        "registry":registry,"source_bytes":source,"proposal":proposal,"proposal_sha256":sha(&packed(&proposal)),
        "audit":{"disposition":"supported"},"audit_sha256":sha(audit),"candidate_registry":{"targets":{"add-zero":{"state":"ready"}}},
        "validation":{"state":"awaiting_pinned_elaboration_and_owner_review"},"proof_credit":false,
        "opaque_original":{"receipt":"keep me","prior_credit":"original authors"}});
    run["key"] = json!(sha(&packed(&run["identity"])));
    let row = json!({"identity":"fixture/paper/add-zero","source_blob_sha256":sha(source.as_bytes()),"source_sha256":"d".repeat(64),
        "target_sha256":"c".repeat(64),"environment":run["registry"]["environment"],"state":"ready",
        "admission":{"owner_admission":{"original_owner_pr":7}},"elaboration":{"original_run":23},
        "registry_revision":"e".repeat(40),"registry_sha256":"f".repeat(64),"harness_revision":"b".repeat(40)});
    let mut store = Rehearsal::open(&root.join("checkpoints")).unwrap();
    store.save(&run).unwrap();
    let path = format!(
        "paper-sources/{}/audit.json",
        paper_pipeline::operation_key(&run, "audit")
    );
    store
        .preserve(
            &json!({"key":paper_pipeline::operation_key(&run,"audit")}),
            &path,
            audit,
        )
        .unwrap();
    let files = BTreeMap::from([(path, audit.to_vec())]);
    (
        run,
        json!({"schema":"mathesis.paper-targets-index.v1","targets":[row]}),
        json!({"revision":3,"paper_targets":[row]}),
        files,
    )
}
fn observe(root: &Path, public: &CapturedPublic) -> Result<()> {
    paper_pipeline_cli_with_readback(
        &Args::parse(vec![
            "observe".into(),
            "--key".into(),
            s(&saved(root)["key"]).into(),
            "--workspace".into(),
            root.display().to_string(),
            "--rehearsal".into(),
        ])?,
        Some(public),
    )
}
fn saved(root: &Path) -> Value {
    Rehearsal::open(&root.join("checkpoints"))
        .unwrap()
        .jobs()
        .unwrap()
        .into_iter()
        .find(|run| run["kind"] == paper_pipeline::KIND)
        .unwrap()
}

#[test]
fn observe_cli_reads_exact_publication_and_api_without_provider_or_public_writes() {
    let temp = tempfile::tempdir().unwrap();
    let (original, feed, snapshot, files) = fixture(temp.path());
    let server = Server::new(feed, snapshot);
    observe(temp.path(), &server.public).unwrap();
    let published = saved(temp.path());
    assert_eq!(published["phase"], "published");
    assert_eq!(published["readback"]["registry_revision"], "e".repeat(40));
    assert_eq!(published["proof_credit"], false);
    for field in [
        "proposal",
        "proposal_sha256",
        "audit",
        "audit_sha256",
        "registry",
        "source_bytes",
        "opaque_original",
    ] {
        assert_eq!(published[field], original[field]);
    }
    let mut store = Rehearsal::open(&temp.path().join("checkpoints")).unwrap();
    for (path, bytes) in files {
        assert_eq!(store.bytes(&path).unwrap().unwrap(), bytes);
    }
    assert_eq!(
        store.jobs().unwrap().len(),
        2,
        "observation creates no model operation or queue"
    );
    drop(store);
    observe(temp.path(), &server.public).unwrap();
    assert_eq!(saved(temp.path())["phase"], "published");
    assert_eq!(server.requests.lock().unwrap().len(), 4);
}

#[test]
fn observe_cli_missing_or_wrong_evidence_never_retains_published() {
    for damage in [
        "missing-feed",
        "wrong-source",
        "wrong-environment",
        "ready-without-admission",
        "stale-api",
        "missing-api",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let (original, mut feed, mut snapshot, _) = fixture(temp.path());
        match damage {
            "missing-feed" => feed["targets"] = json!([]),
            "wrong-source" => feed["targets"][0]["source_blob_sha256"] = json!("0".repeat(64)),
            "wrong-environment" => {
                feed["targets"][0]["environment"]["mathlib_revision"] = json!("0".repeat(40))
            }
            "ready-without-admission" => feed["targets"][0]["admission"] = Value::Null,
            "stale-api" => snapshot["paper_targets"][0]["registry_sha256"] = json!("0".repeat(64)),
            "missing-api" => snapshot["paper_targets"] = json!([]),
            _ => unreachable!(),
        }
        let server = Server::new(feed, snapshot);
        let mut preexisting = original.clone();
        preexisting["phase"] = json!("published");
        preexisting["readback"] = json!({"old":"must be cleared on failed current read"});
        let mut store = Rehearsal::open(&temp.path().join("checkpoints")).unwrap();
        store.save(&preexisting).unwrap();
        drop(store);
        observe(temp.path(), &server.public).unwrap();
        let observed = saved(temp.path());
        assert_ne!(observed["phase"], "published", "{damage}");
        assert!(observed["readback"].is_null(), "{damage}");
        assert_eq!(observed["proof_credit"], false);
        assert_eq!(observed["proposal"], original["proposal"]);
        assert_eq!(observed["registry"], original["registry"]);
        if matches!(damage, "missing-api" | "stale-api") {
            assert!(observed["last_error"].is_object());
        }
    }
}

#[test]
fn observe_cli_rejects_unprepared_checkpoint_before_http() {
    let temp = tempfile::tempdir().unwrap();
    let (mut run, feed, snapshot, _) = fixture(temp.path());
    run["phase"] = json!("awaiting_audit");
    let mut store = Rehearsal::open(&temp.path().join("checkpoints")).unwrap();
    store.save(&run).unwrap();
    drop(store);
    let server = Server::new(feed, snapshot);
    assert!(observe(temp.path(), &server.public).is_err());
    assert!(server.requests.lock().unwrap().is_empty());
    assert_eq!(saved(temp.path()), run);
}
