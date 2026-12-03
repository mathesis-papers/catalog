use mathesis_catalog_control::{common::Error, github::Http};
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

const PATH: &str = "/api/v1/proxy/s/cma/api/v1/agents";
const REQUEST_ID: &str = "03e802a8-73f0-4c24-b1ed-08bcd1f94963";
const CORRELATION_ID: &str = "7c98209c-f221-4878-964d-a390164e680b";
const REQUEST: &[u8] = b"{ \"workspace_id\" : \"fixture-private-workspace\", \"initial_message\" : \"fixture-private-opaque-input\" }";

// The route reproduces production run 46575716586's original POST path. These
// synthetic responses exercise projection, not the still-unknown cause/layer
// of that incident. The one-response server also rejects automatic POST replay.
fn failed_response(service: &str, method: &str, status: u16, body: &str, headers: &str) -> Error {
    failed_response_after_attempts(service, method, status, body, headers, 1)
}

fn failed_response_after_attempts(
    service: &str,
    method: &str,
    status: u16,
    body: &str,
    headers: &str,
    attempts: usize,
) -> Error {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let expected_method = method.to_owned();
    let response = format!(
        "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n{body}",
        body.len()
    );
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        for _ in 0..attempts {
            let mut stream = loop {
                assert!(Instant::now() < deadline, "bounded HTTP fixture timed out");
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut received = Vec::new();
            while !received.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                received.push(byte[0]);
                assert!(received.len() <= 16384);
            }
            let received = String::from_utf8(received).unwrap().to_ascii_lowercase();
            assert!(received.starts_with(&format!(
                "{} {PATH}?fixture-private-query ",
                expected_method.to_ascii_lowercase()
            )));
            assert!(received.contains("authorization: bearer fixture-private-token\r\n"));
            let length: usize = received
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap_or("0")
                .parse()
                .unwrap();
            let mut request = vec![0; length];
            stream.read_exact(&mut request).unwrap();
            if expected_method == "POST" {
                assert!(received.contains("idempotency-key: fixture-private-original-key\r\n"));
                assert_eq!(request, REQUEST);
            } else {
                assert!(!received.contains("idempotency-key:"));
                assert!(request.is_empty());
            }
            stream.write_all(response.as_bytes()).unwrap();
        }
    });
    let error = Http::new()
        .unwrap()
        .request(
            service,
            method,
            &format!("http://{address}{PATH}?fixture-private-query"),
            Some("fixture-private-token"),
            (method == "POST").then_some(REQUEST),
            (method == "POST").then_some("fixture-private-original-key"),
            1024,
            false,
        )
        .unwrap_err();
    server.join().unwrap();
    let Error::Http {
        service: actual_service,
        method: actual_method,
        path,
        status: actual_status,
        diagnostic,
        ..
    } = &error
    else {
        panic!("original HTTP error must survive without transport replay");
    };
    assert_eq!(actual_service, service);
    assert_eq!(actual_method, method);
    assert_eq!(path, PATH);
    assert_eq!(*actual_status, status);
    // Added diagnostics must not echo arbitrary payloads. The legacy typed
    // code (also included in Display) may still contain any valid code string.
    assert!(!diagnostic.contains("fixture-private"));
    assert!(diagnostic.len() < 600);
    error
}

fn context(error: &Error) -> Value {
    let Error::Http { diagnostic, .. } = error else {
        panic!("expected original HTTP error");
    };
    serde_json::from_str(diagnostic.strip_prefix("; cma=").unwrap()).unwrap()
}

#[test]
fn nyxid_1003_is_schema_evidence_and_keeps_native_code_and_attempt_semantics_separate() {
    let body = json!({
        "error":"not_found", "error_code":1003,
        "message":"fixture-private-operation-policy-detail",
        "request_id":"fixture-private-approval-state",
        "session_token":"fixture-private-session-token",
        "details":{"credential":"fixture-private-token"}
    })
    .to_string();
    for method in ["GET", "POST"] {
        let error = failed_response(
            "CMA",
            method,
            404,
            &body,
            &format!(
                "X-Request-Id: {REQUEST_ID}\r\nX-Correlation-Id: {CORRELATION_ID}\r\nX-Private-Header: fixture-private-header\r\n"
            ),
        );
        assert!(matches!(
            &error,
            Error::Http { service, method: actual, status: 404, code: None, field: None, .. }
                if service == "CMA" && actual == method
        ));
        assert_eq!(
            context(&error),
            json!({"response_schema":"nyxid_error", "error":"not_found", "error_code":1003,
                "x-request-id":REQUEST_ID, "x-correlation-id":CORRELATION_ID})
        );
    }
}

#[test]
fn exact_parent_refusal_is_reported_without_changing_native_error_or_replay_semantics() {
    let message = "Sandbox was not created through NyxID";
    for method in ["GET", "POST"] {
        let body = json!({"error":"not_found", "error_code":1003,
            "message":message, "request_id":"fixture-private-approval",
            "details":{"workspace":"fixture-private-workspace"}})
        .to_string();
        let error = failed_response("CMA", method, 404, &body, "");
        assert_eq!(
            context(&error),
            json!({"response_schema":"nyxid_error",
            "error":"not_found", "error_code":1003,
            "reported_reason":"sandbox_not_created_through_nyxid"})
        );
        assert!(matches!(
            &error,
            Error::Http {
                status: 404,
                code: None,
                field: None,
                ..
            }
        ));
    }
    for (status, category, code, body_message) in [
        (
            404,
            "not_found",
            1003,
            format!("{message}: fixture-private-parent"),
        ),
        (404, "not_found", 1003, format!(" {message}")),
        (404, "not_found", 1003, message.to_lowercase()),
        (403, "forbidden", 1002, message.into()),
        (500, "not_found", 1003, message.into()),
    ] {
        let body = json!({"error":category,"error_code":code,"message":body_message}).to_string();
        let error = failed_response("CMA", "POST", status, &body, "");
        assert!(context(&error).get("reported_reason").is_none());
    }
}

#[test]
fn native_cma_codes_and_name_validation_still_reach_the_existing_consumer() {
    for (status, code, field, detail) in [
        (
            422,
            "invalid_request",
            Some("name"),
            "name must contain 1-80 non-control bytes; fixture-private-input",
        ),
        (
            401,
            "not_authenticated",
            None,
            "fixture-private-auth-detail",
        ),
        (404, "not_found", None, "fixture-private-path"),
        (403, "permission_denied", None, "fixture-private-policy"),
        (
            503,
            "temporarily_unavailable",
            None,
            "fixture-private-availability",
        ),
        (
            503,
            "agent_owner_unavailable",
            None,
            "fixture-private-owner",
        ),
        (409, "Future_Code-9", None, "fixture-private-future-detail"),
    ] {
        let body = json!({"type":format!("https://spec.chrono-ai.fun/cma/1.0/problems/{}",code.replace('_',"-")),
            "status":status, "title":"fixture-private-title", "detail":detail, "code":code}).to_string();
        let error = failed_response("CMA", "POST", status, &body, "");
        assert!(matches!(
            &error,
            Error::Http { status: actual, code: Some(actual_code), field: actual_field, .. }
                if *actual == status && actual_code == code && actual_field.as_deref() == field
        ));
        assert_eq!(context(&error), json!({"response_schema":"cma_problem"}));
    }
    // Older native responses need no new RFC fields to preserve the typed code.
    let error = failed_response(
        "CMA",
        "POST",
        401,
        r#"{"code":"not_authenticated","detail":"fixture-private-auth-detail"}"#,
        "",
    );
    assert!(matches!(&error, Error::Http { code: Some(code), .. } if code == "not_authenticated"));
    assert_eq!(context(&error), json!({"response_schema":"unclassified"}));
}

#[test]
fn valid_future_cma_codes_keep_the_legacy_projection_without_becoming_diagnostic_fields() {
    for code in [
        "A".to_owned(),
        "0".to_owned(),
        "_".to_owned(),
        "-".to_owned(),
        "Future_Code-9".to_owned(),
        "aZ09_-".repeat(16) + "Ab9_",
        "sk_fixture-private-secret".to_owned(),
    ] {
        let body = json!({"code":code, "detail":"fixture-private-detail"}).to_string();
        let error = failed_response("CMA", "POST", 409, &body, "");
        assert!(matches!(
            &error,
            Error::Http { code: Some(actual), field: None, .. } if actual == &code
        ));
        assert_eq!(context(&error), json!({"response_schema":"unclassified"}));
        assert!(error.to_string().contains(&code));
    }
    // A valid code takes the same typed path even in a mixed schema, without
    // attributing the failure to either service from conflicting body fields.
    let body = json!({"code":"future_conflict", "error":"not_found", "error_code":1003,
        "message":"fixture-private-message"})
    .to_string();
    let error = failed_response("CMA", "POST", 404, &body, "");
    assert!(matches!(&error, Error::Http { code: Some(code), .. } if code == "future_conflict"));
    assert_eq!(context(&error), json!({"response_schema":"unclassified"}));
}

#[test]
fn invalid_or_overlength_cma_codes_still_have_no_typed_projection() {
    for code in [
        json!(""),
        json!("a".repeat(101)),
        json!("has space"),
        json!("has/slash"),
        json!("has.dot"),
        json!("non_ascii_é"),
        json!("has\nnewline"),
        json!("has\rreturn"),
        json!("trailing_newline\n"),
        Value::Null,
        json!(1003),
        json!(true),
        json!(["not_found"]),
        json!({"code":"not_found"}),
    ] {
        let body = json!({"code":code, "detail":"fixture-private-detail"}).to_string();
        let error = failed_response("CMA", "POST", 422, &body, "");
        assert!(matches!(
            &error,
            Error::Http {
                code: None,
                field: None,
                ..
            }
        ));
        assert_eq!(context(&error), json!({"response_schema":"unclassified"}));
    }
}

#[test]
fn unavailable_cma_get_retries_but_post_keeps_one_original_attempt() {
    let body = r#"{"code":"agent_owner_unavailable","detail":"fixture-private-owner"}"#;
    for (method, attempts) in [("GET", 3), ("POST", 1)] {
        let error = failed_response_after_attempts("CMA", method, 503, body, "", attempts);
        assert!(matches!(
            &error,
            Error::Http { code: Some(code), field: None, .. } if code == "agent_owner_unavailable"
        ));
        assert_eq!(context(&error), json!({"response_schema":"unclassified"}));
    }
}

#[test]
fn malformed_and_intermediary_bodies_do_not_gain_a_schema_or_copy_payloads_into_diagnostics() {
    let large = "fixture-private".repeat(3000);
    for (body, expected_code) in [
        ("<html>fixture-private-intermediary-404</html>".to_owned(), None),
        ("{\"error\":\"not_found\",".to_owned(), None),
        (json!([{"error":"not_found","error_code":1003,"message":"fixture-private"}]).to_string(), None),
        (json!({"detail":large}).to_string(), None),
        (json!({"error":"sk_fixture-private-secret","error_code":1003,"message":"fixture-private"}).to_string(), None),
        (json!({"error":"not_found","error_code":1002,"message":"fixture-private"}).to_string(), None),
        (json!({"error":"not_found","error_code":"1003","message":"fixture-private"}).to_string(), None),
        (json!({"error":"not_found","error_code":1003.0,"message":"fixture-private"}).to_string(), None),
        (json!({"error":"not_found","error_code":-1003,"message":"fixture-private"}).to_string(), None),
        (json!({"error":"not_found","error_code":4294967296_u64,"message":"fixture-private"}).to_string(), None),
        (json!({"error":"not_found","error_code":1003}).to_string(), None),
        (json!({"error":{"code":"not_found"},"error_code":1003,"message":"fixture-private"}).to_string(), None),
        (json!({"code":"not_found","status":404,"type":"https://fixture-private.invalid/not-found","title":"fixture-private","detail":"fixture-private"}).to_string(), Some("not_found")),
        (json!({"code":"not_found","status":401,"type":"https://spec.chrono-ai.fun/cma/1.0/problems/not-found","title":"fixture-private","detail":"fixture-private"}).to_string(), Some("not_found")),
    ] {
        let error = failed_response("CMA", "POST", 404, &body, "");
        assert_eq!(context(&error), json!({"response_schema":"unclassified"}));
        assert!(matches!(&error, Error::Http { code, .. } if code.as_deref() == expected_code));
    }
}

#[test]
fn correlation_requires_one_actual_strict_uuid_and_never_uses_body_approval_ids() {
    let body = r#"{"error":"not_found","error_code":1003,"message":"fixture-private","request_id":"03e802a8-73f0-4c24-b1ed-08bcd1f94963"}"#;
    for headers in [
        String::new(),
        "X-Request-Id: sk_fixture-private-secret\r\nX-Correlation-Id: fixture-private\r\n".into(),
        format!("X-Request-Id: {}\r\n", "fixture-private".repeat(100)),
        "X-Request-Id: 00000000-0000-0000-0000-000000000000\r\n".into(),
        "X-Correlation-Id: 03e802a8-73f0-4c24-71ed-08bcd1f94963\r\n".into(),
        format!("X-Request-Id: {REQUEST_ID}\r\nX-Request-Id: {CORRELATION_ID}\r\n"),
        format!("X-Correlation-Id: {REQUEST_ID}, {CORRELATION_ID}\r\n"),
    ] {
        let error = failed_response("CMA", "POST", 404, body, &headers);
        assert_eq!(
            context(&error),
            json!({"response_schema":"nyxid_error","error":"not_found","error_code":1003})
        );
    }
}

#[test]
fn github_error_projection_is_unchanged_by_nyxid_shaped_fields_and_correlation_headers() {
    let error = failed_response(
        "GitHub", "POST", 404,
        r#"{"code":"invalid","error":"not_found","error_code":1003,"message":"fixture-private"}"#,
        &format!("X-Request-Id: {REQUEST_ID}\r\nX-Correlation-Id: {CORRELATION_ID}\r\nX-GitHub-Request-Id: A123:BC45:678D\r\n"),
    );
    let Error::Http {
        code, diagnostic, ..
    } = error
    else {
        panic!("expected HTTP error");
    };
    assert_eq!(code.as_deref(), Some("invalid"));
    let context: Value =
        serde_json::from_str(diagnostic.strip_prefix("; github=").unwrap()).unwrap();
    assert_eq!(context["x-github-request-id"], "A123:BC45:678D");
    for field in [
        "response_schema",
        "error",
        "error_code",
        "x-request-id",
        "x-correlation-id",
    ] {
        assert!(context.get(field).is_none());
    }
}
