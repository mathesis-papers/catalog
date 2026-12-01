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
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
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
