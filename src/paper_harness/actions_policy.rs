//! Repository-local event permission for the exact protected native pair.
//! No inherited/owner policy is edited, and uncertain writes are never replayed.
use super::*;

pub const MARKER: &str = ".mathesis/paper-harness-actions-policy.json";
const SCHEMA: &str = "mathesis.paper-harness-actions-policy.v1";
const WORKFLOWS: [&str; 2] = [
    ".github/workflows/paper-proof.yml",
    ".github/workflows/paper-publish.yml",
];

pub(crate) fn desired() -> Value {
    json!({"name":"Mathesis native paper workflow events","enforcement":"active",
        "conditions":{"workflow_path":{"include":WORKFLOWS,"exclude":[]}},
        "rules":[{"type":"restrict_action_events","parameters":{"allowed_events":[
            "pull_request_target","push","workflow_dispatch","workflow_run"]}}]})
}

fn semantic(policy: &Value) -> Value {
    let mut projected = json!({"enforcement":policy["enforcement"],
        "conditions":policy["conditions"],"rules":policy["rules"]});
    for path in [
        "/conditions/workflow_path/include",
        "/conditions/workflow_path/exclude",
        "/rules/0/parameters/allowed_events",
    ] {
        if let Some(values) = projected.pointer_mut(path).and_then(Value::as_array_mut) {
            values.sort_by_key(|value| value.as_str().unwrap_or("").to_owned());
        }
    }
    projected
}

fn unrelated(policy: &Value) -> bool {
    if policy["enforcement"] == "disabled" {
        return true;
    }
    let include = &policy["conditions"]["workflow_path"]["include"];
    include.as_array().is_some_and(|paths| {
        !paths.is_empty()
            && paths.len() <= 100
            && paths.iter().all(|path| {
                let path = s(path);
                matches(r"^\.github/workflows/[A-Za-z0-9_.-]+\.ya?ml$", path)
                    && !WORKFLOWS.contains(&path)
            })
    })
}

pub(crate) fn existing(api: &mut dyn Api, repo: &str) -> Result<Option<Value>> {
    let prefix = format!("/repos/{ORG}/{repo}/actions/policies");
    let mut seen = std::collections::BTreeSet::new();
    let mut count = None;
    let mut matching = None;
    for page in 1..=10 {
        let response = api
            .call(
                "GET",
                &format!("{prefix}?has_parents=true&per_page=100&page={page}"),
                None,
                false,
            )?
            .ok_or_else(|| Error::Retryable("paper Actions policy inventory unavailable".into()))?;
        let total = response["total_count"]
            .as_u64()
            .filter(|count| *count <= 1000)
            .ok_or_else(|| {
                Error::Invalid("paper Actions policy inventory exceeds its bound".into())
            })?;
        ensure(
            count.is_none_or(|prior| prior == total),
            "paper Actions policy inventory changed during pagination",
        )?;
        count = Some(total);
        let rows = response["policies"]
            .as_array()
            .filter(|rows| rows.len() <= 100)
            .ok_or_else(|| Error::Invalid("invalid paper Actions policy page".into()))?;
        for row in rows {
            let id = row["id"].as_u64().filter(|id| *id > 0).ok_or_else(|| {
                Error::Invalid("paper Actions policy has no provider identity".into())
            })?;
            ensure(seen.insert(id), "duplicate paper Actions policy identity")?;
            ensure(
                row["source_type"] == "Repository" && row["source"] == format!("{ORG}/{repo}"),
                "inherited or unknown Actions policy requires owner review; no settings changed",
            )?;
            let policy = api
                .call("GET", &format!("{prefix}/{id}"), None, false)?
                .ok_or_else(|| Error::Retryable("paper Actions policy disappeared".into()))?;
            ensure(
                policy["id"] == id
                    && policy["source_type"] == row["source_type"]
                    && policy["source"] == row["source"]
                    && policy["target"] == "actions",
                "paper Actions policy provider identity changed",
            )?;
            if semantic(&policy) == semantic(&desired()) {
                ensure(
                    matching.replace(policy).is_none(),
                    "duplicate native paper Actions policies require owner review",
                )?;
            } else {
                ensure(unrelated(&policy),
                    "existing stricter or unknown Actions policy requires owner review; no settings changed")?;
            }
        }
        ensure(
            seen.len() as u64 <= total,
            "paper Actions policy count differs",
        )?;
        if seen.len() as u64 == total {
            return Ok(matching);
        }
        ensure(
            rows.len() == 100,
            "incomplete paper Actions policy inventory",
        )?;
    }
    Err(Error::Invalid(
        "paper Actions policy pagination exceeds bound".into(),
    ))
}

fn authenticate(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    info: &Value,
    work: &str,
    revision: &str,
    actor: u64,
) -> Result<Bootstrap> {
    ensure(
        actor > 0
            && remote.branch == "main"
            && info["default_branch"] == "main"
            && info["id"].as_u64().is_some_and(|id| id > 0)
            && info["full_name"] == format!("{ORG}/{repo}")
            && info["private"] == false
            && info["archived"] == false,
        "native Actions policy requires the authenticated public paper and default branch",
    )?;
    let marker = remote.entries.get(super::MARKER).ok_or_else(|| {
        Error::Invalid("native Actions policy requires its original bootstrap receipt".into())
    })?;
    ensure(
        marker["type"] == "blob" && marker["mode"] == "100644",
        "paper bootstrap receipt mode changed",
    )?;
    let bytes = api.blob(repo, marker)?;
    let record: Value = serde_json::from_slice(&bytes)?;
    ensure(
        record["schema"] == super::SCHEMA
            && record["harness_revision"] == revision
            && record["manuscript"]["work"] == work
            && record["manuscript"]["repository"] == format!("{ORG}/{repo}"),
        "paper bootstrap origin or admitted harness differs; owner review required",
    )?;
    let bootstrap = Bootstrap::for_manuscript(
        record["manuscript"].clone(),
        &format!("{ORG}/{repo}"),
        revision,
    )?;
    ensure(
        bytes == packed(&bootstrap.record),
        "paper bootstrap differs from the admitted native installer",
    )?;
    ensure(
        bootstrap.preserve_remote(api, repo, remote, info, false)?,
        "paper native bundle is not installed",
    )?;
    protection::authenticate_installed(&bootstrap, api, repo, remote, actor)?;
    Ok(bootstrap)
}

fn fact(policy: &Value, intent: &Value) -> Value {
    json!({"state":"verified","observation":"provider_readback","policy_id":policy["id"],
        "provider_repository_id":intent["provider_repository_id"],
        "bootstrap_sha256":intent["bootstrap_sha256"],"workflow_sha256":intent["workflow_sha256"],
        "policy":policy,"proof_credit":false})
}

/// Called only over the ordinary publisher's mapped current paper. An original
/// native receipt is mandatory, including for the pre-policy cutover cohort.
pub(crate) fn reconcile(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    info: &Value,
    work: &str,
    revision: &str,
) -> Result<Option<Value>> {
    if !remote.entries.contains_key(super::MARKER) {
        return Ok(None);
    }
    let actor = api.publisher_app_actor()?;
    let bootstrap = authenticate(api, repo, remote, info, work, revision, actor)?;
    let workflows: serde_json::Map<String, Value> = WORKFLOWS
        .into_iter()
        .map(|path| (path.into(), json!(sha(&bootstrap.bundle[path]))))
        .collect();
    let intent = json!({"schema":SCHEMA,"state":"create_attempted",
        "repository":format!("{ORG}/{repo}"),"provider_repository_id":info["id"],"app_actor":actor,
        "bootstrap_sha256":digest(&bootstrap.record),"harness_revision":revision,
        "workflow_sha256":workflows,"policy":desired()});
    let policy = existing(api, repo)?;
    if let Some(marker) = remote.entries.get(MARKER) {
        ensure(
            marker["type"] == "blob"
                && marker["mode"] == "100644"
                && api.blob(repo, marker)? == packed(&intent),
            "original paper Actions intent differs; retain its existing owner settings",
        )?;
        let policy = policy.ok_or_else(|| Error::Uncertain(
            "original paper Actions policy creation remains uncertain; inspect intent without another POST".into()))?;
        return Ok(Some(fact(&policy, &intent)));
    }
    if let Some(policy) = policy {
        return Ok(Some(fact(&policy, &intent))); // Observed owner policy, no creation claim or writes.
    }
    let mut nonce = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce)
        .map_err(|_| Error::Dependency("paper Actions intent entropy unavailable".into()))?;
    let receipt = api.sync(
        repo,
        &BTreeMap::from([(MARKER.into(), packed(&intent))]),
        &|path| path == MARKER,
        &format!(
            "Record native paper Actions policy intent\n\nTransition: {}",
            sha(&nonce)
        ),
        Some(remote.clone()),
        &BTreeMap::new(),
    )?;
    let current = api.state(repo)?;
    ensure(
        current.parent == receipt["after"]
            && current.entries.get(MARKER).is_some_and(|entry| {
                entry["sha"] == blob_sha(&packed(&intent))
                    && entry["type"] == "blob"
                    && entry["mode"] == "100644"
            }),
        "paper Actions intent or branch advanced before its one settings request",
    )?;
    let fresh = api
        .repo(repo, false)?
        .ok_or_else(|| Error::Retryable("paper repository disappeared".into()))?;
    ensure(
        fresh["id"] == info["id"],
        "paper provider identity changed before Actions policy",
    )?;
    authenticate(api, repo, &current, &fresh, work, revision, actor)?;
    if existing(api, repo)?.is_none() {
        api.call(
            "POST",
            &format!("/repos/{ORG}/{repo}/actions/policies"),
            Some(&desired()),
            false,
        )?;
    }
    let policy = existing(api, repo)?.ok_or_else(|| {
        Error::Uncertain(
            "native paper Actions policy is not yet visible; retain original intent".into(),
        )
    })?;
    let final_state = api.state(repo)?;
    let final_info = api.repo(repo, false)?.ok_or_else(|| {
        Error::Retryable("paper repository unavailable after Actions policy".into())
    })?;
    ensure(
        final_info["id"] == info["id"] && final_state.parent == current.parent,
        "paper changed during Actions policy readback; retain original intent",
    )?;
    authenticate(api, repo, &final_state, &final_info, work, revision, actor)?;
    Ok(Some(fact(&policy, &intent)))
}

/// New bootstrap completion retains its normal gate. An existing mapped paper
/// can instead retain an honest local hold without stopping other publications.
pub(crate) fn publication_receipt(
    api: &mut dyn Api,
    repo: &str,
    info: &Value,
    work: &str,
    revision: &str,
    new_bootstrap: bool,
) -> Result<Option<Value>> {
    let result = api
        .state(repo)
        .and_then(|remote| reconcile(api, repo, &remote, info, work, revision));
    match result {
        Err(error) if !new_bootstrap => Ok(Some(json!({
            "state":"owner_hold","proof_credit":false,
            "reason":error.to_string().chars().take(1000).collect::<String>()
        }))),
        other => other,
    }
}

#[cfg(test)]
mod tests;
