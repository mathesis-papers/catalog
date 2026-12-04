//! Reuse the protected repository's actual owner maintenance merge. Neither
//! author metadata, compiler output nor a successful proof is source admission.
use super::*;

fn owner_merge(
    repo: &str,
    branch: &str,
    number: u64,
    pr: &Value,
    permission: &Value,
    files: &[Value],
    id: &str,
) -> Result<()> {
    let actor = &pr["merged_by"];
    let repository_owner = permission["repository"]["full_name"] == repo
        && permission["repository"]["owner"]["type"] == "User"
        && permission["repository"]["owner"]["id"] == actor["id"]
        && permission["repository"]["owner"]["login"] == actor["login"];
    let maintainer = permission["user"]["id"] == actor["id"]
        && permission["user"]["login"] == actor["login"]
        && matches!(s(&permission["permission"]), "admin" | "maintain");
    ensure(
        pr["number"] == number
            && pr["merged"] == true
            && pr["base"]["repo"]["full_name"] == repo
            && pr["base"]["ref"] == branch
            && pr["html_url"] == format!("https://github.com/{repo}/pull/{number}")
            && revision(&pr["head"]["sha"])
            && revision(&pr["merge_commit_sha"])
            && actor["id"].as_u64().is_some_and(|n| n > 0)
            && actor["type"] == "User"
            && text(&actor["login"])
            && (repository_owner || maintainer)
            && ["proposal.json", "audit.json"].iter().all(|name| {
                files.iter().any(|file| {
                    file["filename"] == format!("lean/preparation/{id}/{name}")
                        && matches!(s(&file["status"]), "added" | "modified")
                })
            }),
        "source review requires the actual protected owner merge of the original preparation and audit",
    )
}

pub(super) fn authenticate(
    http: &Http,
    checkout: &Path,
    origin: &RepositoryOrigin,
    branch: &str,
    head: &str,
    registry: &Value,
    id: &str,
) -> Result<Value> {
    let repo = origin.current();
    harness_call(
        &harness()?,
        &["paper-source-review", local_path(checkout)?, head, id],
    )?;
    let target = &registry["targets"][id];
    let evidence = &target["review"]["evidence"];
    let number = evidence["owner_pull_request"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Invalid("missing protected owner source admission PR".into()))?;
    ensure(
        hash(&evidence["proposal_sha256"]) && hash(&evidence["audit_sha256"]),
        "missing original source review artifact hashes",
    )?;
    let pr = api(http, repo, &format!("pulls/{number}"))?;
    let actor = s(&pr["merged_by"]["login"]);
    ensure(
        matches(r"^[A-Za-z0-9-]{1,100}$", actor),
        "missing owner merge actor",
    )?;
    let metadata = api(http, repo, "")?;
    ensure(
        origin.provider_matches(&metadata),
        "source admission provider identity differs",
    )?;
    let permission = if metadata["full_name"] == repo
        && metadata["owner"]["type"] == "User"
        && metadata["owner"]["id"] == pr["merged_by"]["id"]
        && metadata["owner"]["login"] == actor
    {
        // Actual public owner identity, never an owner-name inference.
        json!({"repository":metadata})
    } else {
        api(http, repo, &format!("collaborators/{actor}/permission"))?
    };
    let mut files = Vec::new();
    for page in 1..=30 {
        let batch = api(
            http,
            repo,
            &format!("pulls/{number}/files?per_page=100&page={page}"),
        )?;
        let batch = batch
            .as_array()
            .ok_or_else(|| Error::Invalid("missing admission files".into()))?;
        files.extend_from_slice(batch);
        if batch.len() < 100 {
            break;
        }
        ensure(page < 30, "source admission files exceed bound")?;
    }
    ensure(
        origin.provider_matches(&pr["base"]["repo"]),
        "source admission belongs to another provider repository",
    )?;
    owner_merge(repo, branch, number, &pr, &permission, &files, id)?;
    git(
        checkout,
        &[
            "merge-base",
            "--is-ancestor",
            s(&pr["merge_commit_sha"]),
            head,
        ],
    )?;
    let admitted_head = s(&pr["head"]["sha"]);
    let original = raw(http, repo, admitted_head, REGISTRY)?
        .ok_or_else(|| Error::Invalid("missing original admission registry".into()))?;
    let original: Value = serde_json::from_slice(&original)?;
    ensure(
        exact_statement(&original["targets"][id], target)
            && original["targets"][id]["review"] == target["review"],
        "owner admission covers another source, proposition or review scope",
    )?;
    for (name, field) in [
        ("proposal.json", "proposal_sha256"),
        ("audit.json", "audit_sha256"),
    ] {
        let path = format!("lean/preparation/{id}/{name}");
        let bytes = raw(http, repo, admitted_head, &path)?.ok_or_else(|| {
            Error::Invalid("missing original admitted source-review artifact".into())
        })?;
        ensure(
            sha(&bytes) == s(&evidence[field]),
            "owner admitted different source review bytes",
        )?;
    }
    // paper-source-review has validated these exact packet hashes with
    // the native shared source/audit validator against the original Git source.
    Ok(
        json!({"kind":"protected-owner-maintenance-merge", "pull_url":format!("https://github.com/{}/pull/{number}", origin.origin()),
        "head":pr["head"]["sha"],"merge_commit":pr["merge_commit_sha"],"actor":pr["merged_by"],
        "authority":permission,"evidence":evidence}),
    )
}

/// The caller supplies the admitted row from the sealed discovery output.
/// Resolve the original preparation through that same actual owner PR. The
/// provider's bounded commit inventory identifies candidates; a separate Git
/// comparison establishes that the old packet commit is an ancestor of the
/// admitted head. Neither a PR description nor a proposed diff is authority.
pub(super) fn preceding_preparation(
    http: &Http,
    prepared: &Value,
    admitted: &Value,
    metadata: &Value,
    required_head: Option<&str>,
) -> Result<Option<String>> {
    let repo = s(&admitted["repository_url"])
        .strip_prefix("https://github.com/")
        .filter(|repo| repository(repo))
        .ok_or_else(|| Error::Invalid("invalid admitted preparation repository".into()))?;
    preceding_preparation_with(
        prepared,
        admitted,
        repo,
        metadata,
        required_head,
        |path| api(http, repo, path),
        |revision, path| raw(http, repo, revision, path),
    )
}

fn packet_matches(
    id: &str,
    revision: &str,
    target: &Value,
    evidence: &Value,
    raw_at: &mut impl FnMut(&str, &str) -> Result<Option<Vec<u8>>>,
) -> Result<bool> {
    for (path, digest) in [
        (format!("lean/targets/{id}/Target.lean"), target),
        (
            format!("lean/preparation/{id}/proposal.json"),
            &evidence["proposal_sha256"],
        ),
        (
            format!("lean/preparation/{id}/audit.json"),
            &evidence["audit_sha256"],
        ),
    ] {
        if !raw_at(revision, &path)?.is_some_and(|bytes| sha(&bytes) == s(digest)) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn preceding_preparation_with(
    prepared: &Value,
    admitted: &Value,
    repo: &str,
    metadata: &Value,
    required_head: Option<&str>,
    mut get: impl FnMut(&str) -> Result<Value>,
    mut raw_at: impl FnMut(&str, &str) -> Result<Option<Vec<u8>>>,
) -> Result<Option<String>> {
    let owner = &admitted["admission"]["owner_admission"];
    let evidence = &owner["evidence"];
    let number = evidence["owner_pull_request"]
        .as_u64()
        .filter(|number| *number > 0)
        .ok_or_else(|| Error::Invalid("missing inherited owner admission".into()))?;
    let id = s(&admitted["id"]);
    let head = s(&owner["head"]);
    full_sha(head)?;
    if let Some(required_head) = required_head {
        full_sha(required_head)?;
    }
    full_sha(s(&owner["merge_commit"]))?;
    let pr = get(&format!("pulls/{number}"))?;
    let origin = s(&prepared["repository"]["origin"]);
    let repository_id = &prepared["repository"]["id"];
    ensure(
        metadata["full_name"] == repo
            && metadata["id"] == *repository_id
            && metadata["private"] == false
            && metadata["archived"] == false
            && pr["number"] == number
            && pr["merged"] == true
            && pr["base"]["repo"]["full_name"] == repo
            && pr["base"]["repo"]["id"] == *repository_id
            && pr["base"]["ref"] == metadata["default_branch"]
            && pr["head"]["sha"] == head
            && pr["merge_commit_sha"] == owner["merge_commit"]
            && owner["pull_url"] == format!("https://github.com/{origin}/pull/{number}")
            && owner["actor"]["id"].as_u64().is_some_and(|id| id > 0)
            && ["id", "login", "type"]
                .iter()
                .all(|key| pr["merged_by"][*key] == owner["actor"][*key]),
        "owner admission history no longer matches the sealed receipt",
    )?;
    let count = pr["commits"]
        .as_u64()
        .filter(|count| (1..=250).contains(count))
        .ok_or_else(|| {
            Error::Invalid(
                "owner admission commit inventory is unavailable or exceeds bound".into(),
            )
        })? as usize;
    let mut commits = BTreeSet::new();
    for page in 1..=count.div_ceil(100) {
        let batch = get(&format!("pulls/{number}/commits?per_page=100&page={page}"))?;
        let batch = batch
            .as_array()
            .ok_or_else(|| Error::Invalid("invalid owner admission commit inventory".into()))?;
        ensure(
            batch.len() == (count - (page - 1) * 100).min(100),
            "incomplete owner admission commit inventory",
        )?;
        for commit in batch {
            let revision = s(&commit["sha"]);
            full_sha(revision)?;
            ensure(
                commits.insert(revision.to_owned()),
                "duplicate owner admission commit",
            )?;
        }
    }
    ensure(
        commits.len() == count && commits.contains(head),
        "owner admission commit inventory omits the admitted head",
    )?;
    let final_registry: Value = serde_json::from_slice(
        &raw_at(head, REGISTRY)?
            .ok_or_else(|| Error::Invalid("admitted owner registry unavailable".into()))?,
    )?;
    let final_target = &final_registry["targets"][id];
    ensure(
        final_registry["repository"] == origin
            && final_registry["branch"] == metadata["default_branch"]
            && final_registry["environment"] == admitted["environment"]
            && final_target["target_digest"] == admitted["target_sha256"]
            && final_target["review"]["evidence"] == *evidence
            && packet_matches(id, head, &admitted["target_sha256"], evidence, &mut raw_at)?,
        "final owner preparation differs from the sealed admission evidence",
    )?;
    let original_evidence = &prepared["provenance"];
    for candidate in commits.iter().filter(|candidate| {
        candidate.as_str() != head
            && required_head.is_none_or(|required| candidate.as_str() == required)
    }) {
        if !packet_matches(
            id,
            candidate,
            &prepared["target"]["sha256"],
            original_evidence,
            &mut raw_at,
        )? {
            continue;
        }
        let Some(bytes) = raw_at(candidate, REGISTRY)? else {
            continue;
        };
        let registry: Value = serde_json::from_slice(&bytes)?;
        let old_target = &registry["targets"][id];
        let old_evidence = &old_target["review"]["evidence"];
        if registry["repository"] != final_registry["repository"]
            || registry["branch"] != final_registry["branch"]
            || registry["environment"] != final_registry["environment"]
            || ["kind", "source", "request_alias"]
                .iter()
                .any(|field| old_target[*field] != final_target[*field])
            || old_target["target_digest"] != prepared["target"]["sha256"]
            || old_evidence["owner_pull_request"] != number
            || old_evidence["proposal_sha256"] != original_evidence["proposal_sha256"]
            || old_evidence["audit_sha256"] != original_evidence["audit_sha256"]
        {
            continue;
        }
        let comparison = get(&format!("compare/{candidate}...{head}"))?;
        if comparison["status"] == "ahead"
            && comparison["behind_by"] == 0
            && comparison["merge_base_commit"]["sha"] == candidate.as_str()
            && comparison["base_commit"]["sha"] == candidate.as_str()
        {
            return Ok(Some(candidate.clone()));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_preparation_requires_complete_owner_history_and_exact_ancestor_packets() {
        let repo = "fixture/paper";
        let old = "a".repeat(40);
        let head = "b".repeat(40);
        let merge = "c".repeat(40);
        let id = "result";
        let old_target = b"original Lean";
        let old_proposal = b"original proposal";
        let old_audit = b"original audit";
        let final_target = b"corrected Lean";
        let final_proposal = b"corrected proposal";
        let final_audit = b"corrected audit";
        let environment = json!({"lean_toolchain":"fixture"});
        let original_evidence = json!({"owner_pull_request":1,"proposal_sha256":sha(old_proposal),"audit_sha256":sha(old_audit)});
        let final_evidence = json!({"owner_pull_request":1,"proposal_sha256":sha(final_proposal),"audit_sha256":sha(final_audit)});
        let actor = json!({"id":123,"login":"owner","type":"User"});
        let prepared = json!({"repository":{"id":456,"origin":repo},"target":{"sha256":sha(old_target)},"provenance":original_evidence});
        let admitted = json!({"id":id,"environment":environment,"target_sha256":sha(final_target),"admission":{"owner_admission":{"head":head,"merge_commit":merge,"pull_url":format!("https://github.com/{repo}/pull/1"),"actor":actor,"evidence":final_evidence}}});
        let registry = |target: &[u8], evidence: &Value| json!({"repository":repo,"branch":"main","environment":environment,"targets":{(id):{"source":{"path":"note.tex","sha256":"d".repeat(64)},"kind":"written-result","target_digest":sha(target),"review":{"evidence":evidence}}}});
        let mut facts = BTreeMap::from([
            (
                "".to_owned(),
                json!({"id":456,"full_name":repo,"default_branch":"main","private":false,"archived":false}),
            ),
            (
                "pulls/1".to_owned(),
                json!({"number":1,"merged":true,"base":{"repo":{"id":456,"full_name":repo},"ref":"main"},"head":{"sha":head},"merge_commit_sha":merge,"merged_by":actor,"commits":2}),
            ),
            (
                "pulls/1/commits?per_page=100&page=1".to_owned(),
                json!([{"sha":old},{"sha":head}]),
            ),
            (
                format!("compare/{old}...{head}"),
                json!({"status":"ahead","behind_by":0,"base_commit":{"sha":old},"merge_base_commit":{"sha":old}}),
            ),
        ]);
        let mut packets = BTreeMap::new();
        for (revision, target, proposal, audit, evidence) in [
            (
                &old,
                old_target.as_slice(),
                old_proposal.as_slice(),
                old_audit.as_slice(),
                &original_evidence,
            ),
            (
                &head,
                final_target.as_slice(),
                final_proposal.as_slice(),
                final_audit.as_slice(),
                &final_evidence,
            ),
        ] {
            for (path, bytes) in [
                (format!("lean/targets/{id}/Target.lean"), target.to_vec()),
                (
                    format!("lean/preparation/{id}/proposal.json"),
                    proposal.to_vec(),
                ),
                (format!("lean/preparation/{id}/audit.json"), audit.to_vec()),
                (REGISTRY.to_owned(), packed(&registry(target, evidence))),
            ] {
                packets.insert((revision.clone(), path), bytes);
            }
        }
        let verify = |facts: &BTreeMap<String, Value>,
                      packets: &BTreeMap<(String, String), Vec<u8>>,
                      required_head: Option<&str>| {
            preceding_preparation_with(
                &prepared,
                &admitted,
                repo,
                &facts[""],
                required_head,
                |path| {
                    facts
                        .get(path)
                        .cloned()
                        .ok_or_else(|| Error::Dependency("provider unavailable".into()))
                },
                |revision, path| {
                    Ok(packets
                        .get(&(revision.to_owned(), path.to_owned()))
                        .cloned())
                },
            )
        };
        assert_eq!(verify(&facts, &packets, None).unwrap(), Some(old.clone()));
        assert_eq!(
            verify(&facts, &packets, Some(&old)).unwrap(),
            Some(old.clone())
        );
        let inventory = "pulls/1/commits?per_page=100&page=1";
        let actual_pr = facts["pulls/1"].clone();
        let actual_inventory = facts[inventory].clone();
        let other = "e".repeat(40);
        facts.get_mut("pulls/1").unwrap()["commits"] = json!(3);
        facts.insert(
            inventory.to_owned(),
            json!([{"sha":other},{"sha":old},{"sha":head}]),
        );
        assert!(verify(&facts, &packets, Some(&other)).unwrap().is_none());
        assert_eq!(verify(&facts, &packets, None).unwrap(), Some(old.clone()));
        facts.insert(inventory.into(), actual_inventory);
        for (field, change) in [("/number", json!(2)), ("/base/repo/id", json!(789))] {
            let mut drift = actual_pr.clone();
            *drift.pointer_mut(field).unwrap() = change;
            facts.insert("pulls/1".into(), drift);
            assert!(verify(&facts, &packets, Some(&old)).is_err());
        }
        facts.insert("pulls/1".into(), actual_pr);
        // Matching packet bytes in the PR listing without ancestry cannot
        // inherit final admission. Missing history also retains the original.
        let compare = format!("compare/{old}...{head}");
        let actual = facts[&compare].clone();
        facts.get_mut(&compare).unwrap()["behind_by"] = json!(1);
        assert!(verify(&facts, &packets, Some(&old)).unwrap().is_none());
        facts.remove(&compare);
        assert!(verify(&facts, &packets, Some(&old)).is_err());
        facts.insert(compare, actual);
        let inventory = "pulls/1/commits?per_page=100&page=1";
        let actual = facts[inventory].clone();
        facts.insert(inventory.to_owned(), json!([{"sha":head}]));
        assert!(verify(&facts, &packets, Some(&old)).is_err());
        facts.insert(inventory.to_owned(), actual);
        for name in ["proposal.json", "audit.json"] {
            let key = (old.clone(), format!("lean/preparation/{id}/{name}"));
            let original = packets.remove(&key).unwrap();
            assert!(verify(&facts, &packets, Some(&old)).unwrap().is_none());
            packets.insert(key, original);
        }
        let key = (old.clone(), REGISTRY.to_owned());
        let original = packets[&key].clone();
        for (field, value) in [
            ("kind", json!("open-question")),
            ("source", json!({"path":"different.tex"})),
        ] {
            let mut wrong = registry(old_target, &original_evidence);
            wrong["targets"][id][field] = value;
            packets.insert(key.clone(), packed(&wrong));
            assert!(verify(&facts, &packets, Some(&old)).unwrap().is_none());
        }
        packets.insert(key, original);
        packets.remove(&(head.clone(), format!("lean/targets/{id}/Target.lean")));
        assert!(verify(&facts, &packets, Some(&old)).is_err());
    }

    #[test]
    fn author_labels_elaboration_and_proof_success_do_not_authenticate_source_review() {
        let repo = "independent-author/paper";
        let pr = json!({"number":7,"merged":true,"base":{"repo":{"full_name":repo},"ref":"main"},
            "head":{"sha":"a".repeat(40)},"merge_commit_sha":"b".repeat(40),
            "html_url":format!("https://github.com/{repo}/pull/7"),
            "merged_by":{"id":123,"login":"owner","type":"User"}});
        let permission = json!({"permission":"maintain","user":{"id":123,"login":"owner"}});
        let files = vec![
            json!({"filename":"lean/preparation/example/proposal.json","status":"added"}),
            json!({"filename":"lean/preparation/example/audit.json","status":"added"}),
        ];
        owner_merge(repo, "main", 7, &pr, &permission, &files, "example").unwrap();
        owner_merge(repo, "main", 7, &pr, &json!({"repository":{"full_name":repo,"owner":{"type":"User","id":123,"login":"owner"}}}), &files, "example").unwrap();
        for (key, value) in [
            ("merged", json!(false)),
            (
                "merged_by",
                json!({"id":123,"login":"github-actions[bot]","type":"Bot"}),
            ),
            ("base", json!({"repo":{"full_name":repo},"ref":"other"})),
        ] {
            let mut changed = pr.clone();
            changed[key] = value;
            assert!(
                owner_merge(repo, "main", 7, &changed, &permission, &files, "example").is_err(),
                "{key}"
            );
        }
        for permission in [
            json!({"permission":"write","user":{"id":123,"login":"owner"}}),
            json!({"permission":"admin","user":{"id":999,"login":"owner"}}),
            Value::Null,
        ] {
            assert!(owner_merge(repo, "main", 7, &pr, &permission, &files, "example").is_err());
        }
        assert!(owner_merge(repo, "main", 7, &pr, &permission, &[], "example").is_err());
        assert!(owner_merge(repo, "main", 8, &pr, &permission, &files, "example").is_err());
    }
}
