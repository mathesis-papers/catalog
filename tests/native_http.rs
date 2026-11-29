use mathesis_catalog_control::{
    common::Error,
    github::{Api, Github},
};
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
