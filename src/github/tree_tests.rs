use super::*;
use std::{cell::RefCell, collections::VecDeque};

const REPO: &str = "fixture";
const PATH: &str = "/repos/mathesis-papers/fixture/git/trees";
const BLOB_PATH: &str = "/repos/mathesis-papers/fixture/git/blobs";
const CONTENT: &[u8] = b"staged immutable bytes";

fn unavailable(sha: String) -> Error {
    Error::GitTreeBlobUnavailable {
        path: PATH.into(),
        sha,
        diagnostic: String::new(),
    }
}

fn http(status: u16, method: &str) -> Error {
    http_at(status, method, PATH)
}

fn http_at(status: u16, method: &str, path: &str) -> Error {
    Error::Http {
        service: "GitHub".into(),
        method: method.into(),
        path: path.into(),
        status,
        code: None,
        field: None,
        diagnostic: String::new(),
    }
}

struct Git {
    request: Value,
    trees: VecDeque<Result<Value>>,
    blobs: VecDeque<Result<Vec<u8>>>,
    reads: usize,
    posts: usize,
    waits: Vec<Duration>,
}

impl Git {
    fn new(trees: Vec<Result<Value>>, blobs: Vec<Result<Vec<u8>>>) -> Self {
        Self {
            request: json!({"base_tree":"a".repeat(40),"tree":[{"path":"paper.json","mode":"100644","type":"blob","sha":blob_sha(CONTENT)}]}),
            trees: trees.into(),
            blobs: blobs.into(),
            reads: 0,
            posts: 0,
            waits: vec![],
        }
    }

    fn create(&mut self) -> Result<Value> {
        let request = self.request.clone();
        let waits = RefCell::new(vec![]);
        let result = create_tree(
            self,
            REPO,
            &request,
            &BTreeMap::from([(blob_sha(CONTENT), (CONTENT.len(), sha(CONTENT)))]),
            |delay| waits.borrow_mut().push(delay),
        );
        self.waits = waits.into_inner();
        result
    }
}

impl Api for Git {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        _: bool,
    ) -> Result<Option<Value>> {
        assert_eq!((method, path), ("POST", PATH));
        assert_eq!(
            legacy_json(body.unwrap(), false, true),
            legacy_json(&self.request, false, true)
        );
        self.posts += 1;
        self.trees.pop_front().unwrap().map(Some)
    }

    fn blob(&mut self, repo: &str, entry: &Value) -> Result<Vec<u8>> {
        assert_eq!(repo, REPO);
        assert_eq!(entry["sha"], blob_sha(CONTENT));
        self.reads += 1;
        self.blobs.pop_front().unwrap()
    }
}

#[test]
fn retries_only_same_tree_after_the_uploaded_blob_is_read_back() {
    let tree = json!({"sha":"b".repeat(40)});
    let mut git = Git::new(
        vec![Err(unavailable(blob_sha(CONTENT))), Ok(tree.clone())],
        vec![Err(http(404, "GET")), Ok(CONTENT.to_vec())],
    );
    assert_eq!(git.create().unwrap(), tree);
    assert_eq!((git.posts, git.reads), (2, 2));
}

#[test]
fn unavailable_unrelated_or_corrupt_object_cannot_advance_the_tree() {
    for (refusal, reads, expected_reads) in [
        (http(422, "POST"), vec![], 0),
        (unavailable("f".repeat(40)), vec![], 0),
        (
            unavailable(blob_sha(CONTENT)),
            vec![Ok(vec![b'x'; CONTENT.len()])],
            1,
        ),
        (
            unavailable(blob_sha(CONTENT)),
            (0..4).map(|_| Err(http(404, "GET"))).collect(),
            4,
        ),
    ] {
        let mut git = Git::new(vec![Err(refusal)], reads);
        assert!(git.create().is_err());
        assert_eq!((git.posts, git.reads), (1, expected_reads));
    }
}

#[test]
fn retries_the_exact_tree_body_after_github_server_errors_without_reading_blobs() {
    let tree = json!({"sha":"b".repeat(40)});
    for status in [500, 502, 503, 504] {
        let mut git = Git::new(vec![Err(http(status, "POST")), Ok(tree.clone())], vec![]);
        assert_eq!(git.create().unwrap(), tree);
        assert_eq!((git.posts, git.reads), (2, 0));
        assert_eq!(git.waits, [Duration::from_secs(1)]);
    }
}

#[test]
fn tree_gateway_retries_have_one_budget_across_blob_visibility_recovery() {
    let mut git = Git::new(
        vec![
            Err(http(503, "POST")),
            Err(unavailable(blob_sha(CONTENT))),
            Err(http(500, "POST")),
            Err(http(504, "POST")),
            Err(http(502, "POST")),
        ],
        vec![Ok(CONTENT.to_vec())],
    );
    assert!(matches!(git.create(), Err(Error::Http { status: 502, .. })));
    assert_eq!((git.posts, git.reads), (5, 1));
    assert_eq!(git.waits, [1, 1, 2, 4].map(Duration::from_secs));
}

#[test]
fn tree_gateway_retry_excludes_other_statuses_and_transport_errors() {
    let errors = [401, 403, 422, 429, 501]
        .map(|status| http(status, "POST"))
        .into_iter()
        .chain([
            http(502, "GET"),
            Error::Http {
                service: "GitHub".into(),
                method: "POST".into(),
                path: "/app/installations/1/access_tokens".into(),
                status: 502,
                code: None,
                field: None,
                diagnostic: String::new(),
            },
            Error::Uncertain("GitHub POST transport failed".into()),
        ]);
    for error in errors {
        let expected = error.to_string();
        let mut git = Git::new(vec![Err(error)], vec![]);
        assert_eq!(git.create().unwrap_err().to_string(), expected);
        assert_eq!((git.posts, git.reads), (1, 0));
        assert!(git.waits.is_empty());
    }
}

#[test]
fn sync_writes_no_commit_or_ref_when_a_tree_retry_is_refused() {
    struct TreeRefused {
        calls: usize,
        tree_body: Option<Value>,
    }
    impl Api for TreeRefused {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            self.calls += 1;
            match self.calls {
                1 => {
                    assert_eq!(
                        (method, path),
                        ("POST", "/repos/mathesis-papers/fixture/git/blobs")
                    );
                    Ok(Some(json!({"sha":blob_sha(CONTENT)})))
                }
                2 => {
                    assert_eq!((method, path), ("POST", PATH));
                    self.tree_body = body.cloned();
                    Err(http(502, "POST"))
                }
                3 => {
                    assert_eq!((method, path), ("POST", PATH));
                    assert_eq!(body, self.tree_body.as_ref());
                    Err(http(403, "POST"))
                }
                _ => panic!("unexpected write {method} {path}"),
            }
        }
    }
    let mut git = TreeRefused {
        calls: 0,
        tree_body: None,
    };
    let state = State {
        branch: "main".into(),
        parent: "a".repeat(40),
        tree: "b".repeat(40),
        entries: BTreeMap::new(),
    };
    let error = git
        .sync(
            REPO,
            &BTreeMap::from([("paper.json".into(), CONTENT.to_vec())]),
            &|_| true,
            "fixture",
            Some(state),
            &BTreeMap::new(),
        )
        .unwrap_err();
    assert!(matches!(error, Error::Http { status: 403, .. }));
    assert_eq!(git.calls, 3);
}

#[test]
fn matches_only_the_observed_github_tree_rejection() {
    let oid = "1293e3c6da7949692ac4d001d9490bb86b2ad672";
    let message = format!("tree.sha {oid} is not a valid blob");
    assert_eq!(
        sha(message.as_bytes()),
        "e489faa867aa7e09f5cf8b3f54fdaac9c0fd9b059d64667d3cf5195f818957a1"
    );
    assert_eq!(
        missing_tree_blob(422, "POST", PATH, &message).as_deref(),
        Some(oid)
    );
    assert!(missing_tree_blob(422, "POST", "/git/refs", &message).is_none());
    assert!(missing_tree_blob(403, "POST", PATH, &message).is_none());
    assert!(missing_tree_blob(422, "POST", PATH, &format!("{message}. extra")).is_none());
    assert!(missing_tree_blob(422, "POST", PATH, "tree.sha token is not a valid blob").is_none());
}

#[test]
fn wrong_upload_receipt_stops_before_tree_creation() {
    struct InvalidUpload;
    impl Api for InvalidUpload {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            _: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            assert_eq!(
                (method, path),
                ("POST", "/repos/mathesis-papers/fixture/git/blobs")
            );
            Ok(Some(json!({"sha":"f".repeat(40)})))
        }
    }
    let state = State {
        branch: "main".into(),
        parent: "a".repeat(40),
        tree: "b".repeat(40),
        entries: BTreeMap::new(),
    };
    let error = InvalidUpload
        .sync(
            REPO,
            &BTreeMap::from([("paper.json".into(), CONTENT.to_vec())]),
            &|_| true,
            "fixture",
            Some(state),
            &BTreeMap::new(),
        )
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("did not confirm the exact uploaded Git blob"));
}

#[test]
fn blob_retry_repeats_the_exact_body_with_a_fixed_budget() {
    struct BlobPosts(VecDeque<Result<Value>>);

    impl Api for BlobPosts {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            assert_eq!((method, path), ("POST", BLOB_PATH));
            assert_eq!(
                legacy_json(body.unwrap(), false, true),
                legacy_json(
                    &json!({"content":b64(CONTENT),"encoding":"base64"}),
                    false,
                    true
                ),
            );
            self.0.pop_front().unwrap().map(Some)
        }
    }

    let cases = [
        (vec![500], true, vec![1]),
        (vec![500, 502, 503, 504], false, vec![1, 2, 4]),
        (vec![500, 422], false, vec![1]),
        (vec![403], false, vec![]),
    ];
    let expected_sha = blob_sha(CONTENT);
    for (statuses, accepted, delays) in cases {
        let errors = statuses
            .into_iter()
            .map(|status| Err(http_at(status, "POST", BLOB_PATH)));
        let success = accepted.then(|| Ok(json!({"sha":expected_sha})));
        let mut posts = BlobPosts(errors.chain(success).collect());
        let waits = RefCell::new(vec![]);
        let result = post_git_object(
            &mut posts,
            BLOB_PATH,
            &json!({"content":b64(CONTENT),"encoding":"base64"}),
            &mut GIT_OBJECT_RETRY_DELAYS.into_iter(),
            &|delay| waits.borrow_mut().push(delay),
        );
        assert_eq!(result.is_ok(), accepted);
        assert!(posts.0.is_empty());
        assert_eq!(
            waits.into_inner(),
            delays
                .into_iter()
                .map(Duration::from_secs)
                .collect::<Vec<_>>(),
        );
    }
}
