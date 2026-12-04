//! Checkpoint a source-first owner's immutable review bundle without changing
//! the original independent preparation phase or its provider operations.
use super::*;
use crate::{
    doi::Fetch,
    paper_targets::{feed, prepared_lifecycle},
};

const SCHEMA: &str = "mathesis.source-first-owner-handoff.v1";

pub struct OwnerBase {
    pub checkout: PathBuf,
    pub provider_id: u64,
    pub revision: String,
    pub tree: String,
    pub checker: String,
}

pub(super) fn advance(
    child: &mut Value,
    ledger: &mut Ledger<'_>,
    sources: &mut dyn reconcile::Sources,
    checked_feed: &Value,
    public: &dyn Fetch,
) -> Result<()> {
    let input = &child["identity"]["intake"];
    let id = s(&input["target_id"]).to_owned();
    let repo = s(&input["repository"]).to_owned();
    let identity = format!("{repo}/{id}");
    let feed = feed::Feed::new(checked_feed)?;
    let row = feed.target(&identity)?;
    ensure(
        matches(r"^[A-Za-z0-9_-]{1,100}$", &id) && matches(r"^[a-f0-9]{64}$", s(&child["key"])),
        "invalid original source-first target identity",
    )?;
    let whole_key = s(&child["identity"]["source_preparation"]["plan_key"]);
    let parent = ledger
        .get(whole_key)?
        .ok_or_else(|| Error::Retryable("original source-first parent unavailable".into()))?;
    let plan = whole::saved_plan(&parent)?;
    let context = plan
        .source_preparation
        .as_ref()
        .ok_or_else(|| Error::Invalid("parent is not a source-first preparation".into()))?;
    ensure(
        parent["phase"] == "prepared"
            && parent["proof_credit"] == false
            && child["phase"] == "prepared"
            && child["proof_credit"] == false
            && child["whole_paper"]["plan_key"] == parent["key"]
            && child["whole_paper"]["handoff_sha256"] == parent["handoff_sha256"]
            && plan.input.repository == repo
            && arr(&parent["children"]).iter().any(|link| {
                link["effective_key"]
                    .as_str()
                    .unwrap_or_else(|| s(&link["key"]))
                    == s(&child["key"])
            }),
        "source-first owner handoff requires the original effective child of the completed parent",
    )?;
    ensure(
        whole::publication::current_source(&context.work, public)?.is_some(),
        "source-first owner handoff no longer has an eligible current exact public edition",
    )?;
    revision::gate(child, ledger)?;
    if let Some(row) = row {
        if !child["owner_handoff"].is_null() {
            checked_files(
                child,
                &child["owner_handoff"],
                &parent,
                context.repository_id,
            )?;
        }
        let scope = prepared_scope(
            child,
            &parent,
            context.repository_id,
            &context.current_repository,
        );
        check_owner_scope(&scope, &row, ledger)?;
        return observe(child, ledger, &row, &scope, public);
    }
    if child["owner_handoff"].is_null() {
        for link in arr(&parent["children"]) {
            let key = link["effective_key"]
                .as_str()
                .unwrap_or_else(|| s(&link["key"]));
            if key == s(&child["key"]) {
                break;
            }
            let intake = &link["intake"];
            let identity = format!("{}/{}", s(&intake["repository"]), s(&intake["target_id"]));
            let row = feed.target(&identity)?.ok_or_else(|| {
                Error::Retryable("preceding source-first candidate awaits checked owner admission and elaboration".into())
            })?;
            let sibling = ledger.get(key)?.ok_or_else(|| {
                Error::Retryable("preceding source-first candidate checkpoint unavailable".into())
            })?;
            if !sibling["owner_handoff"].is_null() {
                checked_files(
                    &sibling,
                    &sibling["owner_handoff"],
                    &parent,
                    context.repository_id,
                )?;
            }
            let scope = prepared_scope(
                &sibling,
                &parent,
                context.repository_id,
                &context.current_repository,
            );
            check_owner_scope(&scope, &row, ledger)?;
            check_admission(&sibling, &row, &scope)?;
            public_target_readback(&row, public)?;
        }
        let owner = sources.owner_base(&repo)?;
        ensure(
            owner.provider_id == context.repository_id,
            "source-first owner repository ID changed",
        )?;
        let temporary = tempfile::tempdir()?;
        let destination = temporary.path().join("staged");
        let manifest = whole::owner_stage::stage(
            &parent,
            ledger,
            whole::owner_stage::Request {
                repo: &owner.checkout,
                target: &id,
                revision: &owner.checker,
                output: &destination,
                owner_pr: None,
            },
            public,
        )?;
        ensure(
            manifest["base_revision"] == owner.revision && manifest["child_key"] == child["key"],
            "owner native stage differs from the original effective prepared child",
        )?;
        let tree = cmd(&["git", "rev-parse", "HEAD^{tree}"], Some(&owner.checkout))?;
        ensure(
            tree == owner.tree,
            "owner native stage differs from the protected Git tree",
        )?;
        let initial = files(&destination.join("files"), &[])?;
        let intent = json!({"schema":SCHEMA,"repository_id":owner.provider_id,"repository":repo,
            "branch":plan.input.branch,"base_revision":owner.revision,"base_tree":owner.tree,
            "whole_key":parent["key"],"child_key":child["key"],"target_id":id,"target_sha256":manifest["target_sha256"],
            "published_source":parent["published_source"],"environment":manifest["environment"],
            "harness_revision":manifest["harness_revision"],"original_evidence":manifest["original_evidence"],
            "selection":manifest["selection"],
            "files":initial.iter().map(|(path,bytes)|(path.clone(),json!({"sha256":sha(bytes),"base64":b64(bytes)}))).collect::<BTreeMap<_,_>>()});
        let candidate = json!({"intent_sha256":digest(&intent),"intent":intent});
        checked_files(child, &candidate, &parent, context.repository_id)?;
        child["owner_handoff"] = candidate;
        ledger.save(child)?;
    }
    let initial = checked_files(
        child,
        &child["owner_handoff"],
        &parent,
        context.repository_id,
    )?;
    if matches!(
        s(&child["owner_handoff"]["observation"]["state"]),
        "published" | "closed_unmerged"
    ) {
        return Ok(());
    }
    // The transport observes existing exact PR handles before checking the
    // owner policy and protected base for possible writes.
    maintenance::source_first::advance(ledger, child, &initial, || sources.owner_base(&repo))
}

fn prepared_scope(child: &Value, parent: &Value, provider_id: u64, current: &str) -> Value {
    let input = &child["identity"]["intake"];
    let origin = s(&input["repository"]);
    let id = s(&input["target_id"]);
    let mut source = input["source"].clone();
    source["url"] = json!(format!(
        "https://github.com/{current}/blob/{}/{}",
        s(&source["revision"]),
        crate::paper_targets::path_url(s(&source["path"]))
    ));
    let published = &parent["published_source"];
    json!({
        "identity":format!("{origin}/{id}"),"status":"prepared",
        "work":published["work"],"version":published["version"],"archive_sha256":published["source_archive_sha256"],
        "repository":{"origin":origin,"current":current,"id":provider_id},"source":source,
        "target":{"id":id,"kind":input["kind"],"sha256":child["proposal"]["target"]["target_digest"],
            "environment":child["preparation_profile"]["environment"]}
    })
}

fn check_owner_scope(scope: &Value, row: &Value, ledger: &mut Ledger<'_>) -> Result<()> {
    ensure(
        prepared_lifecycle::scope_matches(scope, row),
        "existing owner target conflicts with the prepared source, target kind or environment",
    )?;
    let current = s(&row["repository_url"])
        .strip_prefix("https://github.com/")
        .expect("scope checked the current GitHub repository");
    let metadata = ledger
        .api
        .call("GET", &format!("/repos/{current}"), None, false)?
        .ok_or_else(|| Error::Retryable("existing owner target repository unavailable".into()))?;
    ensure(
        prepared_lifecycle::provider_matches(scope, row, &metadata),
        "existing owner target repository differs from the original provider identity",
    )
}

fn checked_files(
    child: &Value,
    handoff: &Value,
    parent: &Value,
    provider_id: u64,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let intent = &handoff["intent"];
    let input = &child["identity"]["intake"];
    let id = s(&input["target_id"]);
    let evidence = &intent["original_evidence"];
    ensure(
        intent["schema"] == SCHEMA
            && handoff["intent_sha256"] == digest(intent)
            && intent["child_key"] == child["key"]
            && intent["whole_key"] == parent["key"]
            && intent["published_source"] == parent["published_source"]
            && intent["repository"] == input["repository"]
            && intent["branch"] == input["branch"]
            && intent["repository_id"] == provider_id
            && provider_id > 0
            && intent["target_id"] == id
            && intent["target_sha256"] == child["proposal"]["target"]["target_digest"]
            && intent["environment"] == child["preparation_profile"]["environment"]
            && intent["selection"] == whole::owner_stage::selection(&parent["handoff"], id)?
            && evidence["proposal_sha256"] == child["proposal_sha256"]
            && evidence["audit_sha256"] == child["audit_sha256"],
        "owner handoff differs from original prepared proposition, source or evidence",
    )?;
    for field in ["base_revision", "base_tree", "harness_revision"] {
        full_sha(s(&intent[field]))?;
    }
    let packet = object(&intent["files"])?;
    let registry = crate::paper_targets::REGISTRY.to_owned();
    let target = format!("lean/targets/{id}/Target.lean");
    let proposal = format!("lean/preparation/{id}/proposal.json");
    let audit = format!("lean/preparation/{id}/audit.json");
    ensure(
        packet.len() == 4,
        "owner handoff requires existing harness and exactly one native candidate patch",
    )?;
    let mut files = BTreeMap::new();
    for path in [&registry, &target, &proposal, &audit] {
        let entry = packet
            .get(path.as_str())
            .ok_or_else(|| Error::Invalid(format!("owner handoff file missing: {path}")))?;
        let raw = unb64(s(&entry["base64"]))?;
        ensure(
            !raw.is_empty() && entry["sha256"] == sha(&raw) && raw.len() <= 8 * 1024 * 1024,
            "owner handoff file differs or exceeds bounds",
        )?;
        files.insert(path.to_owned(), raw);
    }
    let registry_value: Value = serde_json::from_slice(&files[&registry])?;
    let candidate = &registry_value["targets"][id];
    ensure(
        registry_value["harness_revision"] == intent["harness_revision"]
            && registry_value["environment"] == intent["environment"]
            && candidate["state"] == "preparing"
            && candidate["source"] == input["source"]
            && candidate["target_digest"] == intent["target_sha256"]
            && sha(&files[&target]) == intent["target_sha256"]
            && sha(&files[&proposal]) == evidence["proposal_sha256"]
            && sha(&files[&audit]) == evidence["audit_sha256"],
        "owner handoff changed the native initial candidate or original packets",
    )?;
    Ok(files)
}

fn observe(
    child: &mut Value,
    ledger: &mut Ledger<'_>,
    row: &Value,
    scope: &Value,
    public: &dyn Fetch,
) -> Result<()> {
    check_admission(child, row, scope)?;
    let handoff = &child["owner_handoff"];
    if handoff.is_null() {
        return Ok(());
    }
    if handoff["observation"]["state"] == "published"
        && handoff["observation"]["readback"]["registry_revision"] == row["registry_revision"]
    {
        return Ok(());
    }
    let receipt = public_target_readback(row, public)?;
    child["owner_handoff"]["observation"] =
        json!({"state":"published","readback":receipt,"proof_credit":false});
    ledger.save(child)
}

fn check_admission(child: &Value, row: &Value, scope: &Value) -> Result<()> {
    let owner = &row["admission"]["owner_admission"];
    let evidence = &owner["evidence"];
    ensure(
        prepared_lifecycle::admitted_owner(row)
            && prepared_lifecycle::admitted_execution(scope, row),
        "existing owner target awaits checked owner admission and exact execution evidence",
    )?;
    ensure(
        row["target_sha256"] == scope["target"]["sha256"]
            && evidence["proposal_sha256"] == child["proposal_sha256"]
            && evidence["audit_sha256"] == child["audit_sha256"],
        "existing owner target uses a different preparation packet; preserve it for publisher lineage validation",
    )?;
    let handoff = &child["owner_handoff"];
    ensure(
        handoff.is_null()
            || (evidence["owner_pull_request"] == handoff["pull_request"]
                && owner["head"] == handoff["final_head"]
                && row["target_sha256"] == handoff["intent"]["target_sha256"]),
        "observed owner admission differs from the original exact draft PR",
    )
}
