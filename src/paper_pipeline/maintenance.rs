//! Paper-owner maintenance uses the existing authenticated GitHub transport.
//! The content-addressed branch and actual PR are recovery handles. No merge,
//! approval, shared-request registration or credit authority lives here.
use super::*;
use crate::paper_targets::location::{self, RepositoryOrigin};
pub(crate) mod engineering;
pub(super) mod source_first;

type Entries = BTreeMap<String, (String, String)>;

fn content(
    api: &mut dyn Api,
    repo: &str,
    revision: &str,
    path: &str,
    missing: bool,
) -> Result<Option<Vec<u8>>> {
    let value = api.call(
        "GET",
        &format!("/repos/{repo}/contents/{path}?ref={revision}"),
        None,
        missing,
    )?;
    value
        .map(|value| {
            ensure(
                value["type"] == "file" && value["encoding"] == "base64" && value["path"] == path,
                "owner registry/continuity must be an ordinary Git blob",
            )?;
            let bytes = unb64(s(&value["content"]))?;
            ensure(
                bytes.len() <= 32 * 1024 * 1024 && value["sha"] == blob_sha(&bytes),
                "owner registry/continuity blob differs",
            )?;
            Ok(bytes)
        })
        .transpose()
}

fn call(
    api: &mut dyn Api,
    method: &str,
    prefix: &str,
    path: &str,
    body: Option<&Value>,
    missing: bool,
) -> Result<Option<Value>> {
    api.call(method, &format!("{prefix}/{path}"), body, missing)
}
fn tree(api: &mut dyn Api, prefix: &str, revision: &str) -> Result<(String, Entries)> {
    full_sha(revision)?;
    let commit = call(
        api,
        "GET",
        prefix,
        &format!("git/commits/{revision}"),
        None,
        false,
    )?
    .unwrap();
    let tree_id = s(&commit["tree"]["sha"]).to_owned();
    full_sha(&tree_id)?;
    let result = call(
        api,
        "GET",
        prefix,
        &format!("git/trees/{tree_id}?recursive=1"),
        None,
        false,
    )?
    .unwrap();
    ensure(
        result["truncated"] == false,
        "incomplete owner-maintenance tree",
    )?;
    let entries = arr(&result["tree"])
        .iter()
        .filter(|r| r["type"] != "tree")
        .map(|r| {
            (
                s(&r["path"]).to_owned(),
                (s(&r["mode"]).to_owned(), s(&r["sha"]).to_owned()),
            )
        })
        .collect();
    Ok((tree_id, entries))
}
fn expected(
    base: &BTreeMap<String, (String, String)>,
    files: &BTreeMap<String, Vec<u8>>,
) -> BTreeMap<String, (String, String)> {
    let mut result = base.clone();
    for (path, bytes) in files {
        result.insert(path.clone(), ("100644".into(), blob_sha(bytes)));
    }
    result
}
fn commit(
    api: &mut dyn Api,
    prefix: &str,
    parent: &str,
    base_tree: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<String> {
    commit_with_parents(api, prefix, &[parent], base_tree, files)
}
fn commit_with_parents(
    api: &mut dyn Api,
    prefix: &str,
    parents: &[&str],
    base_tree: &str,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<String> {
    commit_files(
        api,
        prefix,
        parents,
        base_tree,
        files,
        "Prepare exact paper target and independent source audit",
    )
}

fn commit_files(
    api: &mut dyn Api,
    prefix: &str,
    parents: &[&str],
    base_tree: &str,
    files: &BTreeMap<String, Vec<u8>>,
    message: &str,
) -> Result<String> {
    let mut entries = Vec::new();
    for (path, bytes) in files {
        safe_path(path)?;
        let blob = call(
            api,
            "POST",
            prefix,
            "git/blobs",
            Some(&json!({"content":b64(bytes),"encoding":"base64"})),
            false,
        )?
        .unwrap();
        ensure(
            blob["sha"] == blob_sha(bytes),
            "maintenance blob receipt differs",
        )?;
        entries.push(json!({"path":path,"mode":"100644","type":"blob","sha":blob["sha"]}));
    }
    let tree = call(
        api,
        "POST",
        prefix,
        "git/trees",
        Some(&json!({"base_tree":base_tree,"tree":entries})),
        false,
    )?
    .unwrap();
    full_sha(s(&tree["sha"]))?;
    let commit = call(
        api,
        "POST",
        prefix,
        "git/commits",
        Some(&json!({"message":message,"tree":tree["sha"],"parents":parents})),
        false,
    )?
    .unwrap();
    full_sha(s(&commit["sha"]))?;
    Ok(s(&commit["sha"]).into())
}

fn draft_body(key: &str) -> String {
    format!("Complete immutable source, original preparation and separate substantive audit. Review every source clause and nonvacuity argument. Existing pinned paper maintenance CI must elaborate the exact statement; owner acceptance is this protected PR's merge. This grants no proof receipt or credit. Mark ready for review after inspecting the completed packets.\n\n<!-- mathesis-paper-preparation:{key} -->")
}

pub(super) fn propose(api: &mut dyn Api, run: &Value, audit: &[u8]) -> Result<Value> {
    propose_using(api, run, audit, location::authenticate_repository_origin)
}

fn propose_using(
    api: &mut dyn Api,
    run: &Value,
    audit: &[u8],
    authenticate: impl FnOnce(&str, &Value, &Value, &str, Option<&[u8]>) -> Result<RepositoryOrigin>,
) -> Result<Value> {
    let input = &run["identity"]["intake"];
    let requested = s(&input["repository"]);
    let info = match api.call("GET", &format!("/repos/{requested}"), None, false) {
        Ok(Some(info)) => info,
        // GitHub may redirect the original name to its numeric repository URL.
        // Resolve that navigation with the scoped existing gh transport, then
        // authenticate the installed continuity before using any write route.
        Err(Error::Http {
            status: 301 | 308, ..
        }) => location::source_repository(
            &crate::github::Http::new()?.paper_source_reader()?,
            requested,
        )?,
        Ok(None) => return Err(Error::Invalid("missing paper repository".into())),
        Err(error) => return Err(error),
    };
    ensure(
        info["default_branch"] == input["branch"]
            && info["private"] == false
            && info["archived"] == false,
        "paper maintenance requires its public active protected origin",
    )?;
    let current = s(&info["full_name"]);
    ensure(
        matches(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$", current),
        "invalid paper maintenance navigation",
    )?;
    let reference = api
        .call(
            "GET",
            &format!(
                "/repos/{current}/git/ref/heads/{}",
                urlpart(s(&input["branch"]))
            ),
            None,
            false,
        )?
        .unwrap();
    let revision = s(&reference["object"]["sha"]);
    full_sha(revision)?;
    let registry_bytes = content(
        api,
        current,
        revision,
        crate::paper_targets::REGISTRY,
        false,
    )?
    .ok_or_else(|| Error::Invalid("missing installed paper registry".into()))?;
    let registry: Value = serde_json::from_slice(&registry_bytes)?;
    let installed = content(
        api,
        current,
        revision,
        crate::paper_targets::CONTINUITY_PATH,
        true,
    )?;
    let origin = authenticate(requested, &registry, &info, revision, installed.as_deref())?;
    ensure(
        origin.origin() == requested
            && registry["repository"] == run["registry"]["repository"]
            && registry["branch"] == input["branch"],
        "saved paper preparation differs from authenticated registry origin",
    )?;
    let repo = origin.current();
    let prefix = format!("/repos/{repo}");
    let base = s(&input["base_revision"]);
    let branch = format!("mathesis/source-{}", &s(&run["key"])[..32]);
    let owner = repo.split('/').next().unwrap();
    let pulls = call(
        api,
        "GET",
        &prefix,
        &format!("pulls?state=all&head={owner}:{branch}&per_page=100"),
        None,
        false,
    )?
    .unwrap();
    ensure(
        pulls.is_array() && arr(&pulls).len() <= 1,
        "ambiguous paper maintenance PR",
    )?;
    if let Some(pr) = arr(&pulls).first() {
        ensure(
            origin.provider_matches(&pr["base"]["repo"])
                && pr["base"]["ref"] == input["branch"]
                && pr["head"]["ref"] == branch,
            "original maintenance PR identity differs",
        )?;
        let outcome = crate::curation::maintenance_outcome(pr);
        if outcome["state"] != "open" {
            return Ok(outcome);
        }
    }
    let (base_tree, base_entries) = tree(api, &prefix, base)?;
    // The owning checker requires maintenance ancestry at the trusted base.
    // Only authenticated continuity permits integrating a retained pre-rename
    // branch here. Arbitrary registry drift requires an explicit source repair.
    let integrate = installed.is_some() && revision != base;
    if integrate {
        ensure(registry == run["registry"],
            "paper registry advanced since original preparation; preserve the original operation and repair explicitly")?;
    }
    let (active_tree, active_entries) = if integrate {
        tree(api, &prefix, revision)?
    } else {
        (base_tree.clone(), base_entries.clone())
    };
    if integrate {
        ensure(
            active_entries.get(crate::paper_targets::REGISTRY)
                == Some(&("100644".into(), blob_sha(&registry_bytes)))
                && active_entries.get(crate::paper_targets::CONTINUITY_PATH)
                    == Some(&("100644".into(), blob_sha(installed.as_ref().unwrap()))),
            "current maintenance tree differs from authenticated registry/continuity",
        )?;
    }
    let initial = bundle(run, None, audit)?;
    let path = format!("git/ref/heads/{branch}");
    let reference = call(api, "GET", &prefix, &path, None, true)?;
    let mut head = if let Some(reference) = reference {
        s(&reference["object"]["sha"]).to_owned()
    } else {
        let head = commit(
            api,
            &prefix,
            if integrate { revision } else { base },
            &active_tree,
            &initial,
        )?;
        call(
            api,
            "POST",
            &prefix,
            "git/refs",
            Some(&json!({"ref":format!("refs/heads/{branch}"),"sha":head})),
            false,
        )?;
        head
    };
    full_sha(&head)?;
    let pr = if let Some(pr) = arr(&pulls).first() {
        pr.clone()
    } else {
        // A draft with a real diff gives us the real PR number before its
        // final review evidence can name that PR. Neither commit is admitted.
        let (_, entries) = tree(api, &prefix, &head)?;
        ensure(
            entries == expected(&base_entries, &initial)
                || entries == expected(&active_entries, &initial),
            "existing preparation branch differs; preserve it",
        )?;
        call(
            api,
            "POST",
            &prefix,
            "pulls",
            Some(
                &json!({"title":format!("Prepare paper target {}",s(&input["target_id"])),
            "head":branch,"base":input["branch"],"draft":true,
            "body":draft_body(s(&run["key"]))}),
            ),
            false,
        )?
        .unwrap()
    };
    let number = pr["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Invalid("missing actual maintenance PR number".into()))?;
    ensure(
        origin.provider_matches(&pr["base"]["repo"])
            && pr["base"]["ref"] == input["branch"]
            && pr["head"]["ref"] == branch
            && pr["head"]["sha"] == head,
        "maintenance PR identity/head differs",
    )?;
    let mut outcome = crate::curation::maintenance_outcome(&pr);
    outcome["branch"] = json!(branch);
    if outcome["state"] != "open" {
        return Ok(outcome);
    }
    let final_files = bundle(run, Some(number), audit)?;
    let (head_tree, entries) = tree(api, &prefix, &head)?;
    if entries != expected(&active_entries, &final_files) {
        let next = if entries == expected(&active_entries, &initial) {
            commit(api, &prefix, &head, &head_tree, &final_files)?
        } else {
            ensure(
                integrate
                    && (entries == expected(&base_entries, &initial)
                        || entries == expected(&base_entries, &final_files)),
                "owner branch has unrelated edits; do not overwrite",
            )?;
            // Preserve the original branch commit as a parent, retain current
            // continuity/controls, and reuse every original preparation byte.
            commit_with_parents(api, &prefix, &[&head, revision], &active_tree, &final_files)?
        };
        call(
            api,
            "PATCH",
            &prefix,
            &format!("git/refs/heads/{branch}"),
            Some(&json!({"sha":next,"force":false})),
            false,
        )?;
        head = next;
    }
    outcome["head_revision"] = json!(head);
    outcome["next_action"]=json!("Owner reviews the full original source/audit and marks this draft ready; existing pinned maintenance CI and protected owner merge remain required. The producer never approves or merges.");
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[path = "engineering_transport_tests.rs"]
    mod engineering_transport;
    /// Synthetic GitHub transport, not an owner/Lean/credit attestation.
    struct PaperApi {
        commits: BTreeMap<String, String>,
        trees: BTreeMap<String, Entries>,
        head: Option<String>,
        pull: Option<Value>,
        writes: usize,
        uncertain_update: bool,
        uncertain_branch: bool,
        uncertain_pr: bool,
        pull_number: u64,
        draft: bool,
        ledger_job: Option<Value>,
        info: Value,
        registry: Value,
        continuity: Option<Vec<u8>>,
        revision: String,
        requested: String,
        parents: BTreeMap<String, Value>,
    }
    impl PaperApi {
        fn new() -> Self {
            Self {
                commits: BTreeMap::from([("b".repeat(40), "c".repeat(40))]),
                trees: BTreeMap::from([(
                    "c".repeat(40),
                    BTreeMap::from([("owner-data.txt".into(), ("100644".into(), "d".repeat(40)))]),
                )]),
                head: None,
                pull: None,
                writes: 0,
                uncertain_update: false,
                uncertain_branch: false,
                uncertain_pr: false,
                pull_number: 3,
                draft: true,
                ledger_job: None,
                info: json!({"id":123,"full_name":"fixture/paper","default_branch":"main","private":false,"archived":false}),
                registry: json!({"schema":"mathesis.paper-targets.v1","repository":"fixture/paper","branch":"main"}),
                continuity: None,
                revision: "b".repeat(40),
                requested: "fixture/paper".into(),
                parents: BTreeMap::new(),
            }
        }
    }
    impl Api for PaperApi {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            let prefix = format!("/repos/{}", s(&self.info["full_name"]));
            if method != "GET" {
                self.writes += 1;
            }
            if path == prefix || path == format!("/repos/{}", self.requested) {
                assert_eq!(method, "GET");
                return Ok(Some(self.info.clone()));
            }
            let path = path.strip_prefix(&format!("{prefix}/")).unwrap();
            if method == "GET" && path == "branches/main" {
                return Ok(Some(
                    json!({"protected":true,"commit":{"sha":self.revision}}),
                ));
            }
            if method == "GET" && path == "git/ref/heads/main" {
                return Ok(Some(json!({"object":{"sha":self.revision}})));
            }
            if method == "GET" && path.starts_with("contents/") {
                let registry_path = crate::paper_targets::REGISTRY;
                let continuity_path = crate::paper_targets::CONTINUITY_PATH;
                let (file, reference) = path
                    .strip_prefix("contents/")
                    .unwrap()
                    .split_once("?ref=")
                    .unwrap();
                assert_eq!(reference, self.revision);
                let bytes = if file == registry_path {
                    Some(packed(&self.registry))
                } else {
                    assert_eq!(file, continuity_path);
                    self.continuity.clone()
                };
                return Ok(bytes.map(|bytes| json!({"type":"file","encoding":"base64","path":file,"content":b64(&bytes),"sha":blob_sha(&bytes)})));
            }
            if path.starts_with("pulls?") {
                let mut list = Vec::new();
                if let Some(pull) = &self.pull {
                    let mut pull = pull.clone();
                    if let Some(head) = &self.head {
                        pull["head"]["sha"] = json!(head);
                    }
                    list.push(pull);
                }
                return Ok(Some(json!(list)));
            }
            if method == "GET" && path.starts_with("git/commits/") {
                let id = path.strip_prefix("git/commits/").unwrap();
                return Ok(Some(json!({"tree":{"sha":self.commits[id]}})));
            }
            if method == "GET" && path.starts_with("git/trees/") {
                let id = path
                    .strip_prefix("git/trees/")
                    .unwrap()
                    .split('?')
                    .next()
                    .unwrap();
                let rows:Vec<_>=self.trees[id].iter().map(|(path,(mode,sha))|json!({"path":path,"mode":mode,"sha":sha,"type":"blob"})).collect();
                return Ok(Some(json!({"truncated":false,"tree":rows})));
            }
            if method == "GET" && path.starts_with("git/ref/heads/") {
                return Ok(self
                    .head
                    .as_ref()
                    .map(|head| json!({"object":{"sha":head}})));
            }
            let body = body.unwrap();
            if method == "POST" && path == "git/blobs" {
                return Ok(Some(json!({"sha":blob_sha(&unb64(s(&body["content"]))?)})));
            }
            if method == "POST" && path == "git/trees" {
                let mut tree = self.trees[s(&body["base_tree"])].clone();
                for row in arr(&body["tree"]) {
                    tree.insert(
                        s(&row["path"]).into(),
                        (s(&row["mode"]).into(), s(&row["sha"]).into()),
                    );
                }
                let id = sha(&packed(body))[..40].to_owned();
                self.trees.insert(id.clone(), tree);
                return Ok(Some(json!({"sha":id})));
            }
            if method == "POST" && path == "git/commits" {
                let id = sha(&packed(body))[..40].to_owned();
                self.commits.insert(id.clone(), s(&body["tree"]).into());
                self.parents.insert(id.clone(), body["parents"].clone());
                return Ok(Some(json!({"sha":id})));
            }
            if method == "POST" && path == "git/refs" {
                self.head = Some(s(&body["sha"]).into());
                if std::mem::take(&mut self.uncertain_branch) {
                    return Err(Error::Uncertain("lost original branch response".into()));
                }
                return Ok(Some(json!({})));
            }
            if method == "POST" && path == "pulls" {
                assert_eq!(body["draft"], self.draft);
                let number = self.pull_number;
                let pull = json!({"number":number,"state":"open","merged":false,"merged_at":null,"body":body["body"],"html_url":format!("https://github.com/{}/pull/{number}",s(&self.info["full_name"])),
                    "head":{"ref":body["head"],"sha":self.head,"repo":self.info},"base":{"ref":"main","repo":self.info}});
                self.pull = Some(pull.clone());
                if std::mem::take(&mut self.uncertain_pr) {
                    return Err(Error::Uncertain("lost original pull response".into()));
                }
                return Ok(Some(pull));
            }
            if method == "PATCH" && path.starts_with("git/refs/heads/") {
                assert_eq!(body["force"], false);
                self.head = Some(s(&body["sha"]).into());
                if self.uncertain_update {
                    self.uncertain_update = false;
                    return Err(Error::Uncertain("synthetic lost update response".into()));
                }
                return Ok(Some(json!({})));
            }
            panic!("unexpected {method} {path}")
        }
        fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
            assert_eq!(name, "production-state");
            Ok(Some(json!({"private":true})))
        }
        fn state(&mut self, name: &str) -> Result<crate::github::State> {
            assert_eq!(name, "production-state");
            let job = self.ledger_job.as_ref().unwrap();
            let path = format!("jobs/{}.json", s(&job["key"]));
            Ok(crate::github::State {
                branch: "main".into(),
                parent: "8".repeat(40),
                tree: "9".repeat(40),
                entries: BTreeMap::from([(
                    path,
                    json!({"sha":blob_sha(&packed(job)),"mode":"100644"}),
                )]),
            })
        }
        fn blob(&mut self, name: &str, _: &Value) -> Result<Vec<u8>> {
            assert_eq!(name, "production-state");
            Ok(packed(self.ledger_job.as_ref().unwrap()))
        }
        fn sync(
            &mut self,
            name: &str,
            files: &BTreeMap<String, Vec<u8>>,
            _: &dyn Fn(&str) -> bool,
            _: &str,
            _: Option<crate::github::State>,
            _: &BTreeMap<String, String>,
        ) -> Result<Value> {
            assert_eq!(name, "production-state");
            assert_eq!(files.len(), 1);
            self.ledger_job = Some(serde_json::from_slice(files.values().next().unwrap())?);
            Ok(json!({}))
        }
    }
    fn candidate() -> (Value, Vec<u8>) {
        let audit = b"{\"original\":\"synthetic audit transport bytes\"}\n".to_vec();
        let proposal =
            json!({"target":{"lean":"import Mathlib\ndef wishpool_target_prop : Prop := True\n"}});
        let run = json!({"key":"a".repeat(64),"identity":{"intake":{"repository":"fixture/paper","branch":"main","base_revision":"b".repeat(40),"target_id":"test"}},
            "registry":{"repository":"fixture/paper","branch":"main"},
            "validation":{"state":"awaiting_pinned_elaboration_and_owner_review"},"audit":{"disposition":"supported"},"audit_sha256":sha(&audit),
            "proposal":proposal,"proposal_sha256":sha(&packed(&proposal)),"candidate_registry":{"targets":{"test":{"state":"ready","review":{}}}}});
        (run, audit)
    }
    #[test]
    fn prepared_owner_handoff_recovers_original_branch_pr_and_patch_responses() {
        let (mut child, audit) = candidate();
        let files = bundle(&child, None, &audit).unwrap();
        child["candidate_registry"] = Value::Null;
        child["phase"] = json!("prepared");
        child["proof_credit"] = json!(false);
        child["owner_handoff"] = json!({"intent":{"repository":"fixture/paper","branch":"main","repository_id":123,
            "target_id":"test","base_revision":"b".repeat(40),"base_tree":"c".repeat(40),"harness_revision":"f".repeat(40),
            "original_evidence":{"proposal_sha256":child["proposal_sha256"],"audit_sha256":child["audit_sha256"]}}});
        let key = s(&child["key"]).to_owned();
        let mut api = PaperApi::new();
        api.ledger_job = Some(child.clone());
        let owner = || {
            Ok(OwnerBase {
                checkout: PathBuf::new(),
                provider_id: 123,
                revision: "b".repeat(40),
                tree: "c".repeat(40),
                checker: "f".repeat(40),
            })
        };
        for stage in 0..3 {
            match stage {
                0 => api.uncertain_branch = true,
                1 => api.uncertain_pr = true,
                _ => api.uncertain_update = true,
            }
            let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
            let mut current = ledger.get(&key).unwrap().unwrap();
            assert!(matches!(
                source_first::advance(&mut ledger, &mut current, &files, owner),
                Err(Error::Uncertain(_))
            ));
        }
        let writes = api.writes;
        // Recovery observes its completed final write even after metadata
        // advances the default branch. The write capability must stay unused.
        api.revision = "e".repeat(40);
        let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
        let mut current = ledger.get(&key).unwrap().unwrap();
        source_first::advance(&mut ledger, &mut current, &files, || {
            panic!("owner write policy unnecessary for exact recovery")
        })
        .unwrap();
        drop(ledger);
        assert_eq!(api.writes, writes);
        assert_eq!(current["owner_handoff"]["pull_request"], 3);
        assert_eq!(
            current["owner_handoff"]["observation"]["state"],
            "awaiting_owner_admission"
        );
        let mut original = current;
        original["owner_handoff"] = child["owner_handoff"].clone();
        assert_eq!(original, child);
        let head = api.head.clone().unwrap();
        let tree = &api.trees[&api.commits[&head]];
        assert_eq!(tree["lean/preparation/test/audit.json"].1, blob_sha(&audit));
        assert_eq!(tree["owner-data.txt"].1, "d".repeat(40));
        // A lost/create response with no original visible handle never posts again.
        api.pull = None;
        let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
        let mut current = ledger.get(&key).unwrap().unwrap();
        assert!(source_first::advance(&mut ledger, &mut current, &files, owner).is_err());
        drop(ledger);
        assert_eq!(api.writes, writes);
    }

    #[test]
    #[ignore = "requires the pinned native harness and a local copy of the public Shevelev owner Git objects"]
    fn source_first_owner_replays_the_published_shevelev_preparation() {
        const CATALOG: &str = "7962ebec67ffe88b59c40ca0ab2fdcf51f60cca3";
        const BASE: &str = "ed13c5e3a94c3a646c221322068bd0e9bed4c955";
        const ID: &str = "paper-ea4b9f099f21bebace4abe77";
        let catalog = Path::new(env!("CARGO_MANIFEST_DIR"));
        let paper =
            PathBuf::from(std::env::var_os("MATHESIS_TEST_SOURCE_FIRST_OWNER_CHECKOUT").unwrap());
        let published =
            |path: &str| crate::whole_paper::blob(catalog, CATALOG, path, 8 * 1024 * 1024).unwrap();
        let index: Value =
            serde_json::from_slice(&published("prepared-paper-targets-index.json")).unwrap();
        let prepared = arr(&index["targets"])
            .iter()
            .find(|row| row["target"]["id"] == ID)
            .unwrap();
        let document: Value =
            serde_json::from_slice(&published(crate::paper_targets::FEED)).unwrap();
        let row = crate::paper_targets::feed::Feed::new(&document)
            .unwrap()
            .target(s(&prepared["identity"]))
            .unwrap()
            .unwrap();
        let admission = &row["admission"]["owner_admission"];
        let evidence = &admission["evidence"];
        let number = evidence["owner_pull_request"].as_u64().unwrap();
        let head = s(&admission["head"]);
        let raw = |revision: &str, path: &str| {
            crate::whole_paper::blob(&paper, revision, path, 512 * 1024).unwrap()
        };
        let registry_path = crate::paper_targets::REGISTRY;
        let proposal_path = format!("lean/preparation/{ID}/proposal.json");
        let audit_path = format!("lean/preparation/{ID}/audit.json");
        let lean_path = format!("lean/targets/{ID}/Target.lean");
        let proposal = raw(head, &proposal_path);
        let audit = raw(head, &audit_path);
        let lean = raw(head, &lean_path);
        let source = raw(
            s(&prepared["source"]["revision"]),
            s(&prepared["source"]["path"]),
        );
        let package = published(s(&prepared["package"]["path"]));
        assert_eq!(sha(&package), prepared["package"]["sha256"]);
        assert_eq!(sha(&proposal), prepared["provenance"]["proposal_sha256"]);
        assert_eq!(sha(&audit), prepared["provenance"]["audit_sha256"]);
        assert_eq!(sha(&lean), prepared["target"]["sha256"]);
        assert_eq!(sha(&source), prepared["source"]["sha256"]);
        let package: Value = serde_json::from_slice(&package).unwrap();
        assert_eq!(
            package["source_utf8"],
            std::str::from_utf8(&source).unwrap()
        );
        let registry: Value = serde_json::from_slice(&raw(BASE, registry_path)).unwrap();
        let proposal_value: Value = serde_json::from_slice(&proposal).unwrap();
        let audit_value: Value = serde_json::from_slice(&audit).unwrap();
        let validated = preparation(
            "paper-validate",
            json!({
                "registry":registry,"target_id":ID,"proposal":proposal_value,
                "audit":audit_value,"source":package["source_utf8"]
            }),
        )
        .unwrap();
        assert_eq!(validated["admitted"], false);
        assert_eq!(validated["proof_credit"], false);
        assert_eq!(
            validated["registry"]["targets"][ID]["source"],
            proposal_value["source"]
        );
        let mut initial_registry = validated["registry"].clone();
        whole::owner_stage::bind_candidate(
            &mut initial_registry,
            ID,
            None,
            &sha(&proposal),
            &sha(&audit),
        )
        .unwrap();
        let files = BTreeMap::from([
            (registry_path.into(), packed(&initial_registry)),
            (proposal_path, proposal),
            (audit_path, audit),
            (lean_path, lean),
        ]);
        let git_tree = |rev: &str| {
            let output = cmd(&["git", "ls-tree", "-r", rev], Some(&paper)).unwrap();
            output
                .lines()
                .map(|line| {
                    let (object, path) = line.split_once('\t').unwrap();
                    let mut fields = object.split_whitespace();
                    let mode = fields.next().unwrap();
                    assert_eq!(fields.next(), Some("blob"));
                    (path.into(), (mode.into(), fields.next().unwrap().into()))
                })
                .collect::<Entries>()
        };
        let base_tree = cmd(
            &["git", "rev-parse", &format!("{BASE}^{{tree}}")],
            Some(&paper),
        )
        .unwrap();
        let repository = s(&prepared["repository"]["origin"]);
        let provider_id = prepared["repository"]["id"].as_u64().unwrap();
        let checker = s(&registry["harness_revision"]);
        let key = s(&prepared["provenance"]["child_key"]);
        let mut child = json!({"key":key,"phase":"prepared","proof_credit":false,
            "owner_handoff":{"intent":{"repository":repository,"branch":"main","repository_id":provider_id,
                "target_id":ID,"base_revision":BASE,"base_tree":base_tree,"harness_revision":checker,
                "original_evidence":evidence}}});
        let mut api = PaperApi::new();
        api.info["id"] = json!(provider_id);
        api.info["full_name"] = json!(repository);
        api.revision = BASE.into();
        api.pull_number = number;
        api.commits.insert(BASE.into(), base_tree.clone());
        api.trees.insert(base_tree.clone(), git_tree(BASE));
        api.ledger_job = Some(child.clone());
        let mut ledger = Ledger::new(&mut api, "production-state").unwrap();
        child = ledger.get(key).unwrap().unwrap();
        source_first::advance(&mut ledger, &mut child, &files, || {
            Ok(OwnerBase {
                checkout: paper.clone(),
                provider_id,
                revision: BASE.into(),
                tree: base_tree.clone(),
                checker: checker.into(),
            })
        })
        .unwrap();
        drop(ledger);
        assert_eq!(child["phase"], "prepared");
        assert_eq!(child["proof_credit"], false);
        assert_eq!(child["owner_handoff"]["pull_request"], number);
        let landed = &api.trees[&api.commits[api.head.as_ref().unwrap()]];
        let actual = git_tree(head);
        // The native harness serializes the real registry using its field order.
        // Check its complete JSON and every other file's exact Git blob.
        let actual_registry: Value = serde_json::from_slice(&raw(head, registry_path)).unwrap();
        whole::owner_stage::bind_candidate(
            &mut initial_registry,
            ID,
            Some(number),
            s(&evidence["proposal_sha256"]),
            s(&evidence["audit_sha256"]),
        )
        .unwrap();
        assert_eq!(initial_registry, actual_registry);
        let mut expected = actual;
        expected.get_mut(registry_path).unwrap().1 = blob_sha(&packed(&initial_registry));
        assert_eq!(*landed, expected);
    }

    #[test]
    fn owner_pr_uses_real_returned_number_and_retries_without_duplicate_writes() {
        let (run, audit) = candidate();
        let mut api = PaperApi::new();
        let first = propose(&mut api, &run, &audit).unwrap();
        assert_eq!(first["state"], "open");
        assert_eq!(first["number"], 3);
        let head = api.head.as_ref().unwrap();
        let entries = &api.trees[&api.commits[head]];
        assert_eq!(entries["owner-data.txt"].1, "d".repeat(40));
        let final_files = bundle(&run, Some(3), &audit).unwrap();
        assert_eq!(
            entries["lean/targets.json"].1,
            blob_sha(&final_files["lean/targets.json"])
        );
        assert_eq!(
            entries["lean/preparation/test/audit.json"].1,
            blob_sha(&audit)
        );
        let writes = api.writes;
        assert_eq!(propose(&mut api, &run, &audit).unwrap(), first);
        assert_eq!(api.writes, writes);
        api.pull.as_mut().unwrap()["state"] = json!("closed");
        api.head = None;
        assert_eq!(
            propose(&mut api, &run, &audit).unwrap()["state"],
            "closed_unmerged"
        );
        assert_eq!(api.writes, writes);
    }
    #[test]
    fn uncertain_branch_publication_recovers_original_packets_and_refuses_unrelated_changes() {
        let (run, audit) = candidate();
        let mut api = PaperApi::new();
        api.uncertain_update = true;
        assert!(matches!(
            propose(&mut api, &run, &audit),
            Err(Error::Uncertain(_))
        ));
        let writes = api.writes;
        assert_eq!(propose(&mut api, &run, &audit).unwrap()["state"], "open");
        assert_eq!(api.writes, writes);
        let tree = api.commits[api.head.as_ref().unwrap()].clone();
        api.trees.get_mut(&tree).unwrap().insert(
            "unrelated-change.txt".into(),
            ("100644".into(), "f".repeat(40)),
        );
        assert!(propose(&mut api, &run, &audit).is_err());
        assert_eq!(api.writes, writes);
    }

    fn location_packet() -> Value {
        serde_json::from_str(include_str!(
            "../../tests/fixtures/paper-targets/repository-location.json"
        ))
        .unwrap()
    }
    fn migrated(api: &mut PaperApi, packet: &Value) {
        api.info = packet["repository"].clone();
        api.info["private"] = json!(false);
        api.info["archived"] = json!(false);
        api.revision = s(&packet["checked_revision"]).into();
        api.continuity = Some(s(&packet["merged_continuity"]).as_bytes().to_vec());
        let mut entries = api.trees[&"c".repeat(40)].clone();
        entries.insert(
            crate::paper_targets::REGISTRY.into(),
            ("100644".into(), blob_sha(&packed(&api.registry))),
        );
        entries.insert(
            crate::paper_targets::CONTINUITY_PATH.into(),
            ("100644".into(), blob_sha(api.continuity.as_ref().unwrap())),
        );
        api.commits.insert(api.revision.clone(), "e".repeat(40));
        api.trees.insert("e".repeat(40), entries);
    }
    fn captured_propose(
        api: &mut PaperApi,
        run: &Value,
        audit: &[u8],
        packet: &Value,
    ) -> Result<Value> {
        propose_using(
            api,
            run,
            audit,
            |requested, registry, provider, revision, installed| {
                RepositoryOrigin::captured(
                    requested, registry, provider, revision, installed, packet,
                )
            },
        )
    }
    #[test]
    fn original_pre_rename_owner_operation_recovers_after_uncertain_write_and_repeats_without_authoring(
    ) {
        let packet = location_packet();
        let (mut run, audit) = candidate();
        let origin = s(&packet["continuity"]["origin_repository"]);
        run["identity"]["intake"]["repository"] = json!(origin);
        run["registry"] = serde_json::from_str(s(&packet["anchor_registry"])).unwrap();
        let original_run = packed(&run);
        let original_bundle = bundle(&run, Some(3), &audit).unwrap();
        let mut api = PaperApi::new();
        api.requested = origin.into();
        api.info["full_name"] = json!(origin);
        api.registry = run["registry"].clone();
        api.uncertain_update = true;
        assert!(matches!(
            propose(&mut api, &run, &audit),
            Err(Error::Uncertain(_))
        ));
        let writes = api.writes;
        let original_pr = api.pull.clone();
        let original_head = api.head.clone();
        migrated(&mut api, &packet);
        let recovered = captured_propose(&mut api, &run, &audit, &packet).unwrap();
        assert_eq!(recovered["number"], 3);
        assert_eq!(recovered["url"], original_pr.as_ref().unwrap()["html_url"]);
        assert_ne!(api.head, original_head);
        assert_eq!(
            api.parents[api.head.as_ref().unwrap()],
            json!([original_head, packet["checked_revision"]])
        );
        assert!(api.writes > writes);
        let writes = api.writes;
        assert_eq!(
            captured_propose(&mut api, &run, &audit, &packet).unwrap(),
            recovered
        );
        assert_eq!(api.writes, writes);
        assert_eq!(packed(&run), original_run);
        assert_eq!(bundle(&run, Some(3), &audit).unwrap(), original_bundle);
    }
    #[test]
    fn migrated_maintenance_rejects_missing_expired_foreign_or_unadmitted_navigation_before_writes()
    {
        let packet = location_packet();
        let (mut run, audit) = candidate();
        run["identity"]["intake"]["repository"] = packet["continuity"]["origin_repository"].clone();
        run["registry"] = serde_json::from_str(s(&packet["anchor_registry"])).unwrap();
        for failure in ["missing", "expired", "foreign", "unadmitted"] {
            let mut api = PaperApi::new();
            api.requested = s(&run["identity"]["intake"]["repository"]).into();
            api.registry = run["registry"].clone();
            migrated(&mut api, &packet);
            if failure == "foreign" {
                api.info["id"] = json!(999);
            }
            if failure == "unadmitted" {
                api.continuity = None;
            }
            let result = propose_using(
                &mut api,
                &run,
                &audit,
                |requested, registry, provider, revision, installed| {
                    if failure == "missing" {
                        return Err(Error::Dependency("missing scoped source credential".into()));
                    }
                    if failure == "expired" {
                        return Err(Error::Invalid(
                            "owning location authentication rejected expired credential".into(),
                        ));
                    }
                    RepositoryOrigin::captured(
                        requested, registry, provider, revision, installed, &packet,
                    )
                },
            );
            assert!(result.is_err(), "{failure}");
            assert_eq!(api.writes, 0, "{failure}");
        }
    }

    #[test]
    fn new_migrated_maintenance_uses_current_base_and_preserves_continuity_and_original_packets() {
        let packet = location_packet();
        let (mut run, audit) = candidate();
        run["identity"]["intake"]["repository"] = packet["continuity"]["origin_repository"].clone();
        run["registry"] = serde_json::from_str(s(&packet["anchor_registry"])).unwrap();
        run["candidate_registry"]["repository"] = run["registry"]["repository"].clone();
        let original = packed(&run);
        let mut api = PaperApi::new();
        api.requested = s(&run["registry"]["repository"]).into();
        api.registry = run["registry"].clone();
        migrated(&mut api, &packet);
        let outcome = captured_propose(&mut api, &run, &audit, &packet).unwrap();
        assert_eq!(
            outcome["url"],
            format!(
                "https://github.com/{}/pull/3",
                s(&packet["repository"]["full_name"])
            )
        );
        let entries = &api.trees[&api.commits[api.head.as_ref().unwrap()]];
        assert_eq!(
            entries[crate::paper_targets::CONTINUITY_PATH].1,
            blob_sha(s(&packet["merged_continuity"]).as_bytes())
        );
        assert_eq!(
            entries["lean/preparation/test/audit.json"].1,
            blob_sha(&audit)
        );
        let writes = api.writes;
        assert_eq!(
            captured_propose(&mut api, &run, &audit, &packet).unwrap(),
            outcome
        );
        assert_eq!(api.writes, writes);
        assert_eq!(packed(&run), original);
        api.registry["foreign_update"] = json!(true);
        migrated(&mut api, &packet);
        assert!(captured_propose(&mut api, &run, &audit, &packet).is_err());
        assert_eq!(api.writes, writes);
    }
}
