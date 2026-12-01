//! Paper-owner maintenance uses the existing authenticated GitHub transport.
//! The content-addressed branch and actual PR are recovery handles. No merge,
//! approval, shared-request registration or credit authority lives here.
use super::*;
type Entries = BTreeMap<String, (String, String)>;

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
    let commit=call(api,"POST",prefix,"git/commits",Some(&json!({"message":"Prepare exact paper target and independent source audit","tree":tree["sha"],"parents":[parent]})),false)?.unwrap();
    full_sha(s(&commit["sha"]))?;
    Ok(s(&commit["sha"]).into())
}

pub(super) fn propose(api: &mut dyn Api, run: &Value, audit: &[u8]) -> Result<Value> {
    let input = &run["identity"]["intake"];
    let repo = s(&input["repository"]);
    let prefix = format!("/repos/{repo}");
    let info = api.call("GET", &prefix, None, false)?.unwrap();
    ensure(
        info["full_name"] == repo
            && info["default_branch"] == input["branch"]
            && info["private"] == false
            && info["archived"] == false,
        "paper maintenance requires its public active protected origin",
    )?;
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
            pr["base"]["repo"]["full_name"] == repo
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
    let initial = bundle(run, None, audit)?;
    let path = format!("git/ref/heads/{branch}");
    let reference = call(api, "GET", &prefix, &path, None, true)?;
    let mut head = if let Some(reference) = reference {
        s(&reference["object"]["sha"]).to_owned()
    } else {
        let head = commit(api, &prefix, base, &base_tree, &initial)?;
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
            entries == expected(&base_entries, &initial),
            "existing preparation branch differs; preserve it",
        )?;
        call(api,"POST",&prefix,"pulls",Some(&json!({"title":format!("Prepare paper target {}",s(&input["target_id"])),
            "head":branch,"base":input["branch"],"draft":true,
            "body":format!("Complete immutable source, original preparation and separate substantive audit. Review every source clause and nonvacuity argument. Existing pinned paper maintenance CI must elaborate the exact statement; owner acceptance is this protected PR's merge. This grants no proof receipt or credit. Mark ready for review after inspecting the completed packets.\n\n<!-- mathesis-paper-preparation:{} -->",s(&run["key"]))})),false)?.unwrap()
    };
    let number = pr["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Invalid("missing actual maintenance PR number".into()))?;
    ensure(
        pr["base"]["repo"]["full_name"] == repo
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
    if entries != expected(&base_entries, &final_files) {
        ensure(
            entries == expected(&base_entries, &initial),
            "owner branch has unrelated edits; do not overwrite",
        )?;
        let next = commit(api, &prefix, &head, &head_tree, &final_files)?;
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
    /// Synthetic GitHub transport, not an owner/Lean/credit attestation.
    struct PaperApi {
        commits: BTreeMap<String, String>,
        trees: BTreeMap<String, Entries>,
        head: Option<String>,
        pull: Option<Value>,
        writes: usize,
        uncertain_update: bool,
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
            let prefix = "/repos/fixture/paper";
            if method != "GET" {
                self.writes += 1;
            }
            if path == prefix {
                assert_eq!(method, "GET");
                return Ok(Some(
                    json!({"full_name":"fixture/paper","default_branch":"main","private":false,"archived":false}),
                ));
            }
            let path = path.strip_prefix(&format!("{prefix}/")).unwrap();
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
                return Ok(Some(json!({"sha":id})));
            }
            if method == "POST" && path == "git/refs" {
                self.head = Some(s(&body["sha"]).into());
                return Ok(Some(json!({})));
            }
            if method == "POST" && path == "pulls" {
                assert_eq!(body["draft"], true);
                let pull = json!({"number":3,"state":"open","merged":false,"merged_at":null,"html_url":"https://github.com/fixture/paper/pull/3",
                    "head":{"ref":body["head"],"sha":self.head},"base":{"ref":"main","repo":{"full_name":"fixture/paper"}}});
                self.pull = Some(pull.clone());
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
    }
    fn candidate() -> (Value, Vec<u8>) {
        let audit = b"{\"original\":\"synthetic audit transport bytes\"}\n".to_vec();
        let proposal =
            json!({"target":{"lean":"import Mathlib\ndef wishpool_target_prop : Prop := True\n"}});
        let run = json!({"key":"a".repeat(64),"identity":{"intake":{"repository":"fixture/paper","branch":"main","base_revision":"b".repeat(40),"target_id":"test"}},
            "validation":{"state":"awaiting_pinned_elaboration_and_owner_review"},"audit":{"disposition":"supported"},"audit_sha256":sha(&audit),
            "proposal":proposal,"proposal_sha256":sha(&packed(&proposal)),"candidate_registry":{"targets":{"test":{"state":"ready","review":{}}}}});
        (run, audit)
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
}
