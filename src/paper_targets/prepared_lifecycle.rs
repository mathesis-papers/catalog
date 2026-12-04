//! Project one active participation entry after an independently admitted
//! paper target succeeds. The prepared source package remains available at
//! its original URL and digest.
use super::*;

fn scope_matches(prepared: &Value, admitted: &Value) -> bool {
    let source = &prepared["source"];
    let repository_info = &prepared["repository"];
    let origin = s(&repository_info["origin"]);
    let id = s(&prepared["target"]["id"]);
    let current = s(&admitted["repository_url"])
        .strip_prefix("https://github.com/")
        .unwrap_or_default();
    let prepared_current = s(&repository_info["current"]);
    let location = &admitted["repository_location"];
    let same_repository = if location.is_null() {
        origin == current && prepared_current == current
    } else {
        location["repository"]["id"] == repository_info["id"]
            && location["repository"]["full_name"] == current
            && location["continuity"]["origin_repository"] == origin
            && location["checked_revision"] == admitted["registry_revision"]
            && (prepared_current == origin || prepared_current == current)
    };
    let source_suffix = format!(
        "/blob/{}/{}",
        s(&source["revision"]),
        path_url(s(&source["path"]))
    );
    let kind = match s(&prepared["target"]["kind"]) {
        "written-result" => "written_result",
        "open-question" => "open_question",
        _ => return false,
    };
    prepared["status"] == "prepared"
        && repository(origin)
        && repository(current)
        && repository_info["id"].as_u64().is_some_and(|id| id > 0)
        && same_repository
        && matches(r"^[A-Za-z0-9_-]{1,100}$", id)
        && prepared["identity"] == format!("{origin}/{id}")
        && prepared["identity"] == admitted["identity"]
        && admitted["id"] == id
        && prepared["work"] == admitted["work"]
        && same_version(&prepared["version"], &admitted["version"])
        && hash(&prepared["archive_sha256"])
        && prepared["archive_sha256"] == admitted["source_sha256"]
        && hash(&source["sha256"])
        && source["sha256"] == admitted["source_blob_sha256"]
        && source["locator"] == admitted["source_location"]
        && source["authors"] == admitted["source_authors"]
        && source["prior_credit"] == admitted["prior_credit"]
        && revision(&source["revision"])
        && safe_path(s(&source["path"])).is_ok()
        && source["url"] == format!("https://github.com/{prepared_current}{source_suffix}")
        && admitted["source_url"] == format!("https://github.com/{origin}{source_suffix}")
        && admitted["kind"] == kind
        && hash(&prepared["target"]["sha256"])
        && hash(&admitted["target_sha256"])
        && prepared["target"]["environment"] == admitted["environment"]
}

fn admitted_owner(admitted: &Value) -> bool {
    let owner = &admitted["admission"]["owner_admission"];
    let evidence = &owner["evidence"];
    owner["kind"] == "protected-owner-maintenance-merge"
        && owner["head"]
            .as_str()
            .is_some_and(|head| full_sha(head).is_ok())
        && revision(&owner["merge_commit"])
        && evidence == &admitted["admission"]["evidence"]
        && hash(&evidence["proposal_sha256"])
        && hash(&evidence["audit_sha256"])
        && evidence["owner_pull_request"]
            .as_u64()
            .is_some_and(|number| number > 0)
        && revision(&admitted["registry_revision"])
}

fn admitted_execution(prepared: &Value, admitted: &Value) -> bool {
    let proofs = arr(&admitted["proofs"]);
    match s(&admitted["state"]) {
        "ready" => {
            let elaboration = &admitted["elaboration"];
            proofs.is_empty()
                && elaboration["record"]["revision"] == admitted["registry_revision"]
                && elaboration["original_elaboration"]["closed_prop_guard"] == true
                && elaboration["original_elaboration"]["targets"][s(&admitted["id"])]
                    == admitted["target_sha256"]
        }
        "verified" => proofs.first().is_some_and(|proof| {
            let receipt = &proof["original_receipt"];
            let source = &prepared["source"];
            proof["outcome"] == "proved"
                && hash(&proof["receipt_sha256"])
                && revision(&proof["original_registry_revision"])
                && proof["original_registry_revision"] == receipt["identity"]["base"]
                && proof["original_environment"] == admitted["environment"]
                && receipt["schema"] == "mathesis.paper-contribution.v1"
                && receipt["target"] == admitted["id"]
                && receipt["kind"] == prepared["target"]["kind"]
                && ["sha256", "revision", "path", "locator"]
                    .iter()
                    .all(|field| receipt["source"][*field] == source[*field])
                && receipt["receipt"]["verdict"] == "proved"
                && receipt["receipt"]["target_digest"] == admitted["target_sha256"]
        }),
        _ => false,
    }
}

fn provider_matches(prepared: &Value, admitted: &Value, metadata: &Value) -> bool {
    metadata["id"] == prepared["repository"]["id"]
        && metadata["private"] == false
        && metadata["archived"] == false
        && admitted["repository_url"] == format!("https://github.com/{}", s(&metadata["full_name"]))
}

pub(crate) fn admitted_predecessor(
    prepared: &Value,
    admitted: &Value,
    required_head: Option<&str>,
    metadata: impl FnOnce(&str) -> Result<Value>,
    history: impl FnOnce(&Value, &Value, &Value, Option<&str>) -> Result<Option<String>>,
) -> Result<Option<String>> {
    if !scope_matches(prepared, admitted)
        || !admitted_owner(admitted)
        || !admitted_execution(prepared, admitted)
    {
        return Ok(None);
    }
    let provenance = &prepared["provenance"];
    if !hash(&provenance["proposal_sha256"]) || !hash(&provenance["audit_sha256"]) {
        return Ok(None);
    }
    let current = s(&admitted["repository_url"])
        .strip_prefix("https://github.com/")
        .expect("scope checked the current GitHub repository");
    let metadata = metadata(current)?;
    if !provider_matches(prepared, admitted, &metadata) {
        return Ok(None);
    }
    let owner = &admitted["admission"]["owner_admission"];
    let evidence = &owner["evidence"];
    if required_head.is_none_or(|head| owner["head"] == head)
        && prepared["target"]["sha256"] == admitted["target_sha256"]
        && provenance["proposal_sha256"] == evidence["proposal_sha256"]
        && provenance["audit_sha256"] == evidence["audit_sha256"]
    {
        return Ok(Some(s(&owner["head"]).into()));
    }
    Ok(history(prepared, admitted, &metadata, required_head)?
        .filter(|matched| required_head.is_none_or(|required| matched == required)))
}

/// Both projections come from the same publisher pass. The admitted feed is
/// produced by discovery and protected by the stage seal. The prepared files
/// have been reconstructed from the original independent source audits.
pub(crate) fn filter(
    files: &mut BTreeMap<String, Vec<u8>>,
    checked_feed: &Path,
    http: &Http,
) -> Result<()> {
    let document = feed::read(checked_feed)?;
    filter_with(
        files,
        &document,
        |repo| api(http, repo, ""),
        |prepared, admitted, metadata, head| {
            source_admission::preceding_preparation(http, prepared, admitted, metadata, head)
        },
    )
}

fn filter_with(
    files: &mut BTreeMap<String, Vec<u8>>,
    checked_feed: &Value,
    mut metadata: impl FnMut(&str) -> Result<Value>,
    mut history: impl FnMut(&Value, &Value, &Value, Option<&str>) -> Result<Option<String>>,
) -> Result<()> {
    use crate::paper_pipeline::whole::publication::FEED;
    let bytes = files
        .get(FEED)
        .ok_or_else(|| Error::Invalid("prepared index missing".into()))?;
    let mut document: Value = serde_json::from_slice(bytes)?;
    let feed = feed::Feed::new(checked_feed)?;
    let rows = document["targets"]
        .as_array_mut()
        .ok_or_else(|| Error::Invalid("prepared index has no targets".into()))?;
    let mut retained = Vec::new();
    for prepared in rows.iter() {
        let identity = s(&prepared["identity"]);
        let superseded = if let Some(admitted) = feed.target(identity)? {
            match admitted_predecessor(prepared, &admitted, None, &mut metadata, &mut history) {
                Ok(Some(_)) => true,
                Ok(None) => {
                    if matches!(s(&admitted["state"]), "ready" | "verified") {
                        eprintln!("prepared participation retained for {identity}: provider identity, source/admission scope or predecessor packet lineage differs");
                    }
                    false
                }
                Err(error) => {
                    let reason: String = error.to_string().chars().take(300).collect();
                    eprintln!("prepared participation retained for {identity}: {reason}");
                    false
                }
            }
        } else {
            false
        };
        if !superseded {
            retained.push(prepared.clone());
        }
    }
    *rows = retained;
    files.insert(FEED.into(), packed(&document));
    Ok(())
}

#[cfg(test)]
mod tests;
