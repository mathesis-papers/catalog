//! Actual paper fact caller -> scoped Http -> request headers/status handling.
//! The loopback interception is compiled only in tests, after origin validation.
use super::*;
use crate::github::PAPER_SOURCE;
use std::{io::Write, net::TcpListener, time::Instant};

#[test]
fn fact_caller_authentication_is_scoped_and_fails_closed() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let server = std::thread::spawn(move || {
        for (auth, status, body, location) in [
            (
                true,
                200,
                r#"{"permission":"admin","user":{"id":123,"login":"owner"}}"#,
                "",
            ),
            (false, 401, r#"{"message":"Requires authentication"}"#, ""),
            (true, 401, r#"{"message":"Bad credentials"}"#, ""),
            (true, 302, "", "/redirect-must-not-be-followed"),
            (false, 200, "{}", ""),
        ] {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                assert!(Instant::now() < deadline, "bounded fact fixture timed out");
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5))
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut headers = Vec::new();
            while !headers.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                headers.push(byte[0]);
                assert!(headers.len() < 16384);
            }
            let headers = String::from_utf8(headers).unwrap().to_ascii_lowercase();
            assert!(!headers.contains("redirect-must-not-be-followed"));
            assert_eq!(
                headers.contains("authorization: bearer test-only\r\n"),
                auth
            );
            if status != 200 || auth {
                assert!(
                    headers.starts_with("get /repos/fixture/paper/collaborators/owner/permission ")
                );
                assert!(headers.contains("accept: application/vnd.github+json\r\n"));
            } else {
                assert!(headers.starts_with("get /public "));
                assert!(!headers.contains("authorization:"));
            }
            let redirect = if location.is_empty() {
                String::new()
            } else {
                format!("Location: {location}\r\n")
            };
            write!(stream, "HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\n{redirect}Connection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    let public = Http::new().unwrap();
    let mut reader = public
        .with_paper_source_token(Some("test-only".into()))
        .unwrap();
    reader.paper_source_fixture = Some(base.clone());
    let path = "collaborators/owner/permission";
    assert_eq!(
        api(&reader, "fixture/paper", path).unwrap()["permission"],
        "admin"
    );
    let mut anonymous = public.clone();
    anonymous.paper_source_fixture = Some(base.clone());
    assert!(matches!(
        api(&anonymous, "fixture/paper", path),
        Err(Error::Http { status: 401, .. })
    ));
    assert!(matches!(
        api(&reader, "fixture/paper", path),
        Err(Error::Http { status: 401, .. })
    ));
    assert!(matches!(
        api(&reader, "fixture/paper", path),
        Err(Error::Http { status: 302, .. })
    ));
    assert_eq!(
        reader.json(&format!("{base}/public"), 100).unwrap(),
        json!({})
    );
    server.join().unwrap();

    for url in [
        "https://public.example/facts",
        "https://raw.githubusercontent.com/fixture/paper/HEAD/source.md",
        "http://api.github.com/repos/fixture/paper",
        "https://api.github.com.evil.example/facts",
        "https://api.github.com@public.example/facts",
        "https://api.github.com:444/repos/fixture/paper",
        "https://api.github.com/repos/fixture/paper#fragment",
    ] {
        assert!(matches!(
            reader.paper_source_json(url, 100),
            Err(Error::Invalid(_))
        ));
    }
    for method in ["POST", "PUT", "PATCH", "DELETE", "HEAD", "get"] {
        assert!(matches!(
            reader.request(
                PAPER_SOURCE,
                method,
                "https://api.github.com/repos/fixture/paper",
                None,
                None,
                None,
                100,
                false
            ),
            Err(Error::Invalid(_))
        ));
    }
    for invalid in ["", "bad\r\nheader", "bad token", "bad\tvalue", "nonascii-é"] {
        let error = public
            .with_paper_source_token(Some(invalid.into()))
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "invalid paper source credential");
    }
}
