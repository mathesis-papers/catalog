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

#[cfg(test)]
mod tests {
    use super::*;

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
