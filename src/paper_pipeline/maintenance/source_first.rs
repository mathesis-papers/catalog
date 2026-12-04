//! Recover the original draft owner PR from a checked source-first patch.
use super::*;

pub(in crate::paper_pipeline) fn advance(
    ledger: &mut Ledger<'_>,
    child: &mut Value,
    initial: &BTreeMap<String, Vec<u8>>,
    owner_base: impl FnOnce() -> Result<OwnerBase>,
) -> Result<()> {
    let intent = child["owner_handoff"]["intent"].clone();
    let repo = s(&intent["repository"]);
    let branch = s(&intent["branch"]);
    let id = s(&intent["target_id"]);
    let base = s(&intent["base_revision"]);
    let repository_id = &intent["repository_id"];
    let prefix = format!("/repos/{repo}");
    let name = format!("mathesis/source-{}", &s(&child["key"])[..32]);
    let owner = repo.split('/').next().unwrap();
    let info = ledger
        .api
        .call("GET", &prefix, None, false)?
        .ok_or_else(|| Error::Retryable("owner repository unavailable".into()))?;
    ensure(
        info["id"] == *repository_id
            && info["full_name"] == repo
            && info["default_branch"] == branch
            && info["private"] == false
            && info["archived"] == false,
        "original owner repository identity differs",
    )?;
    let pulls = call(
        ledger.api,
        "GET",
        &prefix,
        &format!("pulls?state=all&head={owner}:{name}&per_page=100"),
        None,
        false,
    )?
    .ok_or_else(|| Error::Retryable("owner maintenance PR inventory unavailable".into()))?;
    ensure(
        pulls.is_array() && arr(&pulls).len() <= 1,
        "ambiguous original owner maintenance PR",
    )?;
    let prior = child["owner_handoff"]["pull_request"].as_u64();
    let observed = arr(&pulls).first();
    if let Some(pr) = observed {
        let number = pr["number"].as_u64().filter(|number| *number > 0);
        let marker = format!("<!-- mathesis-paper-preparation:{} -->", s(&child["key"]));
        let head = s(&pr["head"]["sha"]);
        full_sha(head)?;
        ensure(
            child["owner_handoff"]["pull_attempted"] == true
                && child["owner_handoff"]["branch_attempted"] == true
                && number.is_some()
                && pr["html_url"]
                    == format!(
                        "https://github.com/{repo}/pull/{}",
                        number.unwrap_or_default()
                    )
                && s(&pr["body"]).contains(&marker)
                && pr["base"]["repo"]["id"] == *repository_id
                && pr["base"]["repo"]["full_name"] == repo
                && pr["base"]["ref"] == branch
                && pr["head"]["repo"]["id"] == *repository_id
                && pr["head"]["repo"]["full_name"] == repo
                && pr["head"]["ref"] == name
                && prior.is_none_or(|number| pr["number"] == number),
            "original owner PR binding differs",
        )?;
        let outcome = crate::curation::maintenance_outcome(pr);
        if outcome["state"] != "open" {
            ensure(
                (outcome["state"] == "merged" && child["owner_handoff"]["final_head"] == head)
                    || (outcome["state"] == "closed_unmerged"
                        && (child["owner_handoff"]["initial_head"] == head
                            || child["owner_handoff"]["final_head"] == head)),
                "closed owner PR head differs from the original checked revisions",
            )?;
            if child["owner_handoff"]["pull_request"] == pr["number"]
                && child["owner_handoff"]["observation"] == outcome
            {
                return Ok(());
            }
            child["owner_handoff"]["pull_request"] = pr["number"].clone();
            child["owner_handoff"]["observation"] = outcome;
            return ledger.save(child);
        }
    } else {
        ensure(
            prior.is_none() && child["owner_handoff"]["pull_attempted"] != true,
            "original owner PR creation is uncertain; recover the same PR without another POST",
        )?;
    }
    let (base_tree, base_entries) = tree(ledger.api, &prefix, base)?;
    ensure(
        base_tree == s(&intent["base_tree"]),
        "original owner base tree differs",
    )?;
    let ref_path = format!("git/ref/heads/{name}");
    let observed_ref = call(ledger.api, "GET", &prefix, &ref_path, None, true)?;
    // A completed final PATCH needs only exact readback. The protected base
    // may have advanced since the original write and must not be rebased here.
    if let (Some(pr), Some(number), Some(final_head)) = (
        observed,
        prior,
        child["owner_handoff"]["final_head"].as_str(),
    ) {
        if pr["head"]["sha"] == final_head {
            ensure(
                observed_ref
                    .as_ref()
                    .is_some_and(|reference| reference["object"]["sha"] == final_head),
                "original owner PR final head differs from its branch",
            )?;
            let (_, entries) = tree(ledger.api, &prefix, final_head)?;
            let files = bound_files(initial, &intent, number)?;
            ensure(
                entries == expected(&base_entries, &files),
                "original owner PR final tree differs from the complete checked patch",
            )?;
            return record_open(ledger, child, repo, number);
        }
    }
    let checked = owner_base()?;
    ensure(
        checked.provider_id == repository_id.as_u64().unwrap_or_default()
            && checked.revision == base
            && checked.tree == intent["base_tree"]
            && checked.checker == intent["harness_revision"],
        "current owner policy or base differs from the original checked intent",
    )?;
    let head_ref = call(
        ledger.api,
        "GET",
        &prefix,
        &format!("branches/{}", urlpart(branch)),
        None,
        false,
    )?
    .ok_or_else(|| Error::Retryable("owner protected branch unavailable".into()))?;
    ensure(
        head_ref["protected"] == true && head_ref["commit"]["sha"] == base,
        "protected owner branch advanced since staging; retain original draft intent",
    )?;
    let head = match observed_ref {
        Some(reference) => {
            let head = s(&reference["object"]["sha"]);
            full_sha(head)?;
            head.to_owned()
        }
        None => {
            ensure(observed.is_none() && child["owner_handoff"]["branch_attempted"] != true,
                "original owner branch creation is uncertain; recover the same branch without another POST")?;
            let head = commit(ledger.api, &prefix, base, &base_tree, initial)?;
            child["owner_handoff"]["branch_attempted"] = json!(true);
            child["owner_handoff"]["initial_head"] = json!(head);
            ledger.save(child)?;
            call(
                ledger.api,
                "POST",
                &prefix,
                "git/refs",
                Some(&json!({"ref":format!("refs/heads/{name}"),"sha":head})),
                false,
            )?;
            head
        }
    };
    let (head_tree, entries) = tree(ledger.api, &prefix, &head)?;
    let is_initial = entries == expected(&base_entries, initial);
    let number = if let Some(pr) = observed {
        ensure(
            pr["head"]["sha"] == head,
            "original owner PR head differs from its branch",
        )?;
        pr["number"].as_u64()
    } else {
        ensure(
            is_initial && child["owner_handoff"]["initial_head"] == head,
            "existing owner branch differs from the original checked draft",
        )?;
        child["owner_handoff"]["pull_attempted"] = json!(true);
        ledger.save(child)?;
        let pr = call(
            ledger.api,
            "POST",
            &prefix,
            "pulls",
            Some(&json!({
                "title":format!("Prepare paper target {id}"),"head":name,"base":branch,"draft":true,
                "body":owner_body(s(&child["key"]), &intent["selection"])
            })),
            false,
        )?
        .ok_or_else(|| Error::Retryable("original owner PR response unavailable".into()))?;
        ensure(
            pr["head"]["ref"] == name
                && pr["head"]["sha"] == head
                && pr["base"]["ref"] == branch
                && pr["base"]["repo"]["id"] == *repository_id,
            "created owner PR differs from the original protected draft",
        )?;
        pr["number"].as_u64()
    };
    let number = number
        .filter(|number| *number > 0)
        .ok_or_else(|| Error::Invalid("actual owner maintenance PR number missing".into()))?;
    if child["owner_handoff"]["pull_request"] != number {
        child["owner_handoff"]["pull_request"] = json!(number);
        ledger.save(child)?;
    }
    let files = bound_files(initial, &intent, number)?;
    if entries != expected(&base_entries, &files) {
        ensure(
            is_initial && child["owner_handoff"]["initial_head"] == head,
            "owner amended the original draft branch; preserve its actual history",
        )?;
        let revision = match child["owner_handoff"]["final_head"].as_str() {
            Some(revision) => {
                let (_, final_entries) = tree(ledger.api, &prefix, revision)?;
                ensure(
                    final_entries == expected(&base_entries, &files),
                    "saved owner final revision changed",
                )?;
                revision.to_owned()
            }
            None => {
                let revision = commit(ledger.api, &prefix, &head, &head_tree, &files)?;
                child["owner_handoff"]["final_head"] = json!(revision);
                ledger.save(child)?;
                revision
            }
        };
        // A retry after a lost response observes the final bundle as-is.
        call(
            ledger.api,
            "PATCH",
            &prefix,
            &format!("git/refs/heads/{name}"),
            Some(&json!({"sha":revision,"force":false})),
            false,
        )?;
    } else {
        ensure(
            child["owner_handoff"]["final_head"] == head,
            "original owner branch differs from its checked final revision",
        )?;
    }
    record_open(ledger, child, repo, number)
}

fn bound_files(
    initial: &BTreeMap<String, Vec<u8>>,
    intent: &Value,
    number: u64,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = initial.clone();
    let registry_path = crate::paper_targets::REGISTRY;
    let mut registry: Value = serde_json::from_slice(&files[registry_path])?;
    let evidence = &intent["original_evidence"];
    whole::owner_stage::bind_candidate(
        &mut registry,
        s(&intent["target_id"]),
        Some(number),
        s(&evidence["proposal_sha256"]),
        s(&evidence["audit_sha256"]),
    )?;
    files.insert(registry_path.into(), packed(&registry));
    Ok(files)
}

fn record_open(ledger: &mut Ledger<'_>, child: &mut Value, repo: &str, number: u64) -> Result<()> {
    let observation = json!({"state":"awaiting_owner_admission",
        "url":format!("https://github.com/{repo}/pull/{number}"),"proof_credit":false});
    if child["owner_handoff"]["observation"] == observation {
        return Ok(());
    }
    child["owner_handoff"]["observation"] = observation;
    ledger.save(child)
}

fn owner_body(key: &str, selection: &Value) -> String {
    let reason = s(&selection["reason"]);
    let dependencies = arr(&selection["dependencies"])
        .iter()
        .map(s)
        .collect::<Vec<_>>()
        .join(", ");
    // Code indentation keeps source-derived text from becoming Markdown
    // links, mentions, or closing keywords on the owner repository.
    let mut details = format!(
        "\n\n### Audited candidate selection\n\n    Priority {}\n",
        selection["priority"]
    );
    if !dependencies.is_empty() {
        details.push_str(&format!("    Dependencies {dependencies}\n"));
    }
    for line in reason.lines() {
        let line: String = line.chars().filter(|c| !c.is_control()).collect();
        details.push_str(&format!("    {line}\n"));
    }
    format!("{}{}", draft_body(key), details)
}
