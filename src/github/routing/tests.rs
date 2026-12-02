use super::*;
use crate::github::{Api, Github, Http, PAPER_SOURCE};
use serde_json::json;
use std::{
    io::{Read, Write},
    net::TcpListener,
    time::{Duration, Instant},
};
struct Exchange {
    method: &'static str,
    path: &'static str,
    token: &'static str,
    body: Value,
    response: Value,
}
fn server(exchanges: Vec<Exchange>) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let thread = std::thread::spawn(move || {
        for x in exchanges {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut stream = loop {
                assert!(Instant::now() < deadline, "core routing fixture timed out");
                match listener.accept() {
                    Ok((s, _)) => break s,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2))
                    }
                    Err(e) => panic!("{e}"),
                }
            };
            crate::test_loopback::blocking_reader(&stream, Duration::from_secs(2)).unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\r\n\r\n") {
                let mut b = [0];
                stream.read_exact(&mut b).unwrap();
                bytes.push(b[0]);
                assert!(bytes.len() < 16384);
            }
            let header = String::from_utf8(bytes).unwrap();
            assert!(
                header.starts_with(&format!("{} {} HTTP/1.1", x.method, x.path)),
                "{header}"
            );
            let auth = header
                .lines()
                .find_map(|l| l.strip_prefix("authorization: Bearer "))
                .unwrap_or("");
            assert_eq!(auth, x.token);
            let length = header
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .map(|l| l.parse::<usize>().unwrap())
                .unwrap_or(0);
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
                x.body
            );
            let response = x.response.to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        }
    });
    (address, thread)
}
fn identity(index: usize) -> Exchange {
    let core = &CORES[index];
    Exchange {
        method: "GET",
        path: match index {
            0 => "/repositories/1455219990",
            1 => "/repositories/1475848738",
            2 => "/repositories/1456642364",
            3 => "/repositories/1455220077",
            4 => "/repositories/1464303124",
            _ => unreachable!(),
        },
        token: "core-fixture",
        body: Value::Null,
        response: json!({"id":core.id,"full_name":core.current,"private":core.private,"archived":false}),
    }
}
fn github(base: &str) -> Github {
    let mut g = Github::new("paper-fixture".into(), base).unwrap();
    g.core_token = Some("core-fixture".into());
    g.core_routing = true;
    g
}
#[test]
fn only_five_exact_repository_boundaries_move_and_paper_navigation_stays() {
    for core in &CORES {
        assert!(same_navigation(core.old, core.current));
        assert!(!same_navigation(core.old, "foreign/copied-history"));
        let old = format!("/repos/{}/git/blobs/abc", core.old);
        let new = format!("/repos/{}/git/blobs/abc", core.current);
        assert_eq!(
            api_route("GET", &old, None).unwrap().unwrap().path,
            format!("/repositories/{}/git/blobs/abc", core.id)
        );
        assert_eq!(
            api_route("GET", &new, None).unwrap().unwrap().core.id,
            core.id
        );
        assert!(
            api_route("GET", &format!("/repos/{}-foreign", core.old), None)
                .unwrap()
                .is_none()
        );
    }
    for repository in [
        "mathesis-papers/.github",
        "mathesis-papers/mathesis-papers.github.io",
        "mathesis-papers/10.5281-zenodo.1-paper",
        "another/catalog",
    ] {
        assert_eq!(navigation(repository), repository);
        assert!(
            api_route("GET", &format!("/repos/{repository}/git/trees/head"), None)
                .unwrap()
                .is_none()
        );
    }
    let route=api_route("GET","/repos/mathesis-papers/contribute/pulls?state=all&head=mathesis-papers:curation%2Foriginal",None).unwrap().unwrap();
    assert!(route
        .path
        .contains("head=the-omega-institute%3Acuration%2Foriginal"));
    assert!(api_route(
        "POST",
        "/repos/mathesis-papers/paper-template/generate",
        Some(&json!({"owner":"foreign"}))
    )
    .is_err());
}
#[test]
fn core_and_paper_writes_select_distinct_credentials_and_template_uses_destination_owner() {
    let payload = json!({"content":"fixed","encoding":"base64"});
    let generate = json!({"owner":"mathesis-papers","name":"new-paper"});
    let (base, thread) = server(vec![
        identity(0),
        Exchange {
            method: "POST",
            path: "/repositories/1455219990/git/blobs",
            token: "core-fixture",
            body: payload.clone(),
            response: json!({"sha":"core-receipt"}),
        },
        Exchange {
            method: "POST",
            path: "/repos/mathesis-papers/ordinary-paper/git/blobs",
            token: "paper-fixture",
            body: payload.clone(),
            response: json!({"sha":"paper-receipt"}),
        },
        Exchange {
            method: "POST",
            path: "/repos/mathesis-papers/.github/git/blobs",
            token: "paper-fixture",
            body: payload.clone(),
            response: json!({"sha":"profile-receipt"}),
        },
        identity(3),
        Exchange {
            method: "POST",
            path: "/repos/the-omega-institute/mathesis-paper-template/generate",
            token: "paper-fixture",
            body: generate.clone(),
            response: json!({"id":44}),
        },
    ]);
    let mut g = github(&base);
    g.call(
        "POST",
        "/repos/mathesis-papers/catalog/git/blobs",
        Some(&payload),
        false,
    )
    .unwrap();
    g.call(
        "POST",
        "/repos/mathesis-papers/ordinary-paper/git/blobs",
        Some(&payload),
        false,
    )
    .unwrap();
    g.call(
        "POST",
        "/repos/mathesis-papers/.github/git/blobs",
        Some(&payload),
        false,
    )
    .unwrap();
    g.call(
        "POST",
        "/repos/mathesis-papers/paper-template/generate",
        Some(&generate),
        false,
    )
    .unwrap();
    thread.join().unwrap();
}
#[test]
fn missing_core_identity_mismatch_and_private_visibility_fail_before_mutation() {
    let mut g = Github::new("paper-fixture".into(), "http://127.0.0.1:1").unwrap();
    g.core_routing = true;
    assert!(g
        .call(
            "POST",
            "/repos/mathesis-papers/production-state/git/blobs",
            Some(&json!({})),
            false
        )
        .unwrap_err()
        .to_string()
        .contains("separate core publisher"));
    for field in ["id", "private", "full_name", "archived"] {
        let mut exchange = identity(4);
        exchange.response[field] = match field {
            "id" => json!(999),
            "private" => json!(false),
            "archived" => json!(true),
            _ => json!("foreign/replacement"),
        };
        let (base, thread) = server(vec![exchange]);
        let mut g = github(&base);
        assert!(g
            .call(
                "POST",
                "/repos/mathesis-papers/production-state/git/blobs",
                Some(&json!({})),
                false
            )
            .is_err());
        thread.join().unwrap();
    }
    let mut g = github("http://127.0.0.1:1");
    g.token.clear();
    assert!(g
        .call("GET", "/repos/mathesis-papers/ordinary-paper", None, false)
        .unwrap_err()
        .to_string()
        .contains("paper publisher credential"));
}
#[test]
fn public_navigation_preserves_revision_suffix_and_refuses_private_source_fetches() {
    let old="https://raw.githubusercontent.com/mathesis-papers/catalog/0123456789012345678901234567890123456789/skills/mathesis-paper-production/SKILL.md";
    assert_eq!(
        public_url(old).unwrap(),
        old.replace(
            "mathesis-papers/catalog",
            "the-omega-institute/mathesis-catalog"
        )
    );
    assert_eq!(
        public_url("https://codeload.github.com/mathesis-papers/paper-template/tar.gz/revision")
            .unwrap(),
        "https://codeload.github.com/the-omega-institute/mathesis-paper-template/tar.gz/revision"
    );
    let paper = "https://raw.githubusercontent.com/mathesis-papers/ordinary-paper/pin/source.tex";
    assert_eq!(public_url(paper).unwrap(), paper);
    for repository in [
        "mathesis-papers/production-state",
        "the-omega-institute/mathesis-production-state",
    ] {
        for prefix in [
            "https://api.github.com/repos",
            "https://raw.githubusercontent.com",
            "https://codeload.github.com",
        ] {
            assert!(public_url(&format!("{prefix}/{repository}/main/job.json")).is_err());
        }
    }
}
#[test]
fn source_fact_reader_does_not_send_paper_credentials_to_core_repositories() {
    let (base, thread) = server(vec![
        Exchange {
            method: "GET",
            path: "/repositories/1475848738/actions/runs/42",
            token: "core-read",
            body: Value::Null,
            response: json!({"id":42}),
        },
        Exchange {
            method: "GET",
            path: "/repos/mathesis-papers/ordinary-paper/contents",
            token: "paper-read",
            body: Value::Null,
            response: json!([]),
        },
    ]);
    let mut http = Http::new()
        .unwrap()
        .with_paper_source_token(Some("paper-read".into()))
        .unwrap();
    http.core_source_token = Some("core-read".into());
    http.paper_source_fixture = Some(base);
    http.get(
        "https://api.github.com/repos/mathesis-papers/contribute/actions/runs/42",
        1024,
    )
    .unwrap();
    http.request(
        PAPER_SOURCE,
        "GET",
        "https://api.github.com/repos/mathesis-papers/ordinary-paper/contents",
        None,
        None,
        None,
        1024,
        false,
    )
    .unwrap();
    thread.join().unwrap();
    // A missing core reader remains anonymous; the paper credential must never
    // be repurposed merely because the core repository is public.
    let (base, thread) = server(vec![Exchange {
        method: "GET",
        path: "/repositories/1475848738/contents",
        token: "",
        body: Value::Null,
        response: json!([]),
    }]);
    let mut paper_only = Http::new()
        .unwrap()
        .with_paper_source_token(Some("paper-read".into()))
        .unwrap();
    paper_only.paper_source_fixture = Some(base);
    paper_only
        .get(
            "https://api.github.com/repos/mathesis-papers/contribute/contents",
            1024,
        )
        .unwrap();
    thread.join().unwrap();
}
