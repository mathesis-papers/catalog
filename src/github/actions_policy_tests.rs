use super::*;
use std::{
    io::Write,
    net::TcpListener,
    time::{Duration, Instant},
};

#[test]
fn repository_actions_api_version_is_confined_to_the_native_policy_resource() {
    let cases = [
        (
            "GitHub",
            "GET",
            "/repos/mathesis-papers/paper/actions/policies?has_parents=true&per_page=100&page=1",
            true,
        ),
        (
            "GitHub",
            "POST",
            "/repos/mathesis-papers/paper/actions/policies",
            true,
        ),
        (
            "GitHub",
            "GET",
            "/repos/mathesis-papers/paper/actions/policies/31",
            true,
        ),
        ("GitHub", "GET", "/repos/mathesis-papers/paper", false),
        (
            "GitHub",
            "GET",
            "/repos/other/paper/actions/policies",
            false,
        ),
        (
            "GitHub",
            "GET",
            "/repos/mathesis-papers/paper/actions/policies/31/other",
            false,
        ),
        (
            "Zenodo",
            "GET",
            "/repos/mathesis-papers/paper/actions/policies",
            false,
        ),
        (
            PAPER_SOURCE,
            "GET",
            "/repos/mathesis-papers/paper/actions/policies",
            false,
        ),
    ];
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for (_, method, path, versioned) in cases {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut stream = loop {
                assert!(
                    Instant::now() < deadline,
                    "bounded policy header fixture timed out"
                );
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            crate::test_loopback::blocking_reader(&stream, Duration::from_secs(2)).unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                bytes.push(byte[0]);
                assert!(bytes.len() < 16384);
            }
            let header = String::from_utf8(bytes).unwrap();
            assert!(header.starts_with(&format!("{method} {path} HTTP/1.1")));
            let versions: Vec<_> = header
                .lines()
                .filter_map(|line| line.strip_prefix("x-github-api-version: "))
                .collect();
            assert_eq!(
                versions,
                if versioned {
                    vec!["2026-03-10"]
                } else {
                    vec![]
                },
                "{method} {path}"
            );
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
                .unwrap();
        }
    });
    let mut http = Http::new().unwrap();
    http.paper_source_fixture = Some(address.clone());
    for (service, method, path, _) in cases {
        let url = if service == PAPER_SOURCE {
            format!("https://api.github.com{path}")
        } else {
            format!("{address}{path}")
        };
        assert_eq!(
            http.request(service, method, &url, None, None, None, 1024, false)
                .unwrap(),
            Some(b"{}".to_vec())
        );
    }
    server.join().unwrap();
}
