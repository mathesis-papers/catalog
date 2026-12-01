use mathesis_catalog_control::{
    common::*,
    curation,
    provider::{self, Cma, Provider},
};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpListener,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

#[path = "support/loopback.rs"]
mod loopback;

#[test]
fn configured_transport_is_pinned_in_both_new_operation_kinds_without_changing_identity() {
    let envelope = json!({"schema":"mathesis.paper-production-envelope.v1","do_not_rereview":true,"publication_authorized":false,"identity":{"paper":{"id":"example","version":1,"repository":"mathesis-papers/example"},"template_commit":"a".repeat(40),"allow_request_registration":false}});
    let record: Value =
        serde_json::from_str(include_str!("fixtures/request-78/canonical-request.json")).unwrap();
    let mut direct = Vec::new();
    let mut proxy = Vec::new();
    for (origin, outputs) in [
        (provider::ORIGIN, &mut direct),
        (provider::LEGACY, &mut proxy),
    ] {
        let cma = Cma::configured("fixture-only".into(), origin).unwrap();
        outputs.push(
            provider::intent(
                &envelope,
                &"b".repeat(40),
                &"c".repeat(40),
                "wks_original",
                "collection",
                None,
                cma.new_operation_origin(),
            )
            .unwrap(),
        );
        for stage in ["proposal", "audit"] {
            outputs.push(
                curation::intent(
                    &record,
                    &"c".repeat(40),
                    "wks_original",
                    stage,
                    None,
                    cma.new_operation_origin(),
                )
                .unwrap(),
            );
        }
        assert!(outputs.iter().all(|state| state["cma_origin"] == origin));
    }
    for (direct, proxy) in direct.iter().zip(&proxy) {
        for field in [
            "key",
            "identity",
            "request",
            "request_serialized",
            "idempotency_key",
        ] {
            assert_eq!(direct[field], proxy[field], "origin changed {field}");
        }
    }
    assert_eq!(
        Cma::new("fixture-only".into())
            .unwrap()
            .new_operation_origin(),
        provider::ORIGIN
    );
    for origin in [
        "",
        "https://cma.nyxid.ai.evil.invalid",
        "https://fixture-private@cma.nyxid.ai",
        "https://cma.nyxid.ai?fixture-private",
        "https://api.nyxid.ai/api/v1/proxy/s/other",
        "http://localhost/other",
    ] {
        let error = Cma::configured("fixture-private".into(), origin)
            .err()
            .unwrap();
        assert!(!error.to_string().contains("fixture-private"));
    }
}

#[test]
fn changed_default_never_moves_a_saved_or_uncertain_operation_to_another_auth_path() {
    struct Replay {
        selected: &'static str,
        expected: &'static str,
        body: Vec<u8>,
        creates: usize,
    }
    impl Provider for Replay {
        fn new_operation_origin(&self) -> &str {
            self.selected
        }
        fn call(
            &mut self,
            origin: &str,
            method: &str,
            path: &str,
            body: Option<&[u8]>,
            key: Option<&str>,
            _: bool,
        ) -> Result<Option<Value>> {
            assert_eq!(origin, self.expected);
            if method == "POST" {
                assert_eq!(path, "/api/v1/agents");
                assert_eq!(body.unwrap(), self.body);
                assert_eq!(key, Some("original-opaque-key"));
                self.creates += 1;
                if self.creates == 1 {
                    return Err(Error::Uncertain("lost fixture response".into()));
                }
                return Ok(Some(json!({"id":"original-operation"})));
            }
            Ok(Some(if path.starts_with("/api/v1/workspaces/") {
                json!({"sandbox_id":"original-sandbox","status":"ready"})
            } else if path.starts_with("/api/v1/sandboxes/") {
                json!({"status":"active"})
            } else {
                json!({"status":"pending"})
            }))
        }
    }
    for saved_origin in [None, Some(provider::ORIGIN), Some(provider::LEGACY)] {
        let mut state = json!({"schema":"mathesis.cma-content.v1","key":"a".repeat(64),"phase":"intent","idempotency_key":"original-opaque-key","request":{"workspace_id":"original-workspace","initial_message":"unchanged saved input"},"credit":{"original":"retained"},"provider_receipt":{"original":"retained"}});
        if let Some(origin) = saved_origin {
            state["cma_origin"] = json!(origin);
        }
        state["request_serialized"] = json!("{ \"workspace_id\": \"original-workspace\", \"initial_message\": \"unchanged saved input\" }");
        let original = state.clone();
        let expected = saved_origin.unwrap_or(provider::LEGACY);
        let mut provider = Replay {
            selected: if expected == provider::ORIGIN {
                provider::LEGACY
            } else {
                provider::ORIGIN
            },
            expected,
            body: provider::request_bytes(&state).unwrap(),
            creates: 0,
        };
        assert!(provider::reconcile(&mut provider, &mut state, &mut |_| Ok(()), None).is_err());
        provider::reconcile(&mut provider, &mut state, &mut |_| Ok(()), None).unwrap();
        for field in [
            "key",
            "cma_origin",
            "request",
            "request_serialized",
            "idempotency_key",
            "credit",
            "provider_receipt",
        ] {
            assert_eq!(state[field], original[field], "replay changed {field}");
        }
        assert_eq!(state["lifecycle_id"], "original-operation");
        assert_eq!(provider.creates, 2);
    }
}

#[test]
fn native_probe_uses_configured_auth_without_publisher_access_and_preserves_401() {
    for refused in [false, true] {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("production.json"),
            &json!({"lanes":["collection"],"execution_mode":"shared"}),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let responses = if refused {
                vec![(
                    "/api/v1/workspaces/wks_original",
                    "401 Unauthorized",
                    r#"{"code":"not_authenticated","detail":"fixture-private-provider-body"}"#,
                )]
            } else {
                vec![
                    (
                        "/api/v1/workspaces/wks_original",
                        "200 OK",
                        r#"{"sandbox_id":"sbx_original","status":"ready"}"#,
                    ),
                    (
                        "/api/v1/sandboxes/sbx_original",
                        "200 OK",
                        r#"{"status":"active"}"#,
                    ),
                ]
            };
            for (path, status, body) in responses {
                let mut stream = loop {
                    assert!(Instant::now() < deadline, "bounded fixture timed out");
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5))
                        }
                        Err(e) => panic!("{e}"),
                    }
                };
                loopback::blocking_reader(&stream, Duration::from_secs(2)).unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                    assert!(headers.len() < 16384);
                }
                let headers = String::from_utf8(headers).unwrap().to_ascii_lowercase();
                assert!(headers.starts_with(&format!("get {path} ")));
                assert_eq!(
                    headers
                        .lines()
                        .filter(|h| h.starts_with("authorization:"))
                        .collect::<Vec<_>>(),
                    ["authorization: bearer fixture-private"]
                );
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let origin = format!("http://{address}");
        let mut child = Command::new(env!("CARGO_BIN_EXE_mathesis-catalog-control"))
            .args(["hosted-materials", "probe", "--root"])
            .arg(root.path())
            .arg("--workspace")
            .arg(root.path().join("probe"))
            .env("CMA_TOKEN", "fixture-private")
            .env("CMA_ORIGIN", &origin)
            .env("CMA_COLLECTION_WORKSPACE", "wks_original")
            .env_remove("PUBLISHER_TOKEN")
            .env_remove("CMA_EXTERNAL_WORKSPACE")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if child
            .wait_timeout(Duration::from_secs(10))
            .unwrap()
            .is_none()
        {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native probe exceeded bounded fixture deadline");
        }
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(!stderr.contains("fixture-private"));
        assert_eq!(output.status.success(), !refused, "{stderr}");
        if refused {
            assert!(stderr.contains("401"));
            assert!(stderr.contains("not_authenticated"));
        } else {
            let receipt: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(receipt, json!({"state":"setup_ready", "cma_origin":origin}));
        }
        server.join().unwrap();
    }
}
