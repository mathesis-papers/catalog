use super::*;
use std::collections::VecDeque;

const REPO: &str = "fixture";
const PATH: &str = "/repos/mathesis-papers/fixture/git/trees";
const CONTENT: &[u8] = b"staged immutable bytes";

fn unavailable(sha: String) -> Error {
    Error::GitTreeBlobUnavailable {
        path: PATH.into(),
        sha,
        diagnostic: String::new(),
    }
}

fn http(status: u16, method: &str) -> Error {
    Error::Http {
        service: "GitHub".into(),
        method: method.into(),
        path: PATH.into(),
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
}

impl Git {
    fn new(trees: Vec<Result<Value>>, blobs: Vec<Result<Vec<u8>>>) -> Self {
        Self {
            request: json!({"base_tree":"a".repeat(40),"tree":[{"path":"paper.json","mode":"100644","type":"blob","sha":blob_sha(CONTENT)}]}),
            trees: trees.into(),
            blobs: blobs.into(),
            reads: 0,
            posts: 0,
        }
    }

    fn create(&mut self) -> Result<Value> {
        let request = self.request.clone();
        create_tree(
            self,
            REPO,
            &request,
            &BTreeMap::from([(blob_sha(CONTENT), (CONTENT.len(), sha(CONTENT)))]),
            |_| {},
        )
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
        assert_eq!(body, Some(&self.request));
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
