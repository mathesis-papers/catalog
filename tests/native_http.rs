use mathesis_catalog_control::{
    common::{sha, Error},
    github::{Api, Github, Http},
};

#[test]
fn public_get_retries_http_500_with_the_existing_bounded_attempts() {
    for (service, method, statuses) in [
        ("public", "GET", vec![500, 200]),
        ("public", "GET", vec![500, 500, 500]),
        ("public", "POST", vec![500]),
        ("GitHub", "GET", vec![500]),
        ("CMA", "GET", vec![500]),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let expected = *statuses.last().unwrap();
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(12);
            for status in statuses {
                let mut stream = loop {
                    assert!(Instant::now() < deadline, "bounded HTTP fixture timed out");
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(e) => panic!("{e}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                    assert!(headers.len() <= 16384);
                }
                let headers = String::from_utf8(headers).unwrap();
                assert!(headers.starts_with(&format!("{method} /frozen-source?version=2 ")));
                if service == "public" {
                    assert!(!headers.to_ascii_lowercase().contains("authorization:"));
                }
                let body = if status == 200 {
                    "exact archive bytes"
                } else {
                    "retryable fixture error"
                };
                write!(stream, "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let http = Http::new().unwrap();
        let result = http.request(
            service,
            method,
            &format!("http://{address}/frozen-source?version=2"),
            if service == "public" {
                None
            } else {
                Some("fixture-token")
            },
            None,
            None,
            1024,
            false,
        );
        if expected == 200 {
            assert_eq!(result.unwrap().unwrap(), b"exact archive bytes");
        } else {
            assert!(matches!(
                result.unwrap_err(),
                Error::Http { status: 500, .. }
            ));
        }
        server.join().unwrap();
    }
}
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

#[test]
fn service_media_types_keep_public_reads_unauthenticated_and_bounded() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        for (accept, auth, body) in [
            ("application/vnd.github+json", Some("github-fixture"), "{}"),
            ("application/json", None, "{}"),
            ("application/json", Some("cma-fixture"), "{}"),
            ("application/json", None, "oversized"),
        ] {
            let mut stream = loop {
                assert!(Instant::now() < deadline, "bounded HTTP fixture timed out");
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("{e}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                headers.push(byte[0]);
                assert!(headers.len() <= 16384);
            }
            let headers = String::from_utf8(headers).unwrap().to_ascii_lowercase();
            assert!(headers.lines().any(|h| h == format!("accept: {accept}")));
            let authorization = headers.lines().find(|h| h.starts_with("authorization:"));
            assert_eq!(
                authorization.map(str::to_owned),
                auth.map(|t| format!("authorization: bearer {t}"))
            );
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });
    let base = format!("http://{address}");
    let mut github = Github::new("github-fixture".into(), &base).unwrap();
    assert!(github
        .call("GET", "/repos/fixture", None, false)
        .unwrap()
        .is_some());
    assert!(github
        .http
        .json(&format!("{base}/public-registry"), 16)
        .unwrap()
        .is_object());
    github
        .http
        .request(
            "CMA",
            "GET",
            &format!("{base}/api/read"),
            Some("cma-fixture"),
            None,
            None,
            16,
            false,
        )
        .unwrap();
    assert!(
        matches!(github.http.get(&format!("{base}/oversized-registry"), 4), Err(Error::Invalid(message)) if message == "HTTP response exceeds limit")
    );
    server.join().unwrap();
}

// The request is reconstructed from the actual failed production stage and
// unchanged parent, with every staged file checked against its original seal.
// GitHub accepted it through OAuth as an unreferenced tree (201); these error
// responses test diagnostics, not a claimed cause of the installation's 422.
#[test]
fn actual_tree_request_keeps_safe_422_evidence_without_retry_or_private_echo() {
    use serde_json::{json, Value};
    let request = include_bytes!("fixtures/publication-tree-request.json");
    assert_eq!(
        sha(request),
        "2305fefa15faa18cfb4bef7665746f93d028a137b220a2065e95d1a510db8322"
    );
    for message in [
        "Validation Failed",
        "Update is not a fast forward",
        "You have exceeded a secondary rate limit. Please wait a few minutes before you try again.",
        "private-filename-and-fixture-credential",
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut errors = vec![
            json!({"resource":"Tree","field":"sha","code":"invalid", "message":"private-filename-and-fixture-credential"});
            6
        ];
        errors[1] = json!({"resource":"private-filename-and-fixture-credential", "field":"private-filename-and-fixture-credential", "code":"private-filename-and-fixture-credential"});
        let response = json!({
            "message":message,
            "code":"private-filename-and-fixture-credential",
            "errors":errors,
            "documentation_url":"https://private-filename-and-fixture-credential.invalid"
        })
        .to_string();
        let expected_response_sha = sha(response.as_bytes());
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                assert!(Instant::now() < deadline, "bounded HTTP fixture timed out");
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("{e}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                headers.push(byte[0]);
                assert!(headers.len() <= 16384);
            }
            let headers = String::from_utf8(headers).unwrap().to_ascii_lowercase();
            assert!(
                headers.starts_with("post /repos/mathesis-papers/palindromic-density/git/trees ")
            );
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            assert_eq!(body, request);
            write!(stream, "HTTP/1.1 422 Unprocessable Entity\r\nContent-Length: {}\r\nConnection: close\r\nX-GitHub-Request-Id: A123:BC45:678D\r\nRetry-After: 60\r\nX-RateLimit-Remaining: 1200\r\nX-RateLimit-Reset: 1795987767\r\nX-RateLimit-Limit: 5000\r\nX-Private-Header: private-filename-and-fixture-credential\r\n\r\n{response}",response.len()).unwrap();
            // Dropping the listener makes any retry fail; the caller must return
            // this original 422, even when the response mentions a rate limit.
        });
        let mut github = Github::new(
            "private-filename-and-fixture-credential".into(),
            &format!("http://{address}"),
        )
        .unwrap();
        let error = github
            .call(
                "POST",
                "/repos/mathesis-papers/palindromic-density/git/trees",
                Some(&serde_json::from_slice::<Value>(request).unwrap()),
                false,
            )
            .unwrap_err();
        assert!(matches!(error, Error::Http { status: 422, .. }));
        let text = error.to_string();
        assert!(!text.contains("private-filename-and-fixture-credential"));
        let context: Value = serde_json::from_str(text.split_once("; github=").unwrap().1).unwrap();
        assert_eq!(context["request_sha256"], sha(request));
        assert_eq!(context["request_bytes"], request.len());
        assert_eq!(context["response_prefix_sha256"], expected_response_sha);
        assert_eq!(context["x-github-request-id"], "A123:BC45:678D");
        assert_eq!(context["retry-after"], "60");
        assert_eq!(context["x-ratelimit-remaining"], "1200");
        assert_eq!(context["errors"][0]["resource"], "Tree");
        assert_eq!(context["errors"][0]["field"], "sha");
        assert_eq!(context["errors"][0]["code"], "invalid");
        assert_eq!(context["error_count"], 6);
        assert_eq!(context["errors"].as_array().unwrap().len(), 4);
        if message.starts_with("private-") {
            assert!(context["message"].is_null());
            assert_eq!(context["message_sha256"], sha(message.as_bytes()));
        } else {
            assert_eq!(context["message"], message);
        }
        assert!(text.len() < 2000);
        server.join().unwrap();
    }
}

#[test]
fn empty_blob_500_repeats_wire_bytes_and_checks_oid_before_tree() {
    use mathesis_catalog_control::{common::blob_sha, github::State};
    use std::collections::BTreeMap;

    const CONTENT: &[u8] = b"sealed bytes";
    const PREFIX: &str = "/repos/mathesis-papers/fixture/git";
    const REQUEST: &[u8] = br#"{"content": "c2VhbGVkIGJ5dGVz", "encoding": "base64"}"#;
    fn receipt(oid: &str) -> String {
        serde_json::json!({"sha":oid}).to_string()
    }

    let oid = blob_sha(CONTENT);
    for valid in [true, false] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let received_oid = if valid { oid.clone() } else { "f".repeat(40) };
        let server = std::thread::spawn(move || {
            let mut responses = vec![
                ("POST", "blobs", 500, String::new()),
                ("POST", "blobs", 201, receipt(&received_oid)),
            ];
            if valid {
                responses.extend([
                    ("POST", "trees", 201, receipt(&"c".repeat(40))),
                    ("POST", "commits", 201, receipt(&"d".repeat(40))),
                    ("PATCH", "refs/heads/main", 200, "{}".into()),
                ]);
            }
            let deadline = Instant::now() + Duration::from_secs(10);
            for (method, path, status, response) in responses {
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
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                    assert!(headers.len() <= 16384);
                }
                let headers = String::from_utf8(headers).unwrap();
                assert!(headers.starts_with(&format!("{method} {PREFIX}/{path} ")));
                let length = headers
                    .to_ascii_lowercase()
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                if path == "blobs" {
                    assert_eq!(body, REQUEST);
                }
                write!(
                    stream,
                    "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .unwrap();
            }
        });
        let mut github = Github::new("fixture-token".into(), &format!("http://{address}")).unwrap();
        let result = github.sync(
            "fixture",
            &BTreeMap::from([("paper.json".into(), CONTENT.to_vec())]),
            &|_| true,
            "fixture",
            Some(State {
                branch: "main".into(),
                parent: "a".repeat(40),
                tree: "b".repeat(40),
                entries: BTreeMap::new(),
            }),
            &BTreeMap::new(),
        );
        if valid {
            assert_eq!(result.unwrap()["after"], "d".repeat(40));
        } else {
            assert!(matches!(
                result,
                Err(Error::Invalid(message))
                    if message == "GitHub did not confirm the exact uploaded Git blob"
            ));
        }
        server.join().unwrap();
    }
}
