//! Explicit transfer of completed rehearsal evidence into the private ledger.
use super::*;

const MAX_FILES: usize = 1024;
const MAX_TOTAL_BYTES: usize = 48 * 1024 * 1024;

fn copy_file(
    store: &mut dyn Checkpoints,
    files: &mut BTreeMap<String, Vec<u8>>,
    path: String,
) -> Result<()> {
    ensure(
        !files.contains_key(&path),
        "duplicate rehearsal evidence path",
    )?;
    let bytes = store.bytes(&path)?.ok_or_else(|| {
        Error::Dependency(format!("original rehearsal evidence missing at {path}"))
    })?;
    ensure(
        files.len() < MAX_FILES
            && bytes.len() <= MAX_TOTAL_BYTES - files.values().map(Vec::len).sum::<usize>(),
        "completed rehearsal evidence exceeds transfer bounds",
    )?;
    files.insert(path, bytes);
    Ok(())
}

fn copy_operation(
    store: &mut dyn Checkpoints,
    files: &mut BTreeMap<String, Vec<u8>>,
    key: &str,
    stage: &str,
) -> Result<()> {
    let op = store
        .get(key)?
        .ok_or_else(|| Error::Dependency(format!("missing original {stage} operation")))?;
    ensure(
        op["key"] == key
            && op["kind"] == OPERATION
            && op["identity"]["stage"] == stage
            && op["execution_backend"] == "local-codex"
            && op["phase"] == "awaiting_review"
            && op["output_saved"] == true
            && op["cleanup_complete"] == true,
        "only a completed original local operation can be adopted",
    )?;
    terminal_receipt(&op, store)?;
    copy_file(store, files, format!("jobs/{key}.json"))?;
    for path in [
        output_path(&op, stage),
        format!("paper-sources/{key}/events.jsonl"),
        format!("paper-sources/{key}/stderr.log"),
    ] {
        copy_file(store, files, path)?;
    }
    Ok(())
}

fn copy_whole_chain(
    run: &Value,
    store: &mut dyn Checkpoints,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let plan = saved_plan(run)?;
    revision::gate(run, store)?;
    ensure(
        run["execution_backend"] == "local-codex"
            && run["plan"]["source_preparation"].is_object()
            && matches!(
                s(&run["phase"]),
                "prepared" | "requires_source_revision" | "needs_repair"
            )
            && run["active_child"].is_null(),
        "only a terminal local source-first chain can be adopted",
    )?;
    copy_file(store, files, format!("jobs/{}.json", plan.key))?;
    copy_file(store, files, evidence_path(&plan.key, "plan"))?;
    copy_operation(
        store,
        files,
        &source::operation_key(&plan, Stage::Proposal),
        "whole-paper-proposal",
    )?;
    if run["phase"] != "needs_repair" {
        copy_operation(
            store,
            files,
            &source::operation_key(&plan, Stage::Audit),
            "whole-paper-audit",
        )?;
        copy_file(store, files, evidence_path(&plan.key, "handoff"))?;
    }
    if let Some(revision) = plan.revision {
        let original = store
            .get(&revision.parent.key)?
            .ok_or_else(|| Error::Dependency("original preparation parent missing".into()))?;
        copy_whole_chain(&original, store, files)?;
    }
    Ok(())
}

fn copy_target(
    child: &Value,
    store: &mut dyn Checkpoints,
    files: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let key = s(&child["key"]);
    ensure(
        child["kind"] == super::super::super::KIND
            && independent(child)
            && matches!(
                s(&child["phase"]),
                "prepared" | "requires_source_revision" | "needs_repair"
            ),
        "only a terminal original target preparation can be adopted",
    )?;
    copy_file(store, files, format!("jobs/{key}.json"))?;
    let producer = operation_key(child, "proposal");
    copy_operation(store, files, &producer, "proposal")?;
    if child["proposal"].is_object() {
        copy_file(
            store,
            files,
            format!("paper-sources/{producer}/finalized-proposal.json"),
        )?;
    }
    if child["audit"].is_object() {
        copy_operation(store, files, &operation_key(child, "audit"), "audit")?;
    }
    Ok(())
}

fn repository_source(plan: &Plan, http: &Http) -> Result<()> {
    let context = plan
        .source_preparation
        .as_ref()
        .ok_or_else(|| Error::Invalid("missing prepared repository identity".into()))?;
    let repo = &context.current_repository;
    let http = http.paper_source_reader()?;
    let facts =
        http.paper_source_json(&format!("https://api.github.com/repos/{repo}"), MAX_BYTES)?;
    ensure(
        facts["id"] == context.repository_id
            && facts["full_name"] == *repo
            && facts["private"] == false,
        "prepared source repository differs from its original provider identity",
    )?;
    let revision = &plan.input.base_revision;
    let commit = http.paper_source_json(
        &format!("https://api.github.com/repos/{repo}/git/commits/{revision}"),
        MAX_BYTES,
    )?;
    ensure(
        commit["sha"] == *revision && commit["tree"]["sha"] == context.tree,
        "prepared source Git commit or tree differs",
    )?;
    for member in &plan.sources {
        let path = member
            .member
            .path
            .split('/')
            .map(urlpart)
            .collect::<Vec<_>>()
            .join("/");
        let bytes = http.get(
            &format!("https://raw.githubusercontent.com/{repo}/{revision}/{path}"),
            source::SOURCE_LIMIT,
        )?;
        ensure(
            bytes == member.text.as_bytes(),
            "prepared exact Git manuscript member differs",
        )?;
    }
    Ok(())
}

pub fn adoption_files(
    key: &str,
    store: &mut dyn Checkpoints,
    works: &BTreeMap<String, Value>,
    mapping: &Value,
    http: &Http,
) -> Result<(Value, BTreeMap<String, Vec<u8>>)> {
    ensure(
        matches(r"^[a-f0-9]{64}$", key),
        "exact prepared run key required",
    )?;
    let run = store
        .get(key)?
        .ok_or_else(|| Error::Dependency("completed prepared run missing".into()))?;
    let plan = saved_plan(&run)?;
    ensure(
        run["phase"] == "prepared"
            && run["execution_backend"] == "local-codex"
            && plan.source_preparation.is_some(),
        "only a completed local source-first run may be adopted",
    )?;
    let work = works
        .get(s(&run["published_source"]["work"]))
        .ok_or_else(|| {
            Error::Invalid("prepared work outside current Catalog publication".into())
        })?;
    let (kind, archive) = current_archive(work, http)?
        .ok_or_else(|| Error::Invalid("prepared edition no longer public and eligible".into()))?;
    ensure(
        !project_run(
            &run,
            work,
            mapping,
            kind,
            &archive,
            store,
            &BTreeMap::new(),
            false,
        )?
        .is_empty(),
        "adoption requires an audited prepared target",
    )?;
    repository_source(&plan, http)?;
    let mut files = BTreeMap::new();
    copy_whole_chain(&run, store, &mut files)?;
    for link in arr(&run["children"]) {
        let original = store
            .get(s(&link["key"]))?
            .ok_or_else(|| Error::Dependency("original prepared candidate missing".into()))?;
        for child in super::super::super::revision::history(original, store)? {
            copy_target(&child, store, &mut files)?;
        }
    }
    Ok((run, files))
}
