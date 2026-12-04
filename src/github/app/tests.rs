use super::*;
use crate::github::Github;
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};

// Public test-only RSA material, never an installation credential.
const KEY: &str = include_str!("../../../tests/fixtures/github-app-test-key.pem");
const PKCS1_KEY: &str = include_str!("../../../tests/fixtures/github-app-test-key-pkcs1.pem");
const START: i64 = 1_795_996_800;
const BLOB: &str = "/repos/mathesis-papers/mathesis-papers.github.io/git/blobs";

struct Exchange {
    method: &'static str,
    path: &'static str,
    token: &'static str,
    body: Value,
    status: u16,
    response: Value,
}
fn fixture(exchanges: Vec<Exchange>, issues: bool) -> (Github, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        for x in exchanges {
            let deadline = Instant::now() + Duration::from_secs(8);
            let mut stream = loop {
                assert!(
                    Instant::now() < deadline,
                    "bounded credential fixture timed out"
                );
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2))
                    }
                    Err(e) => panic!("{e}"),
                }
            };
            crate::test_loopback::blocking_reader(&stream, Duration::from_secs(2)).unwrap();
            let mut header = Vec::new();
            while !header.ends_with(b"\r\n\r\n") {
                let mut b = [0];
                stream.read_exact(&mut b).unwrap();
                header.push(b[0]);
                assert!(header.len() < 16384);
            }
            let header = String::from_utf8(header).unwrap();
            assert!(header.starts_with(&format!("{} {} HTTP/1.1", x.method, x.path)));
            let auth = header
                .lines()
                .find_map(|h| h.strip_prefix("authorization: Bearer "))
                .unwrap();
            if x.token == "jwt" {
                let parts: Vec<_> = auth.split('.').collect();
                assert_eq!(parts.len(), 3);
                let header: Value =
                    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
                assert_eq!(header["alg"], "RS256");
                let claims: Value =
                    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
                assert_eq!(claims["iss"], "123");
                assert_eq!(
                    claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
                    600
                );
                let key = Installation::new("123", "456", KEY, issues).unwrap();
                ring::signature::UnparsedPublicKey::new(
                    &ring::signature::RSA_PKCS1_2048_8192_SHA256,
                    key.key.public().as_ref(),
                )
                .verify(
                    format!("{}.{}", parts[0], parts[1]).as_bytes(),
                    &URL_SAFE_NO_PAD.decode(parts[2]).unwrap(),
                )
                .unwrap();
            } else {
                assert_eq!(auth, x.token);
            }
            let length = header
                .lines()
                .find_map(|h| h.strip_prefix("content-length: "))
                .map(|n| n.parse::<usize>().unwrap())
                .unwrap_or(0);
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                x.body
            );
            if x.status == 0 {
                continue;
            } // disconnect after receiving the write
            let response = x.response.to_string();
            write!(
                stream,
                "HTTP/1.1 {} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                x.status,
                response.len(),
                response
            )
            .unwrap();
        }
        // Any unexpected retry gets an immediate connection failure.
    });
    let mut github = Github::new("unused-seed-secret".into(), &base).unwrap();
    github.app = Some(Installation::new("123", "456", KEY, issues).unwrap());
    (github, server)
}
fn mint(issues: bool, token: &'static str, expires: i64) -> Exchange {
    let mut permissions = json!({"administration":"write","contents":"write","pull_requests":"write","pages":"write","workflows":"write"});
    if issues {
        permissions["issues"] = json!("write");
    }
    Exchange {
        method: "POST",
        path: "/app/installations/456/access_tokens",
        token: "jwt",
        body: json!({"permissions":permissions}),
        status: 201,
        response: json!({"token":token,"expires_at":chrono::DateTime::from_timestamp(expires,0).unwrap().to_rfc3339()}),
    }
}
fn blob(token: &'static str, status: u16) -> Exchange {
    Exchange {
        method: "POST",
        path: BLOB,
        token,
        body: json!({"content":"original-bytes","encoding":"base64"}),
        status,
        response: if status == 201 {
            json!({"sha":"original-receipt"})
        } else {
            json!({"message":"Bad credentials","private":"renewed-secret"})
        },
    }
}
fn write_blob(github: &mut Github, time: i64) -> Result<Option<Value>> {
    github.call_at(
        "POST",
        BLOB,
        Some(&json!({"content":"original-bytes","encoding":"base64"})),
        false,
        time,
    )
}

#[test]
fn new_paper_bypass_actor_requires_a_signed_provider_app_identity() {
    use crate::github::Api;
    let response = |id: Value| Exchange {
        method: "GET",
        path: "/app",
        token: "jwt",
        body: Value::Null,
        status: 200,
        response: json!({"id":id,"slug":"publisher-fixture"}),
    };
    let (mut github, server) = fixture(vec![response(json!(123))], false);
    assert_eq!(github.publisher_app_actor().unwrap(), 123);
    server.join().unwrap();
    for id in [json!(999), Value::Null, json!("123")] {
        let (mut github, server) = fixture(vec![response(id)], false);
        assert!(github.publisher_app_actor().is_err());
        server.join().unwrap();
    }
    let mut static_client =
        Github::new("static-test-credential".into(), "http://127.0.0.1:1").unwrap();
    assert!(static_client
        .publisher_app_actor()
        .unwrap_err()
        .to_string()
        .contains("App credentials"));
}

#[test]
fn long_projection_renews_at_boundary_and_finishes_website_after_85_minutes() {
    for issues in [true, false] {
        let (mut github, server) = fixture(
            vec![
                mint(issues, "first-secret", START + 3600),
                blob("first-secret", 201),
                blob("first-secret", 201),
                mint(issues, "renewed-secret", START + 6900),
                blob("renewed-secret", 201),
                blob("renewed-secret", 201),
            ],
            issues,
        );
        for time in [START, START + 3299, START + 3300, START + 5100] {
            assert_eq!(
                write_blob(&mut github, time).unwrap().unwrap()["sha"],
                "original-receipt"
            );
        }
        server.join().unwrap();
    }
}

#[test]
fn renewal_failure_stops_before_write_and_keeps_original_auth_error_secret_free() {
    let mut failed = mint(false, "unused", START + 7200);
    failed.status = 401;
    failed.response = json!({"message":"Bad credentials","private":"renewed-secret"});
    let (mut github, server) = fixture(
        vec![
            mint(false, "first-secret", START + 3600),
            blob("first-secret", 201),
            failed,
        ],
        false,
    );
    let receipt = write_blob(&mut github, START).unwrap().unwrap();
    let error = write_blob(&mut github, START + 3600).unwrap_err();
    assert!(matches!(error, Error::Http { status: 401, .. }));
    assert!(error
        .to_string()
        .contains("/app/installations/456/access_tokens"));
    assert!(!error.to_string().contains("renewed-secret"));
    assert_eq!(receipt["sha"], "original-receipt");
    server.join().unwrap();
}

#[test]
fn write_401_or_disconnect_is_never_refreshed_and_replayed() {
    for status in [401, 0] {
        let (mut github, server) = fixture(
            vec![
                mint(true, "renewed-secret", START + 3600),
                blob("renewed-secret", status),
            ],
            true,
        );
        let error = write_blob(&mut github, START).unwrap_err();
        if status == 401 {
            assert!(matches!(error, Error::Http { status: 401, .. }));
        } else {
            assert!(matches!(error, Error::Uncertain(_)));
        }
        assert!(!error.to_string().contains("renewed-secret"));
        server.join().unwrap();
    }
}

#[test]
fn malformed_or_nearly_expired_mint_is_not_used_for_writes() {
    for response in [
        json!({"token":"private-secret","expires_at":"invalid"}),
        json!({"token":"private-secret","expires_at":chrono::DateTime::from_timestamp(START+REFRESH_MARGIN,0).unwrap().to_rfc3339()}),
        json!({"token":"private-secret\n","expires_at":"invalid"}),
    ] {
        let mut exchange = mint(false, "unused", START + 3600);
        exchange.response = response;
        let (mut github, server) = fixture(vec![exchange], false);
        let error = write_blob(&mut github, START).unwrap_err();
        assert!(matches!(error, Error::Invalid(_)));
        assert!(!error.to_string().contains("private-secret"));
        assert!(github.app.as_ref().unwrap().cached.is_none());
        server.join().unwrap();
    }
}

#[test]
fn both_github_pem_formats_work_and_bad_keys_do_not_leak() {
    for pem in [KEY, PKCS1_KEY] {
        assert!(Installation::new("123", "456", pem, false).is_ok());
    }
    let error = Installation::new("123", "456", "private-secret", false)
        .err()
        .unwrap();
    assert_eq!(error.to_string(), "invalid publisher App private key");
}

fn source_mint(token: &'static str, expires: i64) -> Exchange {
    let mut exchange = mint(false, token, expires);
    exchange.body = json!({"permissions":{"contents":"read"}});
    exchange
}
fn source_reader(github: &Github) -> Http {
    let mut reader = github
        .http
        .with_paper_source_token(Some("expired-stage-seed".into()))
        .unwrap();
    reader.paper_source_app = Some(std::sync::Arc::new(std::sync::Mutex::new(
        Installation::source("123", "456", KEY).unwrap(),
    )));
    reader
}

#[test]
fn source_staging_and_apply_renew_the_same_read_only_installation_after_an_hour() {
    let (github, server) = fixture(
        vec![
            source_mint("source-first", START + 3600),
            source_mint("source-renewed", START + 6900),
        ],
        false,
    );
    let stage = source_reader(&github);
    let apply = stage.paper_source_reader().unwrap();
    for (time, token) in [
        (START, "source-first"),
        (START + 3299, "source-first"),
        (START + 3300, "source-renewed"),
        (START + 5100, "source-renewed"),
    ] {
        let caller = if time < START + 3300 { &stage } else { &apply };
        assert_eq!(
            caller
                .paper_source_credential_at(&github.base, time)
                .unwrap()
                .as_deref(),
            Some(token)
        );
    }
    assert_eq!(github.token, "unused-seed-secret");
    server.join().unwrap();
}

#[test]
fn source_renewal_expired_rejected_and_malformed_responses_never_use_seed_or_publisher_credentials()
{
    for response in [
        json!({"token":"private-source","expires_at":chrono::DateTime::from_timestamp(START-1,0).unwrap().to_rfc3339()}),
        json!({"token":"private-source","expires_at":"unknown"}),
        json!({"message":"Bad credentials","private":"private-source"}),
    ] {
        let mut exchange = source_mint("unused", START + 3600);
        exchange.status = if response["message"].is_string() {
            401
        } else {
            201
        };
        exchange.response = response;
        let (github, server) = fixture(vec![exchange], false);
        let reader = source_reader(&github);
        let error = reader
            .paper_source_credential_at(&github.base, START)
            .unwrap_err();
        assert!(!error.to_string().contains("private-source"));
        assert!(reader
            .paper_source_app
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .cached
            .is_none());
        server.join().unwrap();
    }
    assert!(Http::new()
        .unwrap()
        .required_paper_source_credential()
        .is_err());
}

#[test]
fn source_configuration_is_optional_only_when_absent_or_empty_for_dry_run() {
    assert!(Installation::source_values(std::array::from_fn(|_| Err(
        std::env::VarError::NotPresent
    )))
    .unwrap()
    .is_none());
    assert!(
        Installation::source_values(std::array::from_fn(|_| Ok(String::new())))
            .unwrap()
            .is_none()
    );
    for values in [
        [
            Ok("123".into()),
            Err(std::env::VarError::NotPresent),
            Ok(KEY.into()),
        ],
        [Ok("123".into()), Ok(String::new()), Ok(KEY.into())],
        [
            Ok("123".into()),
            Ok("456".into()),
            Ok("private-source".into()),
        ],
    ] {
        let error = Installation::source_values(values).err().unwrap();
        assert!(!error.to_string().contains("private-source"));
    }
    assert_eq!(
        Installation::source_values([Ok("123".into()), Ok("456".into()), Ok(KEY.into())])
            .unwrap()
            .unwrap()
            .permissions,
        json!({"contents":"read"})
    );
}

#[test]
#[cfg(unix)]
fn fixture_reader_blocks_for_split_input_after_nonblocking_accept() {
    use std::{net::TcpStream, os::fd::AsRawFd};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut stream = accept_fixture_peer(&listener);
    let inherited_flags = unsafe { libc::fcntl(stream.as_raw_fd(), libc::F_GETFL) };
    assert!(inherited_flags >= 0);
    // Exercise inherited O_NONBLOCK even on hosts whose accept clears it.
    stream.set_nonblocking(true).unwrap();
    crate::test_loopback::blocking_reader(&stream, Duration::from_secs(2)).unwrap();
    let flags = unsafe { libc::fcntl(stream.as_raw_fd(), libc::F_GETFL) };
    assert!(flags >= 0);
    assert_eq!(
        flags & libc::O_NONBLOCK,
        0,
        "accepted socket inherited O_NONBLOCK={}",
        inherited_flags & libc::O_NONBLOCK != 0
    );
    assert_eq!(stream.read_timeout().unwrap(), Some(Duration::from_secs(2)));
    let (send_body, body_ready) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        client
            .write_all(b"POST /fixture HTTP/1.1\r\nContent-Length: 4\r\n\r\n")
            .unwrap();
        body_ready.recv_timeout(Duration::from_secs(2)).unwrap();
        client.write_all(b"body").unwrap();
    });
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        header.push(byte[0]);
        assert!(header.len() < 16384);
    }
    assert_eq!(
        header,
        b"POST /fixture HTTP/1.1\r\nContent-Length: 4\r\n\r\n"
    );
    send_body.send(()).unwrap();
    let mut body = [0; 4];
    stream.read_exact(&mut body).unwrap();
    assert_eq!(&body, b"body");
    writer.join().unwrap();
}

#[test]
fn fixture_reader_stalled_peer_still_fails_with_a_read_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let _client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut stream = accept_fixture_peer(&listener);
    crate::test_loopback::blocking_reader(&stream, Duration::from_millis(30)).unwrap();
    assert_eq!(
        stream.read_timeout().unwrap(),
        Some(Duration::from_millis(30))
    );
    let error = stream.read_exact(&mut [0]).unwrap_err();
    assert!(matches!(
        error.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    ));
}

fn accept_fixture_peer(listener: &TcpListener) -> std::net::TcpStream {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        assert!(
            Instant::now() < deadline,
            "bounded socket fixture timed out"
        );
        match listener.accept() {
            Ok((stream, _)) => return stream,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(error) => panic!("{error}"),
        }
    }
}

#[test]
fn core_profiles_are_repository_bound_and_renew_without_paper_or_stale_token_fallback() {
    let ids: Vec<_> = super::super::routing::CORES.iter().map(|r| r.id).collect();
    let publisher = Installation::core("123", "456", KEY, "publisher").unwrap();
    assert_eq!(
        publisher.permissions,
        json!({"contents":"write","pull_requests":"read"})
    );
    assert_eq!(publisher.repository_ids, Some(ids));
    assert!(Installation::core("123", "456", KEY, "all").is_err());
    let source = Installation::core_source("123", "456", KEY).unwrap();
    assert_eq!(source.permissions, json!({"contents":"read"}));
    assert_eq!(source.repository_ids.as_ref().unwrap().len(), 4);
    assert!(!source.repository_ids.unwrap().contains(&1464303124));
    let mint_core = |token: &'static str, expires, status| Exchange {
        method: "POST",
        path: "/app/installations/456/access_tokens",
        token: "jwt",
        body: json!({"permissions":{"contents":"write"},"repository_ids":[1464303124]}),
        status,
        response: json!({"token":token,"expires_at":chrono::DateTime::from_timestamp(expires,0).unwrap().to_rfc3339()}),
    };
    let write_core = |token| Exchange {
        method: "POST",
        path: "/repositories/1464303124/git/blobs",
        token,
        body: json!({"content":"original-bytes","encoding":"base64"}),
        status: 201,
        response: json!({"sha":"core-original"}),
    };
    let identity = Exchange {
        method: "GET",
        path: "/repositories/1464303124",
        token: "core-first",
        body: Value::Null,
        status: 200,
        response: json!({"id":1464303124u64,"full_name":"the-omega-institute/mathesis-production-state","private":true,"archived":false}),
    };
    let (mut github, server) = fixture(
        vec![
            mint_core("core-first", START + 1000, 201),
            identity,
            write_core("core-first"),
            mint_core("core-second", START + 2000, 201),
            write_core("core-second"),
            mint_core("not-an-admitted-token", START + 3000, 401),
        ],
        false,
    );
    github.core_routing = true;
    github.core_token = Some("must-not-fallback".into());
    github.core_app = Some(Installation::core("123", "456", KEY, "state").unwrap());
    let body = json!({"content":"original-bytes","encoding":"base64"});
    for time in [START, START + 800] {
        github
            .call_at(
                "POST",
                "/repos/mathesis-papers/production-state/git/blobs",
                Some(&body),
                false,
                time,
            )
            .unwrap();
    }
    assert!(github
        .call_at(
            "POST",
            "/repos/mathesis-papers/production-state/git/blobs",
            Some(&body),
            false,
            START + 1900
        )
        .is_err());
    server.join().unwrap();
}

#[test]
fn core_publisher_mint_keeps_pull_requests_read_only() {
    let ids: Vec<_> = super::super::routing::CORES.iter().map(|r| r.id).collect();
    let expected =
        json!({"permissions":{"contents":"write","pull_requests":"read"},"repository_ids":ids});
    let (github, server) = fixture(
        vec![Exchange {
            method: "POST",
            path: "/app/installations/456/access_tokens",
            token: "jwt",
            body: expected,
            status: 201,
            response: json!({"token":"core-read-prs","expires_at":chrono::DateTime::from_timestamp(START+1000,0).unwrap().to_rfc3339()}),
        }],
        false,
    );
    let mut core = Installation::core("123", "456", KEY, "publisher").unwrap();
    assert_eq!(
        core.token(&github.http, &github.base, START).unwrap(),
        "core-read-prs"
    );
    // Neither an ordinary publisher profile nor an invented permission profile
    // may silently promote this core capability to PR creation.
    assert!(Installation::core("123", "456", KEY, "publisher-write-prs").is_err());
    server.join().unwrap();
}

#[test]
fn material_scope_renews_catalog_and_state_writes_through_numeric_routes() {
    let payload = json!({"content":"fixed","encoding":"base64"});
    let mint = |token: &'static str, expires| Exchange {
        method: "POST",
        path: "/app/installations/456/access_tokens",
        token: "jwt",
        body: json!({"permissions":{"contents":"write"},"repository_ids":[1455219990,1464303124]}),
        status: 201,
        response: json!({"token":token,"expires_at":chrono::DateTime::from_timestamp(expires,0).unwrap().to_rfc3339()}),
    };
    let (mut github, server) = fixture(
        vec![
            mint("material-first", START + 1000),
            Exchange {
                method: "GET",
                path: "/repositories/1455219990",
                token: "material-first",
                body: Value::Null,
                status: 200,
                response: json!({"id":1455219990u64,"full_name":"the-omega-institute/mathesis-catalog","private":false,"archived":false}),
            },
            Exchange {
                method: "POST",
                path: "/repositories/1455219990/git/blobs",
                token: "material-first",
                body: payload.clone(),
                status: 201,
                response: json!({"sha":"catalog-reservation"}),
            },
            mint("material-renewed", START + 2000),
            Exchange {
                method: "GET",
                path: "/repositories/1464303124",
                token: "material-renewed",
                body: Value::Null,
                status: 200,
                response: json!({"id":1464303124u64,"full_name":"the-omega-institute/mathesis-production-state","private":true,"archived":false}),
            },
            Exchange {
                method: "POST",
                path: "/repositories/1464303124/git/blobs",
                token: "material-renewed",
                body: payload.clone(),
                status: 201,
                response: json!({"sha":"original-state"}),
            },
        ],
        false,
    );
    github.core_routing = true;
    github.core_token = Some("must-not-fallback".into());
    github.core_app = Some(Installation::core("123", "456", KEY, "material").unwrap());
    for (path, time, expected) in [
        (
            "/repos/mathesis-papers/catalog/git/blobs",
            START,
            "catalog-reservation",
        ),
        (
            "/repositories/1464303124/git/blobs",
            START + 800,
            "original-state",
        ),
    ] {
        let result = github
            .call_at("POST", path, Some(&payload), false, time)
            .unwrap()
            .unwrap();
        assert_eq!(result["sha"], expected);
    }
    server.join().unwrap();
}
