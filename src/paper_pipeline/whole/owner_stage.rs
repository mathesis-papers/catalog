//! Explicit, read-only transfer of an independently audited preparation into
//! owner maintenance. Native paper tools own installation and source policy.
use super::*;
use crate::content;

const REGISTRY: &str = "lean/targets.json";
const INSTALLER_PATHS: [&str; 10] = [
    ".github/workflows/paper-proof.yml",
    ".github/workflows/paper-publish.yml",
    "lean/.gitignore",
    "lean/README.md",
    "lean/PROPOSITION.md",
    "lean/PROOF_SUBMISSION.md",
    "lean/environment/lean-toolchain",
    "lean/environment/lakefile.toml",
    "lean/environment/lake-manifest.json",
    REGISTRY,
];

fn completed(packet: &Value, store: &mut dyn Checkpoints) -> Result<()> {
    let operation = &packet["checkpoint"];
    ensure(
        operation["phase"] == "awaiting_review"
            && operation["output_saved"] == true
            && operation["cleanup_complete"] == true
            && operation["output_sha256"] == sha(s(&packet["output_utf8"]).as_bytes()),
        "owner staging requires the original completed and cleaned operation",
    )?;
    provider::request_bytes(operation)?;
    terminal_receipt(operation, store)
}

fn selected<'a>(export: &'a Value, target: &str) -> Result<&'a Value> {
    ensure(
        matches(r"^[A-Za-z0-9_-]{1,100}$", target),
        "exact prepared target ID required",
    )?;
    let selected: Vec<_> = arr(&export["children"])
        .iter()
        .filter_map(|child| arr(&child["history"]).last())
        .filter(|history| history["checkpoint"]["identity"]["intake"]["target_id"] == target)
        .collect();
    ensure(
        selected.len() == 1,
        "target must identify exactly one original effective source-first candidate",
    )?;
    Ok(selected[0])
}

pub(in crate::paper_pipeline) fn selection(handoff: &Value, target: &str) -> Result<Value> {
    let candidate = arr(&handoff["candidates"])
        .iter()
        .find(|candidate| candidate["intake"]["target_id"] == target)
        .ok_or_else(|| Error::Invalid("owner target absent from the original handoff".into()))?;
    let entry = s(&candidate["entry_id"]);
    let selection = &handoff["inventory"]["selection"][entry];
    ensure(
        selection["priority"].as_u64().is_some_and(|rank| rank > 0)
            && !s(&selection["reason"]).is_empty()
            && candidate["dependency_entries"].is_array(),
        "owner target lacks its original audited selection",
    )?;
    Ok(
        json!({"priority":selection["priority"],"reason":selection["reason"],
        "dependencies":candidate["dependency_entries"]}),
    )
}

fn install(
    original: &content::Tree,
    repository: &str,
    branch: &str,
    revision: &str,
    profile: &Value,
) -> Result<(Value, BTreeMap<String, Vec<u8>>)> {
    full_sha(revision)?;
    ensure(
        profile["profile"] == "mathlib" || profile["profile"] == "trureturing",
        "prepared profile has no owning paper installer",
    )?;
    ensure(
        preparation(
            "paper-preparation-profile",
            json!({"profile":profile["profile"]}),
        )? == *profile,
        "original prepared profile differs from the admitted native helper",
    )?;
    // All installer writes happen in this disposable directory. A conflict
    // cannot partially install a policy into the owner's actual checkout.
    let temporary = tempfile::tempdir()?;
    let root = temporary.path().join("paper");
    fs::create_dir(&root)?;
    let mut paths: BTreeSet<String> = INSTALLER_PATHS.into_iter().map(String::from).collect();
    for name in object(&profile["file_sha256"])?.keys() {
        safe_path(name)?;
        paths.insert(format!("lean/environment/{name}"));
    }
    for path in &paths {
        if let Some((bytes, mode)) = original.get(path) {
            ensure(
                mode == "100644",
                "paper harness path is not an ordinary file",
            )?;
            atomic(&root.join(path), bytes)?;
        }
    }
    if !original.contains_key(REGISTRY) {
        ensure(
            original.keys().all(|path| !path.starts_with("lean/")),
            "existing unregistered Lean work requires explicit owner reconciliation",
        )?;
    }
    let binary = crate::paper_targets::harness()?;
    run(
        &[
            binary.to_string_lossy().into_owned(),
            "paper-init".into(),
            root.to_string_lossy().into_owned(),
            repository.into(),
            branch.into(),
            revision.into(),
            s(&profile["profile"]).into(),
        ],
        None,
    )?;
    let files = files(&root, &[])?;
    ensure(
        files.len() == paths.len() && paths.iter().all(|path| files.contains_key(path)),
        "owning paper installer returned an unexpected bundle",
    )?;
    let registry: Value = serde_json::from_slice(&files[REGISTRY])?;
    ensure(
        registry["environment"] == profile["environment"]
            && registry["harness_revision"] == revision,
        "owner harness differs from the original prepared environment or admitted checker pin",
    )?;
    for (name, digest) in object(&profile["file_sha256"])? {
        ensure(
            files
                .get(&format!("lean/environment/{name}"))
                .is_some_and(|bytes| json!(sha(bytes)) == *digest),
            "owning installer changed an original prepared foundation file",
        )?;
    }
    Ok((registry, files))
}

fn candidate_files(
    original: &content::Tree,
    child: &Value,
    audit_bytes: &[u8],
    revision: &str,
    owner_pr: Option<u64>,
) -> Result<(BTreeMap<String, Vec<u8>>, Value)> {
    ensure(
        independent(child)
            && child["phase"] == "prepared"
            && child["identity"]["source_preparation"]["profile_sha256"]
                == sha(&packed(&child["preparation_profile"]))
            && child["proof_credit"] == false
            && child["audit"]["disposition"] == "supported"
            && child["audit"]["omitted_source_clauses"] == json!([])
            && child["audit_sha256"] == sha(audit_bytes)
            && serde_json::from_slice::<Value>(audit_bytes)? == child["audit"],
        "owner staging requires the original supported independent source audit",
    )?;
    let intake = &child["identity"]["intake"];
    let id = s(&intake["target_id"]);
    let (registry, mut files) = install(
        original,
        s(&intake["repository"]),
        s(&intake["branch"]),
        revision,
        &child["preparation_profile"],
    )?;
    // Re-run the owning pure validator with the owner registry. Reuse the
    // finalized proposal and raw original audit, never regenerate either.
    let checked = preparation(
        "paper-validate",
        json!({"registry":registry,"target_id":id,"proposal":child["proposal"],
            "audit":child["audit"],"source":child["source_bytes"]}),
    )?;
    ensure(
        checked["admitted"] == false
            && checked["proof_credit"] == false
            && checked["validation"]["state"] == "awaiting_pinned_elaboration_and_owner_review",
        "owner preparation cannot bypass source admission or elaboration",
    )?;
    let proposal = packed(&child["proposal"]);
    ensure(
        child["proposal_sha256"] == sha(&proposal),
        "original finalized proposal changed",
    )?;
    let mut registry = checked["registry"].clone();
    if intake["primary"] == true {
        ensure(
            registry["primary"].is_null(),
            "existing primary result requires separate owner maintenance",
        )?;
        registry["primary"] = json!(id);
    }
    bind_candidate(
        &mut registry,
        id,
        owner_pr,
        &sha(&proposal),
        &sha(audit_bytes),
    )?;
    files.insert(REGISTRY.into(), packed(&registry));
    for (path, bytes) in [
        (
            format!("lean/targets/{id}/Target.lean"),
            s(&child["proposal"]["target"]["lean"]).as_bytes().to_vec(),
        ),
        (format!("lean/preparation/{id}/proposal.json"), proposal),
        (
            format!("lean/preparation/{id}/audit.json"),
            audit_bytes.to_vec(),
        ),
    ] {
        ensure(
            !original.contains_key(&path),
            "owner target/preparation path already exists; preserve it",
        )?;
        files.insert(path, bytes);
    }
    files.retain(|path, bytes| {
        original
            .get(path)
            .is_none_or(|(old, mode)| mode != "100644" || old.as_slice() != bytes.as_slice())
    });
    Ok((files, checked["validation"].clone()))
}

/// Apply the native candidate's publication-facing prerequisites after the
/// actual maintenance PR number is available.
pub(in crate::paper_pipeline) fn bind_candidate(
    registry: &mut Value,
    id: &str,
    owner_pr: Option<u64>,
    proposal_sha256: &str,
    audit_sha256: &str,
) -> Result<()> {
    let target = registry["targets"]
        .get_mut(id)
        .ok_or_else(|| Error::Invalid("owner candidate missing from checked registry".into()))?;
    if let Some(number) = owner_pr {
        ensure(number > 0, "owner maintenance PR must be positive")?;
        target["state"] = json!("ready");
        target["review"]["evidence"] = json!({
            "proposal_sha256":proposal_sha256,"audit_sha256":audit_sha256,"owner_pull_request":number});
    } else {
        target["state"] = json!("preparing");
    }
    Ok(())
}

/// Stage a transactional patch only. No provider, owner merge, Lean process,
/// proof receipt, ledger replacement or repository publication happens here.
pub struct Request<'a> {
    pub repo: &'a Path,
    pub target: &'a str,
    pub revision: &'a str,
    pub output: &'a Path,
    pub owner_pr: Option<u64>,
}

fn ancestor(repo: &Path, revision: &str, base: &str) -> Result<()> {
    full_sha(revision)?;
    full_sha(base)?;
    ensure(
        cmd(
            &["git", "merge-base", "--is-ancestor", revision, base],
            Some(repo),
        )
        .is_ok(),
        "original prepared Git revision must be an ancestor of the current owner checkout; fetch complete history for shallow checkouts",
    )
}

pub fn stage(
    run: &Value,
    store: &mut dyn Checkpoints,
    request: Request<'_>,
    public: &dyn crate::doi::Fetch,
) -> Result<Value> {
    let Request {
        repo,
        target,
        revision,
        output,
        owner_pr,
    } = request;
    let repo = repo.canonicalize()?;
    let parent = output
        .parent()
        .ok_or_else(|| Error::Invalid("owner stage needs a parent directory".into()))?
        .canonicalize()?;
    let output = parent.join(
        output
            .file_name()
            .ok_or_else(|| Error::Invalid("owner stage needs a directory name".into()))?,
    );
    ensure(
        !output.exists() && !output.starts_with(&repo),
        "owner stage must be new and outside the paper checkout",
    )?;
    let original = content::tracked_tree(&repo)?;
    let base = cmd(&["git", "rev-parse", "HEAD"], Some(&repo))?;
    let plan = saved_plan(run)?;
    ancestor(&repo, &plan.input.base_revision, &base)?;
    revision::gate(run, store)?;
    let context = plan.source_preparation.as_ref().ok_or_else(|| {
        Error::Invalid("owner-stage requires independent source-first preparation".into())
    })?;
    ensure(
        run["phase"] == "prepared" && run["proof_credit"] == false,
        "complete original source preparation required",
    )?;
    ensure(
        publication::current_source(&context.work, public)?.is_some(),
        "prepared manuscript is no longer the current eligible public source",
    )?;
    let current: Value = serde_json::from_slice(
        &original
            .get("paper.json")
            .ok_or_else(|| {
                Error::Invalid("owner checkout lacks its published manuscript record".into())
            })?
            .0,
    )?;
    ensure(
        current["work"]["work"] == context.work["work"]
            && current["work"]["current_version"] == context.work["current_version"]
            && ["publication","license","source","authors","title"].iter().all(|field| current["work"][*field] == context.work[*field])
            && format!("{}/{}",crate::github::ORG,s(&current["work"]["repository_name"])) == context.current_repository
            && context.current_repository == plan.input.repository
            && cmd(&["git","symbolic-ref","--short","HEAD"],Some(&repo))? == plan.input.branch,
        "owner checkout differs from the exact current prepared paper or needs authenticated location maintenance",
    )?;
    let exported = export(
        run,
        store,
        &repo,
        context.work["current_version"].as_u64().unwrap_or(0),
    )?;
    ensure(
        exported["state"] == "prepared" && exported["package_audit_coverage"] == "complete",
        "owner staging requires complete original source coverage",
    )?;
    completed(&exported["producer"], store)?;
    completed(&exported["audit"], store)?;
    let selected = selected(&exported, target)?;
    let child = &selected["checkpoint"];
    super::super::revision::gate(child, store)?;
    completed(&selected["producer"], store)?;
    completed(&selected["audit"], store)?;
    selected_conclusion(child, &child["proposal"])?;
    ancestor(
        &repo,
        s(&child["identity"]["intake"]["source"]["revision"]),
        &base,
    )?;
    ensure(
        source::blob(
            &repo,
            s(&child["identity"]["intake"]["source"]["revision"]),
            s(&child["identity"]["intake"]["source"]["path"]),
            source::SOURCE_LIMIT,
        )? == s(&child["source_bytes"]).as_bytes(),
        "owner target source differs from the original Git manuscript member",
    )?;
    let audit = s(&selected["audit"]["output_utf8"]).as_bytes();
    let (files, validation) = candidate_files(&original, child, audit, revision, owner_pr)?;
    ensure(
        cmd(&["git", "rev-parse", "HEAD"], Some(&repo))? == base
            && content::tracked_tree(&repo)? == original,
        "owner checkout advanced during staging",
    )?;
    let selection = selection(&exported["handoff"], target)?;
    let manifest = json!({"schema":"mathesis.paper-owner-stage.v1","state":"awaiting_pinned_elaboration_and_owner_review",
        "repository":plan.input.repository,"branch":plan.input.branch,"base_revision":base,"whole_key":run["key"],"child_key":child["key"],
        "target_id":target,"target_sha256":child["proposal"]["target"]["target_digest"],"published_source":run["published_source"],
        "harness_revision":revision,"environment":child["preparation_profile"]["environment"],"owner_pull_request":owner_pr,
        "selection":selection,
        "original_evidence":{"whole_proposal":exported["producer"]["checkpoint"]["key"],"whole_audit":exported["audit"]["checkpoint"]["key"],
            "producer":selected["producer"]["checkpoint"]["key"],"producer_raw_sha256":selected["producer"]["checkpoint"]["output_sha256"],
            "proposal_sha256":child["proposal_sha256"],"auditor":selected["audit"]["checkpoint"]["key"],"audit_sha256":child["audit_sha256"],
            "producer_receipt":selected["producer"]["checkpoint"]["local_receipt"],"auditor_receipt":selected["audit"]["checkpoint"]["local_receipt"]},
        "validation":validation,"files":files.iter().map(|(path,bytes)|(path.clone(),json!({"sha256":sha(bytes),"mode":"100644","before_git_blob":original.get(path).map(|(bytes,_)|blob_sha(bytes))}))).collect::<serde_json::Map<String,Value>>(),
        "provider_calls":0,"admitted":false,"proof_credit":false});
    let temporary = tempfile::Builder::new()
        .prefix(".mathesis-owner-stage-")
        .tempdir_in(&parent)?;
    for (path, bytes) in files {
        atomic(&temporary.path().join("files").join(path), &bytes)?;
    }
    write(&temporary.path().join("plan.json"), &manifest)?;
    publish_directory(temporary.path(), &output)?;
    Ok(manifest)
}

fn publish_directory(from: &Path, to: &Path) -> Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())
        .map_err(|_| Error::Invalid("invalid owner stage path".into()))?;
    let to = CString::new(to.as_os_str().as_bytes())
        .map_err(|_| Error::Invalid("invalid owner stage path".into()))?;
    #[cfg(target_os = "macos")]
    let result = unsafe {
        libc::renameatx_np(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return Err(Error::Invalid(
        "transactional owner staging requires the supported Linux or macOS publisher".into(),
    ));
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        if result == -1 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
