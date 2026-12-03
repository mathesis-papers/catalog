//! Saved-source adaptation to the exact, checked publisher stage.
use super::*;

const RENDERER_INPUTS: [&str; 8] = [
    "requirements.txt",
    "package.json",
    "package-lock.json",
    "theme/film/requirements.txt",
    "theme/film/setup.sh",
    "tools/fetch-fonts.sh",
    "theme/typst/fonts.sha256",
    "tools/install-tectonic.sh",
];

pub(super) fn pending_restore(state: &Value) -> bool {
    state["schema"] == "mathesis.cma-content.v1"
        && state["kind"].is_null()
        && state["phase"] == "needs_attention"
        && state["blocked_stage"] == "source_restore"
        && state.get("source_restore_recovery").is_none()
}

/// Probe only the admitted pure SDK; an older pin must defer before any local
/// source replay, rather than silently invent a transition in this consumer.
pub(super) fn available_restore(state: &Value) -> Result<()> {
    let response = material(
        "resume_source_restore",
        json!({"state":state,"recovery":null,"observed_at":now()}),
    )?;
    ensure(
        response["changed"] == false && response["state"] == *state,
        "SDK source-restore availability must preserve the original state",
    )
}

pub(super) fn restore_request(state: &Value, repo: &Path, run: &Path) -> Result<Value> {
    ensure(
        pending_restore(state),
        "source restore is not eligible for its original one-time host recovery",
    )?;
    let env = read(&run.join("envelope.json"))?;
    let adaptation = read(&run.join("source-template-adaptation.json"))?;
    ensure(
        adaptation["key"]==state["key"] && adaptation["identity"]==state["identity"]
            && adaptation["original_source_archive_sha256"]==state["source_archive_sha256"]
            && adaptation["consumed_source_archive_sha256"]==state["source_archive_sha256"]
            && adaptation["publisher_stage"]==env["publisher_stage"]
            && adaptation["source_inventory_sha256"]==digest(&content::source_inventory(repo)?)
            && adaptation["retained_originals_sha256"]==sha(&packed(&adaptation["retained_originals"])),
        "source-restore preflight no longer matches the original saved source and actual authored inventory",
    )?;
    verify_installed(repo, &env["publisher_stage"])?;
    let handoff_json = String::from_utf8(fs::read(run.join("cma-handoff.json"))?)
        .map_err(|_| Error::Invalid("original saved handoff is not UTF-8 JSON".into()))?;
    Ok(
        json!({"schema":"mathesis.material-policy.v1","action":"resume_source_restore","state":state,"observed_at":now(),
        "recovery":{"publisher_stage":env["publisher_stage"],"handoff_json":handoff_json,
            "checked_remote_revision":adaptation["checked_remote_revision"],"checked_remote_tree":adaptation["checked_remote_tree"],
            "retained_originals_sha256":adaptation["retained_originals_sha256"],"restored_source_inventory_sha256":adaptation["source_inventory_sha256"]}}),
    )
}

pub(super) fn admit_restore(state: &Value, repo: &Path, run: &Path) -> Result<Value> {
    let mut request = restore_request(state, repo, run)?;
    request.as_object_mut().unwrap().remove("schema");
    request.as_object_mut().unwrap().remove("action");
    let response = material("resume_source_restore", request)?;
    ensure(
        response["changed"] == true,
        "SDK retained the original source restore; no host retry was admitted",
    )?;
    let mut unchanged = response["state"].clone();
    ensure(
        unchanged["phase"] == "sources_saved"
            && unchanged.get("blocked_stage").is_none()
            && unchanged["source_restore_recovery"].is_object(),
        "SDK source restore returned an invalid transition",
    )?;
    unchanged["phase"] = state["phase"].clone();
    unchanged["blocked_stage"] = state["blocked_stage"].clone();
    unchanged
        .as_object_mut()
        .unwrap()
        .remove("source_restore_recovery");
    ensure(
        unchanged == *state,
        "SDK source restore changed original provider, failure, source or receipt fields",
    )?;
    let mut admitted = response["state"].clone();
    // The SDK marker remains immutable. Bind the freshly prepared envelope and
    // later QA to that exact capability without relabelling any earlier QA.
    let capability = digest(&admitted["source_restore_recovery"]);
    let mut env = read(&run.join("envelope.json"))?;
    verify_restore_scope(
        &admitted["source_restore_recovery"],
        &env["publisher_stage"],
    )?;
    env["publisher_stage"]["source_restore_recovery_sha256"] = json!(capability);
    write(&run.join("envelope.json"), &env)?;
    let path = run.join("source-template-adaptation.json");
    let mut adaptation = read(&path)?;
    adaptation["publisher_stage"] = env["publisher_stage"].clone();
    write(&path, &adaptation)?;
    admitted["source_template_adaptation"] = read(&run.join("source-template-adaptation.json"))?;
    Ok(admitted)
}

/// A consumed one-time capability can fence a fresh stage for the same source
/// and native environment. Global publisher seals vary independently; the
/// immutable source and toolchain scope does not.
fn bind_consumed_restore(state: &Value, binding: &mut Value) -> Result<()> {
    let Some(recovery) = state.get("source_restore_recovery") else {
        return Ok(());
    };
    ensure(
        recovery["schema"] == "mathesis.saved-source-restore-recovery.v1"
            && state["phase"] == "sources_saved",
        "source restore capability is consumed; retain the original failed task",
    )?;
    verify_restore_scope(recovery, binding)?;
    binding["source_restore_recovery_sha256"] = json!(digest(recovery));
    Ok(())
}

fn verify_restore_scope(recovery: &Value, binding: &Value) -> Result<()> {
    let original = &recovery["publisher_stage"];
    ensure(
        recovery["schema"] == "mathesis.saved-source-restore-recovery.v1"
            && [
                "schema",
                "key",
                "identity",
                "source_archive_sha256",
                "source_revision",
                "template_commit",
                "template_manifest_sha256",
                "production_template_commit",
                "toolchain_image",
                "renderer_inputs",
            ]
            .iter()
            .all(|key| !original[key].is_null() && original[key] == binding[key]),
        "consumed source restore requires the same original source and native environment",
    )
}

pub(super) struct Selection {
    pub template: PathBuf,
    pub binding: Value,
}

fn checked_template(path: &Path, revision: &str) -> Result<PathBuf> {
    full_sha(revision)?;
    let path = path.canonicalize()?;
    ensure(
        cmd(&["git", "rev-parse", "HEAD"], Some(&path))? == revision
            && cmd(
                &["git", "status", "--porcelain", "--untracked-files=all"],
                Some(&path),
            )?
            .is_empty(),
        "publisher adaptation requires the exact clean admitted template",
    )?;
    ensure(
        path.join("docs/layer-mathesis/mathesis").is_file(),
        "publisher adaptation requires the admitted native template",
    )?;
    Ok(path)
}

/// GET/local inspection only. Selection grants no job transition, provider
/// effect, publication or reuse of an earlier host QA receipt.
pub(super) fn select(
    root: &Path,
    stage: &Path,
    state: &Value,
    production_template: &Path,
    config: &Value,
) -> Result<Selection> {
    let mut selected = inspect(root, stage, state, production_template, config)?;
    bind_consumed_restore(state, &mut selected.binding)?;
    Ok(selected)
}

/// Authenticate the selected template and renderer for comparison only. This
/// inspection grants no source restore or transition; `select` retains that
/// capability's original source/phase fence above.
pub(super) fn inspect(
    root: &Path,
    stage: &Path,
    state: &Value,
    production_template: &Path,
    config: &Value,
) -> Result<Selection> {
    let seal_bytes = fs::read(stage.join("seal.json"))?;
    let seal: Value = serde_json::from_slice(&seal_bytes)?;
    ensure(
        seal == crate::publisher::seal_files(stage)?,
        "publisher adaptation stage changed after validation",
    )?;
    let plan_bytes = fs::read(stage.join("plan.json"))?;
    let plan: Value = serde_json::from_slice(&plan_bytes)?;
    let controls = read(&root.join("publisher.json"))?;
    ensure(
        plan["config"] == controls
            && plan["original_mapping"] == read(&root.join("repositories.json"))?
            && plan["allow_list"] == read(&root.join("publish.json"))?,
        "publisher adaptation controls differ from the checked stage",
    )?;
    let paper = &state["identity"]["paper"];
    let work = s(&paper["id"]);
    let repo = super::material_location::slug(state)?;
    if !state["material_repository_location"].is_null() {
        ensure(
            controls["repository_material_locations"][work]
                == state["material_repository_location"],
            "publisher stage material location differs from reviewed control",
        )?;
    }
    ensure(
        plan["mapping"][work] == repo,
        "publisher adaptation mapping differs from the original paper",
    )?;
    let projection = read(&stage.join("output/papers").join(repo).join("paper.json"))?;
    ensure(
        projection["work"]["work"] == work
            && projection["work"]["current_version"] == paper["version"]
            && projection["work"]["repository_name"] == repo,
        "publisher adaptation requires the exact saved paper version",
    )?;
    let template = checked_template(&stage.join("template"), s(&controls["template_commit"]))?;
    let production_template = checked_template(production_template, s(&config["template_commit"]))?;
    let mut inputs = serde_json::Map::new();
    for name in RENDERER_INPUTS {
        let data = fs::read(template.join(name))?;
        ensure(
            data == fs::read(production_template.join(name))?,
            format!("publisher adaptation changes renderer input {name}; retain saved sources until its image is admitted"),
        )?;
        inputs.insert(name.into(), json!(sha(&data)));
    }
    let manifest = fs::read(template.join("template.d/mathesis.manifest.json"))?;
    let source_revision = state["publication_base"]
        .as_str()
        .or_else(|| state["paper_commit"].as_str())
        .unwrap_or("");
    full_sha(source_revision)?;
    ensure(
        matches(r"^[a-f0-9]{64}$", s(&state["source_archive_sha256"]))
            && matches(r"^[a-f0-9]{64}$", s(&state["key"])),
        "publisher adaptation requires the original saved source identity",
    )?;
    let mut binding = json!({
        "schema":"mathesis.saved-source-publisher-stage.v1",
        "key":state["key"],"identity":state["identity"],
        "source_archive_sha256":state["source_archive_sha256"],
        "source_revision":source_revision,
        "stage_seal_sha256":sha(&seal_bytes),"stage_plan_sha256":sha(&plan_bytes),
        "template_commit":controls["template_commit"],
        "template_manifest_sha256":sha(&manifest),
        "production_template_commit":config["template_commit"],
        "toolchain_image":config["toolchain_image"],"renderer_inputs":inputs,
    });
    if !state["material_repository_location"].is_null() {
        binding["material_repository_location"] = state["material_repository_location"].clone();
    }
    Ok(Selection { template, binding })
}

pub(super) fn verify_installed(repo: &Path, binding: &Value) -> Result<()> {
    ensure(
        binding["template_manifest_sha256"]
            == sha(&fs::read(repo.join("template.d/mathesis.manifest.json"))?),
        "saved source has not installed the checked publisher template; rebuild before QA",
    )?;
    for (name, hash) in object(&binding["renderer_inputs"])? {
        ensure(
            *hash == sha(&fs::read(confined(repo, name)?)?),
            format!("saved source renderer input differs from the checked publisher stage: {name}"),
        )?;
    }
    Ok(())
}

pub(super) fn authored_copy(source: &Path, authored: &Path, revision: &str) -> Result<PathBuf> {
    full_sha(revision)?;
    ensure(
        cmd(&["git", "rev-parse", "HEAD"], Some(source))? == revision
            && cmd(
                &["git", "status", "--porcelain", "--untracked-files=all"],
                Some(source),
            )?
            .is_empty(),
        "publisher recovery needs the pristine original source base",
    )?;
    if !authored.exists() {
        fs::create_dir_all(
            authored
                .parent()
                .ok_or_else(|| Error::Invalid("invalid authored recovery path".into()))?,
        )?;
        run(
            &[
                "git".into(),
                "clone".into(),
                "--shared".into(),
                "--no-checkout".into(),
                source.to_string_lossy().into_owned(),
                authored.to_string_lossy().into_owned(),
            ],
            None,
        )?;
        run_git(authored, &["checkout", "--detach", revision])?;
    }
    ensure(
        cmd(&["git", "rev-parse", "HEAD"], Some(authored))? == revision,
        "publisher recovery authored base changed; retain its original work",
    )?;
    Ok(authored.into())
}

/// The caller owns this scratch until it has saved a ready record. Failure
/// drops only the newly allocated attempt; successful host work explicitly
/// keeps it so later QA/publication recovery can use the same ready path.
pub(super) fn authored_attempt(
    source: &Path,
    parent: &Path,
    revision: &str,
) -> Result<(PathBuf, tempfile::TempDir)> {
    fs::create_dir_all(parent)?;
    let attempt = tempfile::Builder::new()
        .prefix("attempt-")
        .tempdir_in(parent)?;
    let authored = authored_copy(source, &attempt.path().join("paper"), revision)?;
    Ok((authored, attempt))
}

/// A frozen input projection can create a preview book, but cannot replace an
/// existing book's immutable originals. Collections still need that preview's
/// conversion before saved authoring can be imported.
pub(super) fn recovery_attempt(
    source: &Path,
    preview: &Path,
    parent: &Path,
    source_revision: &str,
) -> Result<(PathBuf, tempfile::TempDir)> {
    let (seed, revision) = if source.join(".mathesis/book.json").is_file() {
        (source, source_revision.to_owned())
    } else {
        (preview, cmd(&["git", "rev-parse", "HEAD"], Some(preview))?)
    };
    authored_attempt(seed, parent, &revision)
}

pub(super) fn verify_environment(
    root: &Path,
    stage: &Path,
    state: &Value,
    env: &Value,
) -> Result<()> {
    let config = read(&root.join("production.json"))?;
    let selected = select(
        root,
        stage,
        state,
        Path::new(s(&env["production_template_path"])),
        &config,
    )?;
    ensure(
        selected.binding == env["publisher_stage"]
            && selected.template == Path::new(s(&env["template_path"])).canonicalize()?
            && env["identity"]["template_commit"] == selected.binding["template_commit"],
        "saved source publisher-stage binding changed; rebuild before QA",
    )
}

pub(super) fn verify_receipt(state: &Value, adaptation: &Value, receipt: &Value) -> Result<()> {
    let binding = &adaptation["publisher_stage"];
    // Publication can follow QA in later phases. Check the same immutable
    // capability scope without granting or mutating any transition here.
    if let Some(recovery) = state.get("source_restore_recovery") {
        verify_restore_scope(recovery, binding)?;
        ensure(
            binding["source_restore_recovery_sha256"] == digest(recovery),
            "source restore QA is not bound to the consumed capability",
        )?;
    }
    if binding.is_null() && receipt["publisher_stage"].is_null() {
        return Ok(());
    }
    ensure(
        binding["schema"] == "mathesis.saved-source-publisher-stage.v1"
            && binding["key"] == state["key"]
            && binding["identity"] == state["identity"]
            && binding["source_archive_sha256"] == state["source_archive_sha256"]
            && binding["template_commit"] == adaptation["template_commit"]
            && binding["template_manifest_sha256"] == adaptation["template_manifest_sha256"]
            && binding["toolchain_image"] == receipt["toolchain_image"]
            && binding == &receipt["publisher_stage"]
            && binding == &receipt["checkpoint"]["publisher_stage"]
            && adaptation["retained_source_revision"] == binding["source_revision"]
            && adaptation["retained_originals_scope"] == "original_git_source_at_import"
            && object(&adaptation["retained_originals"]).is_ok_and(|originals| {
                originals.iter().all(|(path, row)| {
                    safe_path(path).is_ok()
                        && matches(r"^[a-f0-9]{64}$", s(&row["sha256"]))
                        && matches!(s(&row["mode"]), "100644" | "100755" | "120000")
                })
            })
            && [
                "stage_seal_sha256",
                "stage_plan_sha256",
                "template_manifest_sha256",
            ]
            .iter()
            .all(|key| matches(r"^[a-f0-9]{64}$", s(&binding[key])))
            && matches(r"^[a-f0-9]{40}$", s(&binding["source_revision"]))
            && object(&binding["renderer_inputs"]).is_ok_and(|inputs| {
                inputs.len() == RENDERER_INPUTS.len()
                    && RENDERER_INPUTS.iter().all(|name| {
                        inputs
                            .get(*name)
                            .is_some_and(|hash| matches(r"^[a-f0-9]{64}$", s(hash)))
                    })
            }),
        "checked publisher-stage receipt differs from the actual saved-source build",
    )
}

#[cfg(test)]
mod tests;
