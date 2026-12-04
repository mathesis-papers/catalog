use crate::{
    common::*,
    content,
    github::{Api, Http, Ledger, APP, ORG, SITE},
    material_evidence,
    provider::{self, Provider},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
mod build_recovery;
mod citation_replay;
mod collection_intent;
mod collection_replay;
#[cfg(test)]
pub(crate) use collection_replay::test_actual as test_collection_cumulative;
#[cfg(test)]
mod collection_restore_tests;
mod host_preflight;
mod material_location;
mod publication_wait;
mod published_requeue;
mod restore_observation;
mod selection;
mod stage_adaptation;
pub(crate) use publication_wait::{
    require_complete as require_publication_readback, run as wait_for_publication,
    Budget as PublicationWaitBudget,
};
pub(crate) use selection::check_ready as validate_material_workspace;
pub(crate) use selection::validate_key as validate_material_key;
pub fn workspaces() -> Result<BTreeMap<String, String>> {
    let shared = std::env::var("CMA_COLLECTION_WORKSPACE")
        .or_else(|_| std::env::var("CMA_EXTERNAL_WORKSPACE"))
        .map_err(|_| Error::Invalid("configure existing Mathesis CMA workspace".into()))?;
    let external = std::env::var("CMA_EXTERNAL_WORKSPACE").unwrap_or_else(|_| shared.clone());
    Ok(BTreeMap::from([
        ("collection".into(), shared),
        ("external".into(), external),
    ]))
}

/// New admissions and recovery use the same lane fence before provider effects.
pub fn reconcile_provider(
    provider: &mut dyn Provider,
    state: &mut Value,
    save: &mut dyn FnMut(&Value) -> Result<()>,
    config: &Value,
    workspaces: &BTreeMap<String, String>,
) -> Result<()> {
    let other = if config["execution_mode"] == "isolated" {
        let workspace = s(&state["request"]["workspace_id"]);
        let lane = if state["lane"].is_null() {
            workspaces
                .iter()
                .find_map(|(lane, configured)| (configured == workspace).then_some(lane.as_str()))
                .ok_or_else(|| {
                    Error::Invalid("original workspace is outside configured lanes".into())
                })?
        } else {
            s(&state["lane"])
        };
        let peer = match lane {
            "collection" => "external",
            "external" => "collection",
            _ => return Err(Error::Invalid("unknown material lane".into())),
        };
        Some(
            workspaces
                .get(peer)
                .ok_or_else(|| Error::Invalid(format!("missing {peer} workspace")))?
                .as_str(),
        )
    } else {
        None
    };
    provider::reconcile(provider, state, save, other)
}
pub fn candidate_works(root: &Path) -> Result<Vec<Value>> {
    let mapping = read(&root.join("repositories.json"))?;
    let config = read(&root.join("production.json"))?;
    let works = read(&root.join("works.json"))?;
    let mut rows = Vec::new();
    for w in arr(&works["works"]) {
        let id = s(&w["work"]);
        if w["publication"] != "public"
            || mapping[id].is_null()
            || config["manual_reservations"][id] == w["current_version"]
        {
            continue;
        }
        let mut w = w.clone();
        w["repository_name"] = mapping[id].clone();
        rows.push(w);
    }
    rows.sort_by_key(|w| (s(&w["published_on"]).to_owned(), s(&w["work"]).to_owned()));
    Ok(rows)
}
pub fn public_detail(base: &str, w: &Value, http: &Http) -> Result<(String, Value)> {
    ensure(
        base == APP && w["publication"] == "public" && w["license"] == "CC-BY-4.0",
        "work outside public scope",
    )?;
    let id = urlpart(s(&w["work"]));
    match http.json(
        &format!(
            "{base}/api/v1/collected-papers/{id}?version={}",
            w["current_version"]
        ),
        8 * 1024 * 1024,
    ) {
        Ok(d) => {
            ensure(
                d["id"] == w["work"]
                    && same_version(&d["revision"], &w["current_version"])
                    && d["license"] == w["license"],
                "collected version differs",
            )?;
            Ok(("collection".into(), d))
        }
        Err(Error::Http { status: 404, .. }) => {
            let d = http.json(
                &format!("{base}/api/v1/papers/{}", urlpart(s(&w["record"]))),
                8 * 1024 * 1024,
            )?;
            ensure(
                d["summary"]["archive_consent"] == true
                    && !d["archive"].is_null()
                    && d["publication"]["version"] == w["current_version"],
                "external paper not archive eligible at version",
            )?;
            Ok(("external".into(), d))
        }
        Err(e) => Err(e),
    }
}
fn prepare(
    root: &Path,
    workspace: &Path,
    w: &Value,
    config: &Value,
    state: Option<&Value>,
    factory_stage: Option<&Path>,
) -> Result<(PathBuf, PathBuf, Value, String, Option<tempfile::TempDir>)> {
    ensure(
        state.is_none_or(|state| state.get("source_restore_recovery").is_none())
            || factory_stage.is_some(),
        "consumed source restore requires a freshly checked publisher stage",
    )?;
    let p = state.map(|state| state["identity"]["paper"].clone()).unwrap_or_else(|| json!({"id":w["work"],"version":w["current_version"],"title":w["title"],"repository":format!("{ORG}/{}",s(&w["repository_name"]))}));
    let navigation = state
        .map(material_location::repository)
        .unwrap_or_else(|| s(&p["repository"]));
    // A saved source pack keeps its authoring identity, but renders with the
    // currently admitted template. Published jobs already reach this through
    // adapt_template; first-publication recoveries must take the same import
    // path after resume_build, without another provider operation.
    let production_pin = s(&config["template_commit"]);
    let production_template = workspace.join("templates").join(production_pin);
    let stage_selection = if let (Some(state), Some(stage)) = (
        state.filter(|state| {
            state["phase"] == "sources_saved" || stage_adaptation::pending_restore(state)
        }),
        factory_stage,
    ) {
        content::checkout(
            "mathesis-papers/paper-template",
            &production_template,
            Some(production_pin),
        )?;
        Some(stage_adaptation::select(
            root,
            stage,
            state,
            &production_template,
            config,
        )?)
    } else {
        None
    };
    let pin = stage_selection
        .as_ref()
        .map(|selected| s(&selected.binding["template_commit"]))
        .or_else(|| {
            state
                .filter(|s| s["phase"] != "sources_saved" && !stage_adaptation::pending_restore(s))
                .and_then(|s| {
                    s["template_adaptation"]["template_commit"]
                        .as_str()
                        .or_else(|| s["identity"]["template_commit"].as_str())
                })
        })
        .unwrap_or(production_pin)
        .to_owned();
    let template = if let Some(selected) = &stage_selection {
        selected.template.clone()
    } else {
        let template = workspace.join("templates").join(&pin);
        content::checkout("mathesis-papers/paper-template", &template, Some(&pin))?;
        template
    };
    let folder = workspace.join(format!(
        "job-{}",
        digest(&json!({"work":p["id"],"version":p["version"]}))
    ));
    fs::create_dir_all(&folder)?;
    write(
        &folder.join("cohort.json"),
        &json!({"schema":"mathesis.serial-cohort.v1","papers":[p]}),
    )?;
    let source = folder.join("papers").join(s(&p["id"]));
    let paper_pin = state.and_then(|s| {
        s["publication_base"]
            .as_str()
            .or_else(|| s["paper_commit"].as_str())
    });
    let head = content::checkout_at(s(&p["repository"]), navigation, &source, paper_pin)?;
    let projection = folder.join("frozen-input");
    let projection = if let Some(state) = state {
        if state["input_packet"].is_null() {
            None
        } else {
            provider::restore_projection(&state["input_packet"], &projection)?;
            Some(projection)
        }
    } else {
        let stage = factory_stage.ok_or_else(|| {
            Error::Invalid("material admission requires checked publisher projection".into())
        })?;
        let packet = provider::projection_packet(
            &stage.join("output/papers").join(s(&w["repository_name"])),
            s(&config["api_base"]),
        )?;
        provider::restore_projection(&packet, &projection)?;
        Some(projection)
    };
    let (skill, allow) = authoring_policy(root, &folder, config, state, &Http::new()?)?;
    let (mut repo, run, mut env) = content::prepare_at(
        &folder,
        &p,
        &template,
        allow,
        None,
        projection.as_deref(),
        Some(&skill),
        navigation,
    )?;
    if let Some(state) = state {
        let mut expected = state["identity"].clone();
        expected["template_commit"] = json!(pin);
        ensure(
            env["identity"] == expected,
            "saved production input changed",
        )?;
    }
    let mut owned_attempt = None;
    if let Some(selected) = stage_selection {
        // Frozen projection bytes define the authoring identity. An existing
        // book's exact Git checkout defines the originals that import retains.
        let (authored, attempt) = stage_adaptation::recovery_attempt(
            &source,
            &repo,
            &folder.join("publisher-recovery").join(&pin),
            &head,
        )?;
        repo = authored;
        owned_attempt = Some(attempt);
        env["repository_path"] = json!(repo);
        env["paper_control"] = json!(content::paper_args_at(&repo, &[], Some(&template))?);
        env["publisher_stage"] = selected.binding;
        env["production_template_path"] = json!(production_template);
        write(&run.join("envelope.json"), &env)?;
    }
    Ok((repo, run, env, head, owned_attempt))
}

fn authoring_policy(
    root: &Path,
    folder: &Path,
    config: &Value,
    state: Option<&Value>,
    fetch: &dyn crate::doi::Fetch,
) -> Result<(PathBuf, bool)> {
    let current_skill = root.join("skills/mathesis-paper-production/SKILL.md");
    let mut skill = current_skill.clone();
    if let Some(state) = state {
        if state["identity"]["skill_sha256"] != sha(&fs::read(&current_skill)?) {
            let commit = s(&state["catalog_commit"]);
            full_sha(commit)?;
            let bytes = fetch.fetch(&format!("https://raw.githubusercontent.com/mathesis-papers/catalog/{commit}/skills/mathesis-paper-production/SKILL.md"), 256 * 1024)?;
            ensure(
                state["identity"]["skill_sha256"] == sha(&bytes),
                "original skill bytes differ",
            )?;
            skill = folder.join("original-production-skill.md");
            atomic(&skill, &bytes)?;
        }
    }
    let allow = state
        .map(|state| state["identity"]["allow_request_registration"] == true)
        .unwrap_or(config["allow_request_registration"] == true);
    Ok((skill, allow))
}

#[cfg(test)]
#[path = "hosted/authoring_policy_tests.rs"]
mod authoring_policy_tests;

struct PreparedSource {
    repo: PathBuf,
    run: PathBuf,
    attempt: Option<tempfile::TempDir>,
}

/// Prepare actual saved bytes and compare the complete publisher deployment.
/// No provider is available here and this helper does not save a Ledger state.
fn prepare_source_files(
    root: &Path,
    workspace: &Path,
    work: Option<&Value>,
    config: &Value,
    state: &Value,
    ledger: &mut Ledger<'_>,
    factory_stage: Option<&Path>,
) -> Result<PreparedSource> {
    let work = work
        .ok_or_else(|| Error::Invalid("saved work absent from current public inventory".into()))?;
    ensure(
        work["current_version"] == state["identity"]["paper"]["version"],
        "public paper version changed",
    )?;
    public_detail(s(&config["api_base"]), work, &Http::new()?)?;
    let (repo, run, _, _, attempt) =
        prepare(root, workspace, work, config, Some(state), factory_stage)?;
    restore_sources(ledger, state, &repo, &run)?;
    stage_book_rebase(root, state, &repo, &run, ledger.api, factory_stage)?;
    if run.join("source-template-adaptation.json").is_file() {
        let path = run.join("source-template-adaptation.json");
        let mut adaptation = read(&path)?;
        adaptation["source_inventory_sha256"] = json!(digest(&content::source_inventory(&repo)?));
        write(&path, &adaptation)?;
    }
    Ok(PreparedSource { repo, run, attempt })
}

fn ready_source(
    workspace: &Path,
    state: &Value,
    prepared: PreparedSource,
    factory_stage: Option<&Path>,
) -> Result<Value> {
    let PreparedSource { repo, run, attempt } = prepared;
    let mut envelope = read(&run.join("envelope.json"))?;
    // Saved-source import can install the admitted native layer into a legacy
    // book. Its earlier preparation selected the external template launcher.
    // Project the actual post-import control before binding host QA to this run.
    let control = content::paper_args_at(
        &repo,
        &[],
        envelope["template_path"].as_str().map(Path::new),
    )?;
    envelope["paper_control"] = json!(control);
    envelope["hosted_job"] = material_evidence::job_binding(state);
    write(&run.join("envelope.json"), &envelope)?;
    write(
        &workspace.join("ready.json"),
        &json!({"key":state["key"],"run":run,"repository":repo,"factory_stage":factory_stage}),
    )?;
    if let Some(attempt) = attempt {
        let _ = attempt.keep();
    }
    Ok(json!({"state":"ready_for_host_qa","run":run,"repository":repo}))
}

fn commit_source_restore(
    workspace: &Path,
    state: &mut Value,
    prepared: PreparedSource,
    ledger: &mut Ledger<'_>,
    factory_stage: Option<&Path>,
) -> Result<Value> {
    let admitted = stage_adaptation::admit_restore(state, &prepared.repo, &prepared.run)?;
    // One conditional write owns the SDK-authorized transition. A conflict
    // drops this attempt and leaves both the original held state and ready
    // marker untouched. No provider or host execution is available here.
    ledger.save(&admitted)?;
    *state = admitted;
    ready_source(workspace, state, prepared, factory_stage)
}
pub fn recover_publication(ledger: &mut Ledger<'_>, state: &mut Value) -> Result<bool> {
    if state["publication_intent"].is_null() {
        return Ok(false);
    }
    let repository = material_location::slug(state)?;
    let remote = ledger.api.state(repository).map_err(|err| {
        if collection_intent::pending(state) {
            collection_intent::retry_read(err)
        } else {
            err
        }
    })?;
    let actual: Value = remote
        .entries
        .iter()
        .map(|(n, r)| (n.clone(), json!({"sha":r["sha"],"mode":r["mode"]})))
        .collect();
    if actual == state["publication_intent"]["source_tree"] {
        if collection_intent::pending(state) && state["phase"] == "sources_saved" {
            collection_intent::recover_exact(ledger, state, &remote)?;
            return Ok(true);
        }
        state["phase"] = json!("publication_pending");
        state["published_commit"] = json!(remote.parent);
        state["expected_manifest"] = state["publication_intent"]["manifest"].clone();
        ledger.save(state)?;
        return Ok(true);
    }
    if collection_intent::pending(state) {
        collection_intent::permit_retry(state, &remote)?;
        return Ok(false);
    }
    let base = state["publication_base"]
        .as_str()
        .or_else(|| state["paper_commit"].as_str())
        .unwrap_or("");
    if remote.parent != base {
        return Err(Error::Conflict(
            "paper advanced; inspect original saved output without new authoring".into(),
        ));
    }
    Ok(false)
}
fn wait(ledger: &mut Ledger<'_>, state: &mut Value, stage: &str, e: &Error) -> Result<()> {
    state["waiting_stage"] = json!(stage);
    state["last_error"] =
        json!({"reason":e.to_string().chars().take(1000).collect::<String>(),"observed_at":now()});
    if let Error::Http {
        status,
        code,
        field,
        ..
    } = e
    {
        state["last_error"]["status"] = json!(status);
        state["last_error"]["code"] = json!(code);
        state["last_error"]["field"] = json!(field);
    }
    ledger.save(state)
}
fn save_sources(
    ledger: &mut Ledger<'_>,
    provider: &mut dyn Provider,
    state: &mut Value,
) -> Result<()> {
    let prefix = provider::artifact_prefix(state)?;
    let handoff = provider.file(state, &format!("{prefix}handoff.json"))?;
    let pack = provider.file(state, &format!("{prefix}sources.tar.gz"))?;
    let receipt: Value = serde_json::from_slice(&handoff)?;
    ensure(
        receipt["identity"] == state["identity"] && receipt["archive_sha256"] == sha(&pack),
        "source receipt differs",
    )?;
    state["phase"] = json!("sources_saved");
    state["source_archive_sha256"] = receipt["archive_sha256"].clone();
    state["visualization"] = receipt["result"]["visualization"].clone();
    ledger.put(
        state,
        BTreeMap::from([
            (
                format!("sources/{}/handoff.json", s(&state["key"])),
                handoff,
            ),
            (format!("sources/{}/sources.tar.gz", s(&state["key"])), pack),
        ]),
    )
}
fn restore_sources(ledger: &mut Ledger<'_>, state: &Value, repo: &Path, run: &Path) -> Result<()> {
    let approved = &state["validated_handoff"];
    let prefix = if approved.is_object() {
        let prefix = s(&approved["prefix"]);
        ensure(
            prefix.starts_with(&format!("validated/{}/", s(&state["key"]))),
            "validated handoff belongs to another job",
        )?;
        prefix.to_owned()
    } else {
        format!("sources/{}/", s(&state["key"]))
    };
    let manifest = if approved.is_object() {
        let bytes = ledger
            .get_bytes(&format!("{prefix}archive-manifest.json"))?
            .ok_or_else(|| Error::Retryable("missing saved manifest".into()))?;
        ensure(
            approved["manifest_sha256"] == sha(&bytes),
            "validated manifest differs",
        )?;
        let v: Value = serde_json::from_slice(&bytes)?;
        ensure(v["key"] == state["key"], "validated handoff key differs")?;
        v
    } else {
        Value::Null
    };
    let mut get = |name: &str| -> Result<Vec<u8>> {
        let data = ledger
            .get_bytes(&format!("{prefix}{name}"))?
            .ok_or_else(|| {
                Error::Retryable("durable source pack missing; never restart authoring".into())
            })?;
        if approved.is_object() {
            ensure(
                manifest["files"][name]["sha256"] == sha(&data)
                    && manifest["files"][name]["bytes"].as_u64() == Some(data.len() as u64),
                "validated handoff artifact differs",
            )?;
        }
        Ok(data)
    };
    let handoff_bytes = get("handoff.json")?;
    let handoff: Value = serde_json::from_slice(&handoff_bytes)?;
    let pack = get("sources.tar.gz")?;
    let env = read(&run.join("envelope.json"))?;
    let mut expected = state["identity"].clone();
    expected["template_commit"] = env["identity"]["template_commit"].clone();
    ensure(
        env["identity"] == expected,
        "saved recovery identity changed",
    )?;
    let adapted = env["identity"]["template_commit"] != state["identity"]["template_commit"];
    if adapted {
        full_sha(s(&env["identity"]["template_commit"]))?;
        ensure(
            Path::new(s(&env["template_path"]))
                .join("docs/layer-mathesis/mathesis")
                .is_file(),
            "saved recovery requires an admitted native template",
        )?;
    }
    let source = PathBuf::from(s(&env["source_repository_path"]));
    let original = if env["publisher_stage"].is_object() {
        ensure(
            cmd(&["git", "rev-parse", "HEAD"], Some(&source))?
                == env["publisher_stage"]["source_revision"],
            "publisher recovery original source revision changed",
        )?;
        let original = content::tracked_tree(&source)?;
        // Collection-to-book conversion already proves its source relocation
        // through attach_history/migration_tree. Only an existing original book
        // has publication-added tracked originals missing from an older pack.
        Some(if original.contains_key(".mathesis/book.json") {
            original
        } else {
            content::Tree::new()
        })
    } else {
        None
    };
    let retained_originals = provider::import_sources(
        &handoff,
        &pack,
        state,
        repo,
        run,
        adapted,
        approved.is_object(),
        manifest.get("formalization_pin"),
        original.as_ref().map(|original| provider::SourceRecovery {
            native_template: Path::new(s(&env["template_path"])),
            original,
        }),
    )?;
    // The independent SDK consumes and hashes these exact saved JSON bytes.
    // Preserve the original wire representation in the existing run artifact.
    atomic(&run.join("cma-handoff.json"), &handoff_bytes)?;
    content::attach_history(
        &source,
        repo,
        s(&state["identity"]["paper"]["id"]),
        &state["identity"]["paper"]["version"],
        s(&state["paper_commit"]),
    )?;
    if adapted || env["publisher_stage"].is_object() {
        write(
            &run.join("source-template-adaptation.json"),
            &json!({"schema":"mathesis.saved-source-template-adaptation.v1",
                "key":state["key"],"identity":state["identity"],
                "original_source_archive_sha256":state["source_archive_sha256"],
                "consumed_source_archive_sha256":sha(&pack),"handoff_prefix":prefix,
                "validated_handoff":state["validated_handoff"],
                "template_commit":env["identity"]["template_commit"],
                "template_manifest_sha256":sha(&fs::read(repo.join("template.d/mathesis.manifest.json"))?),
                "publisher_stage":env["publisher_stage"],
                "retained_source_revision":env["publisher_stage"]["source_revision"],
                "retained_originals":retained_originals,
                "retained_originals_scope":"original_git_source_at_import",
                "source_inventory_sha256":digest(&content::source_inventory(repo)?)}),
        )?;
    }
    Ok(())
}
pub fn reconcile(
    root: &Path,
    workspace: &Path,
    config: &Value,
    ledger: &mut Ledger<'_>,
    provider: &mut dyn Provider,
    workspaces: &BTreeMap<String, String>,
    factory_stage: Option<&Path>,
) -> Result<Value> {
    reconcile_with_readback(
        root,
        workspace,
        config,
        ledger,
        provider,
        workspaces,
        factory_stage,
        &Http::new()?,
        false,
    )
}

/// Recover original durable jobs while a separate projection operation failed.
/// This never admits a new work/version or replaces an existing provider intent.
pub fn reconcile_saved(
    root: &Path,
    workspace: &Path,
    config: &Value,
    ledger: &mut Ledger<'_>,
    provider: &mut dyn Provider,
    workspaces: &BTreeMap<String, String>,
    factory_stage: Option<&Path>,
) -> Result<Value> {
    reconcile_with_readback(
        root,
        workspace,
        config,
        ledger,
        provider,
        workspaces,
        factory_stage,
        &Http::new()?,
        true,
    )
}

/// Operator recovery of exactly one existing original material job. Selection
/// changes no provider, source, stage, permission or shared-capacity gate.
pub fn reconcile_saved_key(
    root: &Path,
    workspace: &Path,
    config: &Value,
    ledger: &mut Ledger<'_>,
    provider: &mut dyn Provider,
    workspaces: &BTreeMap<String, String>,
    factory_stage: Option<&Path>,
    key: &str,
) -> Result<Value> {
    selection::validate_key(key)?;
    reconcile_selected_with_readback(
        root,
        workspace,
        config,
        ledger,
        provider,
        workspaces,
        factory_stage,
        &Http::new()?,
        true,
        Some(key),
    )
}

pub(crate) fn owns_material_job(job: &Value) -> bool {
    // Durable material intents have carried this schema since their first
    // producer, with no kind discriminator. Missing newer optional fields does
    // not change ownership; another protocol must not enter render recovery.
    job["schema"] == "mathesis.cma-content.v1"
        && job["kind"].is_null()
        && job["identity"]["paper"]["id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
}

fn refresh_material_location(
    root: &Path,
    state: &mut Value,
    ledger: &mut Ledger<'_>,
) -> Result<()> {
    let location = material_location::authenticate(root, state, ledger.api)?;
    if let Some(location) = location {
        ensure(
            state["material_repository_location"].is_null()
                || state["material_repository_location"] == location,
            "saved material location changed independently",
        )?;
        if state["material_repository_location"].is_null() {
            state["material_repository_location"] = location;
            ledger.save(state)?;
        }
    } else {
        ensure(
            state["material_repository_location"].is_null(),
            "reviewed material location disappeared",
        )?;
    }
    Ok(())
}

fn reconcile_with_readback(
    root: &Path,
    workspace: &Path,
    config: &Value,
    ledger: &mut Ledger<'_>,
    provider: &mut dyn Provider,
    workspaces: &BTreeMap<String, String>,
    factory_stage: Option<&Path>,
    readback_http: &dyn crate::doi::Fetch,
    saved_only: bool,
) -> Result<Value> {
    reconcile_selected_with_readback(
        root,
        workspace,
        config,
        ledger,
        provider,
        workspaces,
        factory_stage,
        readback_http,
        saved_only,
        None,
    )
}

fn reconcile_selected_with_readback(
    root: &Path,
    workspace: &Path,
    config: &Value,
    ledger: &mut Ledger<'_>,
    provider: &mut dyn Provider,
    workspaces: &BTreeMap<String, String>,
    factory_stage: Option<&Path>,
    readback_http: &dyn crate::doi::Fetch,
    saved_only: bool,
    key: Option<&str>,
) -> Result<Value> {
    if let Some(key) = key {
        selection::validate_key(key)?;
        ensure(saved_only, "a material key requires saved-only recovery")?;
        selection::check_ready(workspace, key)?;
    }
    let all = ledger.jobs()?;
    // Resolve the exact original before admission, observations, checkpoints or
    // ready handling. The unfiltered snapshot still owns capacity accounting.
    let mut jobs = selection::jobs(&all, key)?;
    if let Some(key) = key {
        let original = ledger.get(key)?;
        ensure(
            original.as_ref() == jobs.first(),
            "selected original material path changed or does not match the ledger snapshot",
        )?;
    }
    let capacity = config["authoring_concurrency"].as_u64().unwrap_or(1);
    admission(&all, capacity)?;
    let mut ready = None;
    let mut source_restores = Vec::new();
    let mut selected_publication_readback = None;
    let works = read(&root.join("works.json"))?;
    let http = Http::new()?;
    for state in &mut jobs {
        let current_version = arr(&works["works"]).iter().any(|work| {
            work["work"] == state["identity"]["paper"]["id"]
                && work["current_version"] == state["identity"]["paper"]["version"]
        });
        if current_version {
            if let Err(error) = refresh_material_location(root, state, ledger) {
                wait(ledger, state, "material_repository_location", &error)?;
                continue;
            }
        }
        if let Some(stage) = factory_stage.filter(|_| published_requeue::eligible(state)) {
            let recovery = published_requeue::recover(
                root,
                workspace,
                stage,
                config,
                ledger,
                state,
                readback_http,
            );
            if key.is_some() {
                selected_publication_readback =
                    Some(selection::publication_observation(state, &recovery));
            }
            source_restores.push(match recovery {
                Ok(true) => json!({"key":state["key"],"state":"published","recovery":"selected_factory_template"}),
                Ok(false) => json!({"key":state["key"],"state":"deferred","recovery":"selected_factory_template","reason":"Original publication has not passed current public readback."}),
                Err(error) => json!({"key":state["key"],"state":"deferred","recovery":"selected_factory_template","reason":error.to_string().chars().take(1000).collect::<String>()}),
            });
            continue;
        }
        let host_recovery = if ready.is_none()
            && factory_stage.is_some()
            && state["phase"] == "needs_attention"
            && state["blocked_stage"] == "source_restore"
        {
            config["saved_host_preflight_recovery"].get(s(&state["key"]))
        } else {
            None
        };
        if let Some(recovery) = host_recovery {
            let work = arr(&works["works"])
                .iter()
                .find(|work| work["work"] == state["identity"]["paper"]["id"]);
            let recovered = host_preflight::prepare_and_commit(
                state,
                config,
                recovery,
                ledger,
                |candidate, ledger| {
                    prepare_source_files(
                        root,
                        workspace,
                        work,
                        config,
                        candidate,
                        ledger,
                        factory_stage,
                    )
                },
            );
            match recovered {
                Ok(Some(prepared)) => {
                    ready = Some(ready_source(workspace, state, prepared, factory_stage)?);
                    source_restores.push(json!({"key":state["key"],"state":"ready_for_host_qa","recovery":"host_preflight"}));
                    continue;
                }
                Ok(None) => {}
                Err(error) => {
                    // Do not replace the exact frozen failure that the finite
                    // operator intent binds, including after a failed CAS.
                    source_restores.push(json!({"key":state["key"],"state":"deferred","recovery":"host_preflight", "reason":error.to_string().chars().take(1000).collect::<String>()}));
                    continue;
                }
            }
        }
        let recovery = match build_recovery::select(
            config,
            state,
            current_version,
            factory_stage.is_some(),
        ) {
            Ok(recovery) => recovery,
            Err(error) => {
                source_restores.push(json!({"key":state["key"],"state":"deferred","recovery":"saved_build_recovery","reason":error.to_string().chars().take(1000).collect::<String>()}));
                continue;
            }
        };
        match transition(
            "resume_build",
            state,
            json!({"recovery":recovery,"toolchain_image":config["toolchain_image"],"observed_at":now()}),
        ) {
            Ok(true) => ledger.save(state)?,
            Ok(false) => {}
            Err(e) => {
                wait(ledger, state, "saved_build_recovery", &e)?;
                continue;
            }
        }
        if state["waiting_stage"] == "saved_build_recovery" {
            state.as_object_mut().unwrap().remove("waiting_stage");
            state.as_object_mut().unwrap().remove("last_error");
            ledger.save(state)?;
        }
        if state["phase"] == "published" {
            let _ = provider::cleanup(provider, state, &mut |s| ledger.save(s));
            let current = arr(&works["works"])
                .iter()
                .find(|w| w["work"] == state["identity"]["paper"]["id"]);
            if !current
                .map(|w| w["current_version"] == state["identity"]["paper"]["version"])
                .unwrap_or(false)
            {
                continue;
            }
            // A prior caller may have stamped its planned migration instead of
            // the template in the successful build. Verify that publication
            // before allowing SDK policy to decide whether another render is due.
            let publication = if key.is_some() {
                // An explicit selected recovery needs this call's actual
                // readback, not the ordinary same-stamp repair fast path.
                readback(ledger, state, readback_http)
            } else {
                repair_published_template(ledger, state, readback_http)
            };
            if key.is_some() {
                selected_publication_readback =
                    Some(selection::publication_observation(state, &publication));
            }
            match publication {
                Ok(true) => {}
                Ok(false) => continue,
                Err(e) => {
                    wait(ledger, state, "public_readback", &e)?;
                    continue;
                }
            }
            let template = match published_requeue::selected_template(
                root,
                workspace,
                factory_stage,
                state,
                config,
            ) {
                Ok(template) => template,
                Err(error) => {
                    wait(ledger, state, "material_template_selection", &error)?;
                    continue;
                }
            };
            if transition("adapt_template", state, json!({"template_commit":template}))? {
                ledger.save(state)?;
            } else {
                continue;
            }
        }
        if state["phase"] == "needs_attention" {
            if ready.is_none()
                && factory_stage.is_some()
                && stage_adaptation::pending_restore(state)
            {
                let work = arr(&works["works"])
                    .iter()
                    .find(|work| work["work"] == state["identity"]["paper"]["id"]);
                let preflight = (|| {
                    stage_adaptation::available_restore(state)?;
                    prepare_source_files(
                        root,
                        workspace,
                        work,
                        config,
                        state,
                        ledger,
                        factory_stage,
                    )
                })();
                let prepared = restore_observation::preflight(
                    ledger,
                    state,
                    factory_stage.unwrap(),
                    preflight,
                )?;
                let outcome = prepared.and_then(|prepared| {
                    commit_source_restore(workspace, state, prepared, ledger, factory_stage)
                });
                match outcome {
                    Ok(value)=>{source_restores.push(json!({"key":state["key"],"state":"ready_for_host_qa"}));ready=Some(value);},
                    Err(error)=>source_restores.push(json!({"key":state["key"],"state":"deferred","reason":error.to_string().chars().take(1000).collect::<String>()})),
                }
            }
            continue;
        }
        if state["phase"] == "sources_saved" {
            match recover_publication(ledger, state) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => {
                    if collection_intent::pending(state) && matches!(&e, Error::Retryable(_)) {
                        wait(ledger, state, "publication_reservation", &e)?;
                        continue;
                    }
                    state["phase"] = json!("needs_attention");
                    state["blocked_stage"] = json!("publication_fence");
                    wait(ledger, state, "publication_fence", &e)?;
                    continue;
                }
            }
        }
        if state["phase"] == "publication_pending" {
            let publication = readback(ledger, state, readback_http);
            if key.is_some() {
                selected_publication_readback =
                    Some(selection::publication_observation(state, &publication));
            }
            match publication {
                Ok(_) => {}
                Err(e) => wait(ledger, state, "public_readback", &e)?,
            }
            continue;
        }
        if matches!(s(&state["phase"]), "intent" | "provisioning" | "authoring") {
            if let Err(e) =
                reconcile_provider(provider, state, &mut |s| ledger.save(s), config, workspaces)
            {
                wait(ledger, state, "provider", &e)?;
                continue;
            }
            state.as_object_mut().unwrap().remove("waiting_stage");
            state.as_object_mut().unwrap().remove("last_error");
            ledger.save(state)?;
        }
        if state["phase"] == "sources_ready" {
            if let Err(e) = save_sources(ledger, provider, state) {
                wait(ledger, state, "source_retrieval", &e)?;
                continue;
            }
        }
        if state["phase"] == "sources_saved" {
            let _ = provider::cleanup(provider, state, &mut |s| ledger.save(s));
            if ready.is_some() {
                continue;
            }
            let work = arr(&works["works"])
                .iter()
                .find(|w| w["work"] == state["identity"]["paper"]["id"]);
            let result =
                prepare_source_files(root, workspace, work, config, state, ledger, factory_stage);
            match result {
                Ok(prepared) => {
                    if prepared
                        .run
                        .join("source-template-adaptation.json")
                        .is_file()
                    {
                        state["source_template_adaptation"] =
                            read(&prepared.run.join("source-template-adaptation.json"))?;
                        ledger.save(state)?;
                    }
                    ready = Some(ready_source(workspace, state, prepared, factory_stage)?);
                }
                Err(e) => {
                    let transient = matches!(
                        e,
                        Error::Retryable(_)
                            | Error::Dependency(_)
                            | Error::Io(_)
                            | Error::Http { .. }
                    );
                    if !transient {
                        state["phase"] = json!("needs_attention");
                        state["blocked_stage"] = json!("source_restore");
                    }
                    wait(ledger, state, "source_restore", &e)?;
                }
            }
        }
    }
    let fresh = ledger.jobs()?;
    let mut lane_slots = BTreeMap::new();
    for lane in arr(&config["lanes"]) {
        let lane = s(lane);
        let scope = AdmissionScope::new(
            provider.new_operation_origin(),
            workspaces
                .get(lane)
                .ok_or_else(|| Error::Invalid(format!("missing {lane} workspace")))?,
        )?;
        lane_slots.insert(lane.to_owned(), admission_scoped(&fresh, capacity, &scope)?);
    }
    // Saved configurations can predate lanes. Retain their SDK-derived status
    // without granting fresh admission to an unconfigured workspace. Capture
    // availability before this pass spends slots on newly admitted jobs.
    let capacity_available = if lane_slots.is_empty() {
        admission(&fresh, capacity)? > 0
    } else {
        lane_slots.values().any(|slots| *slots > 0)
    };
    let known: BTreeSet<_> = fresh
        .iter()
        .filter(|j| owns_material_job(j))
        .map(|j| {
            (
                s(&j["identity"]["paper"]["id"]).to_owned(),
                j["identity"]["paper"]["version"].as_u64(),
            )
        })
        .collect();
    let mut admitted = Vec::new();
    if lane_slots.values().any(|slots| *slots > 0) && !saved_only {
        for w in candidate_works(root)? {
            if known.contains(&(s(&w["work"]).to_owned(), w["current_version"].as_u64())) {
                continue;
            }
            let (lane, _) = public_detail(s(&config["api_base"]), &w, &http)?;
            if !arr(&config["lanes"]).iter().any(|v| v == &lane) {
                continue;
            }
            if lane_slots.get(&lane).copied().unwrap_or(0) == 0 {
                continue;
            }
            let (_repo, _run, env, head, _attempt) =
                prepare(root, workspace, &w, config, None, factory_stage)?;
            let packet = provider::projection_packet(
                Path::new(s(&env["input_projection_path"])),
                s(&config["api_base"]),
            )?;
            let mut state = provider::intent(
                &env,
                &head,
                &cmd(&["git", "rev-parse", "HEAD"], Some(root))?,
                &workspaces[&lane],
                &lane,
                Some(&packet),
                provider.new_operation_origin(),
            )?;
            let key = s(&state["key"]).to_owned();
            if ledger.get(&key)?.is_some() {
                continue;
            }
            if !ledger.admit(&state, capacity)? {
                lane_slots.insert(lane, 0);
                continue;
            }
            *lane_slots.get_mut(&lane).unwrap() -= 1;
            if let Err(e) = reconcile_provider(
                provider,
                &mut state,
                &mut |s| ledger.save(s),
                config,
                workspaces,
            ) {
                wait(ledger, &mut state, "provider", &e)?;
            }
            admitted.push(w["work"].clone());
            jobs.push(state);
        }
    }
    let mut result=ready.unwrap_or_else(||json!({"state":if !capacity_available{"waiting_for_original_job"}else if !admitted.is_empty(){"authoring_started"}else{"waiting_or_up_to_date"},"admitted":admitted}));
    let latest = ledger.jobs()?;
    let mut lanes = BTreeMap::new();
    for (lane, workspace) in workspaces {
        let scope = AdmissionScope::new(provider.new_operation_origin(), workspace)?;
        lanes.insert(lane, admission_status(&latest, capacity, &scope)?);
    }
    result["lane_capacity"] = serde_json::to_value(lanes)?;
    result["source_restores"] = json!(source_restores);
    let mut phases = json!({});
    for state in &jobs {
        let p = s(&state["phase"]);
        phases[p] = json!(phases[p].as_u64().unwrap_or(0) + 1);
    }
    result["admission_mode"] = json!(if saved_only {
        "saved_only"
    } else {
        "new_and_saved"
    });
    if let Some(key) = key {
        result["selected_key"] = json!(key);
        if let Some(observation) = selected_publication_readback {
            result["selected_publication_readback"] = observation;
        }
    }
    result["phases"] = phases;
    result["needs_attention"] = json!(jobs
        .iter()
        .filter(|j| j["phase"] == "needs_attention")
        .map(|j| j["key"].clone())
        .collect::<Vec<_>>());
    result["waiting"] = json!(jobs
        .iter()
        .filter(|j| j["waiting_stage"].is_string() && j["phase"] != "published")
        .map(|j| json!({"key":j["key"],"stage":j["waiting_stage"],"error":j["last_error"]}))
        .collect::<Vec<_>>());
    Ok(result)
}
pub fn record_build_failure(
    root: &Path,
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    run: &Path,
) -> Result<()> {
    // The original checked cumulative publication may retry a failed write
    // without consuming another source-restore or host-build capability.
    let cumulative = run.join("source-template-adaptation.json");
    if state["phase"] == "sources_saved"
        && read(&cumulative)
            .ok()
            .is_some_and(|r| r["collection_conversion_archive"].is_object())
        && read(&run.join("checkpoint.json"))
            .ok()
            .is_some_and(|c| c["last_failure"]["stage"] == "publication")
    {
        return retain_build_evidence(root, ledger, state, run, false);
    }
    state["phase"] = json!("needs_attention");
    state["blocked_stage"] = json!("host_build_or_publication");
    retain_build_evidence(root, ledger, state, run, false)
}

fn retain_build_evidence(
    root: &Path,
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    run: &Path,
    checked: bool,
) -> Result<()> {
    let evidence = material_evidence::capture(root, run, Some(state), checked)?;
    let inventory = evidence.inventory();
    let prefix = format!("checks/{}/{}/", s(&state["key"]), digest(&inventory));
    let export_error = evidence.export(run).err().map(|e| e.to_string());
    state["latest_checks"] = json!({"prefix":prefix,"sha256":inventory,
        "receipt":evidence.receipt,"export":if let Some(e)=&export_error{json!({"status":"failed","reason":e})}else{json!({"status":"complete","directory":"qa-receipt"})}});
    if let Some(c) = evidence
        .reports
        .get("checkpoint.json")
        .and_then(|b| serde_json::from_slice::<Value>(b).ok())
    {
        if c["last_failure"].is_object() {
            state["last_failure"] = c["last_failure"].clone()
        } else if c["active_check"].is_object() {
            state["last_failure"] = json!({"stage":c["active_check"]["name"],"type":"InterruptedCheck","started_at":c["active_check"]["started_at"]});
        }
    }
    ledger.put(
        state,
        evidence
            .reports
            .into_iter()
            .map(|(n, d)| (format!("{prefix}{n}"), d))
            .collect(),
    )?;
    if let Some(reason) = export_error {
        if checked {
            return Err(Error::Invalid(format!(
                "material QA export failed: {reason}"
            )));
        }
        // The original failed/interrupted check remains the failure authority.
        eprintln!("material QA export failed; JSON retained in latest_checks: {reason}");
    }
    Ok(())
}
fn tree_entries(tree: &content::Tree) -> BTreeMap<String, Value> {
    tree.iter()
        .map(|(n, (d, m))| {
            (
                n.clone(),
                json!({"path":n,"type":"blob","sha":blob_sha(d),"mode":m}),
            )
        })
        .collect()
}

/// Book blobs come from the saved base. Registration can read canonical issues.
struct SavedBook<'a>(&'a content::Tree, Option<&'a mut dyn Api>);
impl Api for SavedBook<'_> {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        missing: bool,
    ) -> Result<Option<Value>> {
        if let Some(registration) = self.1.as_mut().filter(|_| {
            method == "GET"
                && body.is_none()
                && path.starts_with(&format!("/repos/{}/issues/", crate::curation::QUEUE))
        }) {
            return registration.call(method, path, body, missing);
        }
        Err(Error::Invalid(
            "saved book replay permits only saved blobs and canonical registration reads".into(),
        ))
    }
    fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
        let (data, mode) = self
            .0
            .get(s(&entry["path"]))
            .ok_or_else(|| Error::Invalid("saved book blob missing".into()))?;
        ensure(
            entry["sha"] == blob_sha(data) && entry["mode"] == *mode,
            "saved book blob identity differs",
        )?;
        Ok(data.clone())
    }
}

// Current SDK projections may add schema fields (for example kind and optional
// version labels). Preserve every original value, including array membership;
// additive fields in the independently checked projection are not an overwrite.
fn preserves_values(old: &Value, new: &Value) -> bool {
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .all(|(k, v)| b.get(k).is_some_and(|w| preserves_values(v, w))),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(v, w)| preserves_values(v, w))
        }
        _ => old == new,
    }
}

/// Replay the ordinary publisher's snapshot and admitted layer updater. Exact
/// tree equality admits their effects, not a namespace or a manifest supplied
/// by the moving remote. All other source, metadata, hooks and modes stay fixed.
pub fn book_publication_tree(
    original: &content::Tree,
    base: &str,
    p: &Value,
    projection: &Path,
    template: &Path,
) -> Result<content::Tree> {
    book_publication_tree_with_navigation(original, base, p, projection, template, BTreeMap::new())
}

fn book_publication_tree_with_navigation(
    original: &content::Tree,
    base: &str,
    p: &Value,
    projection: &Path,
    template: &Path,
    navigation: BTreeMap<String, Vec<u8>>,
) -> Result<content::Tree> {
    full_sha(base)?;
    let repo = s(&p["repository"])
        .split('/')
        .nth(1)
        .ok_or_else(|| Error::Invalid("invalid repo".into()))?;
    let paper = read(&projection.join("paper.json"))?;
    let previous: Value = serde_json::from_slice(
        &original
            .get("paper.json")
            .ok_or_else(|| Error::Invalid("saved paper missing".into()))?
            .0,
    )?;
    let mapping: Value = serde_json::from_slice(
        &original
            .get(".mathesis/book.json")
            .ok_or_else(|| Error::Invalid("saved book mapping missing".into()))?
            .0,
    )?;
    ensure(
        mapping["work"] == p["id"]
            && mapping["version"] == p["version"]
            && previous["work"]["work"] == p["id"]
            && previous["work"]["current_version"] == p["version"]
            && paper["work"]["work"] == p["id"]
            && paper["work"]["current_version"] == p["version"],
        "book rebase requires the exact saved work/version",
    )?;
    // The current publisher projection may use the consumer's renamed route,
    // while the book retains the original source registration. Its mathematics,
    // authors, proof pin and frozen artifacts must still be the same edition.
    let mut frozen_paper = previous;
    frozen_paper["work"]["repository_name"] = paper["work"]["repository_name"].clone();
    frozen_paper["files"]["source"]["path"] = json!("source.archive");
    frozen_paper["files"]["source"]
        .as_object_mut()
        .ok_or_else(|| Error::Invalid("saved source metadata missing".into()))?
        .remove("original_path");
    ensure(
        preserves_values(&frozen_paper, &paper),
        "current publication changed frozen paper metadata",
    )?;
    // The saved material base can precede the ordinary publisher's first
    // versioned archive. Replay only its exact sealed three-file addition;
    // the live snapshot validator and final full-tree fence remain unchanged.
    let replay = citation_replay::baseline(original, projection)?;
    let archive_base = replay.as_ref().unwrap_or(original);
    let remote = crate::github::State {
        branch: "main".into(),
        parent: base.into(),
        tree: String::new(),
        entries: tree_entries(archive_base),
    };
    let mut api = SavedBook(archive_base, None);
    let runtime = crate::publisher::book_deployment_plan(
        &mut api,
        repo,
        &remote,
        projection,
        template,
        navigation,
        &mut crate::book_runtime::Runtime::default(),
    )?;
    let updates = runtime.files;
    let mut expected = original.clone();
    for n in runtime.managed {
        if !updates.contains_key(&n) {
            expected.remove(&n);
        }
    }
    for (n, data) in updates {
        let mode = runtime
            .modes
            .get(&n)
            .cloned()
            .unwrap_or_else(|| "100644".into());
        expected.insert(n, (data, mode));
    }
    Ok(expected)
}

fn replay_saved_book(
    original: &content::Tree,
    base: &str,
    state: &Value,
    projection: &Path,
    template: &Path,
    api: &mut dyn Api,
) -> Result<content::Tree> {
    let mut paper = state["identity"]["paper"].clone();
    let location = &state["material_repository_location"];
    let destination = material_location::repository(state);
    let repo = material_location::slug(state)?;
    let work = s(&paper["id"]);
    let mut navigation = BTreeMap::new();
    if location.is_object() {
        // Both hosted callers have just authenticated this reviewed same-provider
        // move against the frozen source and exact saved/current repository trees.
        let old = s(&paper["repository"]);
        let legacy = old
            .strip_prefix(&format!("{ORG}/"))
            .ok_or_else(|| Error::Invalid("invalid original material repository".into()))?;
        let stage = projection
            .ancestors()
            .nth(3)
            .ok_or_else(|| Error::Invalid("missing checked publisher plan".into()))?;
        let plan = read(&stage.join("plan.json"))?;
        let aliases = arr(&plan["config"]["repository_aliases"][work]);
        ensure(
            plan["mapping"][work] == repo
                && aliases.first().is_some_and(|alias| alias == legacy)
                && location["original_repository"] == old
                && location["current_repository"] == destination
                && location["work"] == work
                && location["version"] == paper["version"],
            "saved material navigation differs from the checked publisher plan",
        )?;
        let revision = s(&plan["config"]["template_commit"]);
        full_sha(revision)?;
        ensure(
            cmd(&["git", "rev-parse", "HEAD"], Some(template))? == revision
                && cmd(
                    &["git", "status", "--porcelain", "--untracked-files=no"],
                    Some(template),
                )?
                .is_empty(),
            "saved material navigation requires the checked publisher template",
        )?;
        let info = api
            .repo(repo, false)?
            .ok_or_else(|| Error::Retryable("material destination unavailable".into()))?;
        let provider_id = location["provider_repository_id"]
            .as_u64()
            .filter(|id| *id > 0);
        ensure(
            provider_id.is_some()
                && info["id"].as_u64() == provider_id
                && info["full_name"] == destination
                && info["private"] == false
                && info["archived"] == false,
            "material destination identity differs",
        )?;
        let remote = crate::github::State {
            branch: "main".into(),
            parent: base.into(),
            tree: String::new(),
            entries: tree_entries(original),
        };
        let saved = [
            "paper.json",
            ".mathesis/generated.json",
            "site.toml",
            "README.md",
        ]
        .into_iter()
        .map(|name| {
            let (bytes, mode) = original
                .get(name)
                .ok_or_else(|| Error::Invalid(format!("saved navigation input missing: {name}")))?;
            ensure(
                mode == "100644",
                format!("saved navigation input mode differs: {name}"),
            )?;
            Ok((name.into(), bytes.clone()))
        })
        .collect::<Result<_>>()?;
        navigation = crate::registration::relocate(
            &mut SavedBook(original, Some(api)),
            repo,
            &remote,
            template,
            &saved,
            work,
            crate::registration::AliasNavigation {
                aliases,
                provider_id,
                lookup: &mut |requested| {
                    // The saved location was just checked against this exact
                    // original identity and destination provider ID. Reuse that
                    // admitted observation when root metadata already follows
                    // the current route; other aliases still need their own
                    // reviewed continuity.
                    if requested == old {
                        Ok(info.clone())
                    } else {
                        Err(Error::Conflict(
                            "additional material repository alias lacks reviewed continuity".into(),
                        ))
                    }
                },
            },
        )?;
    }
    paper["repository"] = json!(destination);
    book_publication_tree_with_navigation(original, base, &paper, projection, template, navigation)
}

pub fn checked_book_rebase(
    original: &content::Tree,
    expected: &content::Tree,
    remote: &crate::github::State,
) -> Result<BTreeSet<String>> {
    ensure(
        expected.len() == remote.entries.len()
            && tree_entries(expected).iter().all(|(n, e)| {
                remote.entries.get(n).is_some_and(|r| {
                    r["sha"] == e["sha"] && r["mode"] == e["mode"] && r["type"] == e["type"]
                })
            }),
        "paper advanced outside exact publisher book deployment",
    )?;
    Ok(original
        .keys()
        .chain(expected.keys())
        .filter(|n| original.get(*n) != expected.get(*n))
        .cloned()
        .collect())
}

/// The expected Git tree already admits the exact file deletion. Git cannot
/// represent the empty directory that can remain in the disposable checkout.
/// Remove only empty ancestors of those paths so filesystem-based layout
/// validation receives the same installed tree.
fn prune_removed_parents(repo: &Path, removed: &Path) -> Result<()> {
    let mut parent = removed.parent();
    while let Some(dir) = parent.filter(|dir| *dir != repo) {
        match fs::remove_dir(dir) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) if error.kind() == std::io::ErrorKind::DirectoryNotEmpty => break,
            Err(error) => return Err(error.into()),
        }
        parent = dir.parent();
    }
    Ok(())
}

fn stage_book_rebase(
    root: &Path,
    state: &Value,
    repo: &Path,
    run: &Path,
    api: &mut dyn Api,
    factory_stage: Option<&Path>,
) -> Result<()> {
    let env = read(&run.join("envelope.json"))?;
    if env["publisher_stage"].is_object() {
        let stage = factory_stage
            .ok_or_else(|| Error::Invalid("checked publisher stage is missing".into()))?;
        stage_adaptation::verify_environment(root, stage, state, &env)?;
    }
    let source = Path::new(s(&env["source_repository_path"]));
    let original = content::tracked_tree(source)?;
    let existing_book = original.contains_key(".mathesis/book.json");
    if !existing_book && !env["publisher_stage"].is_object() {
        return Ok(());
    }
    let base = state["publication_base"]
        .as_str()
        .or_else(|| state["paper_commit"].as_str())
        .unwrap_or("");
    ensure(
        cmd(&["git", "rev-parse", "HEAD"], Some(source))? == base,
        "saved publication base differs from source checkout",
    )?;
    let name = material_location::slug(state)?;
    let remote = api.state(name)?;
    if remote.parent == base && !env["publisher_stage"].is_object() {
        return Ok(());
    }
    if !existing_book && env["publisher_stage"].is_object() && collection_intent::pending(state) {
        collection_intent::permit_retry(state, &remote)?;
    } else {
        ensure(
            state["publication_intent"].is_null(),
            "reconcile original uncertain publication before rebasing",
        )?;
    }
    let stage = factory_stage
        .ok_or_else(|| Error::Conflict("book rebase needs checked publisher projection".into()))?;
    let projection = stage.join("output/papers").join(name);
    if !existing_book {
        if remote.parent != base && state["material_repository_location"].is_object() {
            let archive = collection_replay::stage(
                state,
                &original,
                &remote,
                repo,
                stage,
                Path::new(s(&env["template_path"])),
                api,
            )?;
            let path = run.join("source-template-adaptation.json");
            let mut adaptation = read(&path)?;
            adaptation["collection_conversion_archive"] = archive;
            write(&path, &adaptation)?;
        } else {
            checked_collection_source_restore(
                &original,
                repo,
                base,
                state,
                &remote,
                api,
                &projection,
            )?;
        }
        return record_source_restore_tree(repo, run, &env, &remote);
    }
    let expected = replay_saved_book(
        &original,
        base,
        state,
        &projection,
        Path::new(s(&env["template_path"])),
        api,
    )?;
    let changed = checked_book_rebase(&original, &expected, &remote)?;
    let mut removed = Vec::new();
    for n in changed {
        let path = confined(repo, &n)?;
        if let Some((data, mode)) = expected.get(&n) {
            put_file(&path, data, mode)?;
        } else {
            match fs::symlink_metadata(&path) {
                Ok(_) => fs::remove_file(&path)?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
            }
            removed.push(path);
        }
    }
    for path in removed {
        prune_removed_parents(repo, &path)?;
    }
    if env["publisher_stage"].is_object() {
        record_source_restore_tree(repo, run, &env, &remote)?;
    }
    Ok(())
}

// Collections keep their separate migration and publication control fence. The
// stage receipt must bind the actual remote even though no template-file rebase
// needs to be copied into the authored book.
fn checked_collection_source_restore(
    original: &content::Tree,
    repo: &Path,
    base: &str,
    state: &Value,
    remote: &crate::github::State,
    api: &mut dyn Api,
    projection: &Path,
) -> Result<()> {
    let mut paper = state["identity"]["paper"].clone();
    paper["repository"] = json!(material_location::repository(state));
    let authored = content::working_tree(repo)?;
    content::migration_tree(
        original,
        &authored,
        s(&paper["id"]),
        &paper["version"],
        base,
    )?;
    if remote.parent == base {
        checked_book_rebase(original, original, remote)?;
    } else {
        let changed = checked_control_rebase(original, remote, &paper, api, Some(projection))?;
        ensure(
            !changed.contains("formalization/nodes.json") && !changed.contains(".mathesis/generated.json"),
            "collection metadata advanced; prepare current metadata in the authored book before source restoration",
        )?;
    }
    Ok(())
}

fn record_source_restore_tree(
    repo: &Path,
    run: &Path,
    env: &Value,
    remote: &crate::github::State,
) -> Result<()> {
    stage_adaptation::verify_installed(repo, &env["publisher_stage"])?;
    full_sha(&remote.parent)?;
    full_sha(&remote.tree)?;
    let path = run.join("source-template-adaptation.json");
    let mut adaptation = read(&path)?;
    ensure(
        adaptation["publisher_stage"] == env["publisher_stage"]
            && adaptation["retained_originals"].is_object(),
        "source adaptation lost the checked publisher stage",
    )?;
    adaptation["template_manifest_sha256"] =
        env["publisher_stage"]["template_manifest_sha256"].clone();
    adaptation["checked_remote_revision"] = json!(remote.parent);
    adaptation["checked_remote_tree"] = json!(remote.tree);
    adaptation["retained_originals_sha256"] =
        json!(sha(&packed(&adaptation["retained_originals"])));
    adaptation["source_inventory_sha256"] = json!(digest(&content::source_inventory(repo)?));
    write(&path, &adaptation)?;
    Ok(())
}
/// Admit a rebase only when every changed path is exact current publisher
/// deployment code/metadata, and every mathematical/frozen/history byte agrees.
pub fn checked_control_rebase(
    original: &content::Tree,
    remote: &crate::github::State,
    p: &Value,
    api: &mut dyn Api,
    projection: Option<&Path>,
) -> Result<BTreeSet<String>> {
    let repo = s(&p["repository"])
        .split('/')
        .nth(1)
        .ok_or_else(|| Error::Invalid("invalid repo".into()))?;
    let mut controls = crate::collection::deployment_files();
    crate::control_pin::Retention::default().preserve(api, repo, remote, &mut controls)?;
    let names: BTreeSet<_> = original
        .keys()
        .chain(remote.entries.keys())
        .cloned()
        .collect();
    let changed: BTreeSet<_> = names
        .into_iter()
        .filter(|n| {
            original.get(n).map(|(d, m)| (blob_sha(d), m.as_str()))
                != remote
                    .entries
                    .get(n)
                    .map(|r| (s(&r["sha"]).to_owned(), s(&r["mode"])))
        })
        .collect();
    let metadata = ["formalization/nodes.json", ".mathesis/generated.json"];
    if metadata.iter().any(|n| changed.contains(*n)) {
        let projection = projection.ok_or_else(|| {
            Error::Conflict("metadata rebase needs exact checked projection".into())
        })?;
        for n in metadata {
            let data = fs::read(confined(projection, n)?)?;
            ensure(
                remote.entries.get(n).map(|e| &e["sha"]) == Some(&json!(blob_sha(&data))),
                "current metadata differs from checked projection",
            )?;
            controls.insert(n.into(), data);
        }
        let mut old: Value = serde_json::from_slice(&original["formalization/nodes.json"].0)?;
        let mut new: Value = serde_json::from_slice(&controls["formalization/nodes.json"])?;
        for v in [&mut old, &mut new] {
            for n in v["nodes"]
                .as_array_mut()
                .ok_or_else(|| Error::Invalid("invalid nodes".into()))?
            {
                ensure(n["next_step"].is_string(), "unexpected display copy")?;
                n.as_object_mut().unwrap().remove("next_step");
            }
        }
        ensure(
            old == new,
            "formalization statements or verification changed",
        )?;
        let mut old: Value = serde_json::from_slice(&original[".mathesis/generated.json"].0)?;
        let mut new: Value = serde_json::from_slice(&controls[".mathesis/generated.json"])?;
        ensure(
            new["sha256"]["formalization/nodes.json"] == sha(&controls["formalization/nodes.json"]),
            "new node hash differs",
        )?;
        for v in [&mut old, &mut new] {
            v.as_object_mut().unwrap().remove("snapshot_identity");
            v["sha256"]
                .as_object_mut()
                .unwrap()
                .remove("formalization/nodes.json");
        }
        ensure(old == new, "frozen paper inputs changed")?;
    }
    const RETIRED: &str = ".mathesis/deploy-pages.py";
    if changed.contains(RETIRED) {
        let original_legacy = original.get(RETIRED).ok_or_else(|| {
            Error::Conflict("retired control was not part of the saved input".into())
        })?;
        ensure(
            original_legacy.1 == "100644"
                && sha(&original_legacy.0)
                    == "db515d5270f13f406460d5b7a781f9d6e4541b449507e91e393ac921c5c2b99c"
                && !remote.entries.contains_key(RETIRED),
            "retired deployment control differs or remains active",
        )?;
    }
    ensure(
        changed
            .iter()
            .all(|n| controls.contains_key(n) || n == crate::collection::MARKER || n == RETIRED)
            && original.contains_key(crate::collection::MARKER)
            && remote.entries.contains_key(crate::collection::MARKER)
            && !original.contains_key(".mathesis/book.json")
            && !remote.entries.contains_key(".mathesis/book.json"),
        "paper advanced outside exact publisher deployment controls",
    )?;
    let old = content::owned_collection(original, s(&p["id"]), &p["version"])?;
    let new: Value =
        serde_json::from_slice(&api.blob(repo, &remote.entries[crate::collection::MARKER])?)?;
    let stable = |mut m: Value| {
        for f in ["sha256", "git_blobs"] {
            if let Some(obj) = m[f].as_object_mut() {
                for n in controls.keys() {
                    obj.remove(n);
                }
                obj.remove(RETIRED);
            }
        }
        m
    };
    ensure(
        stable(old) == stable(new.clone()),
        "collection ownership/frozen identity changed",
    )?;
    ensure(
        object(&new["sha256"])?.keys().collect::<BTreeSet<_>>()
            == object(&new["git_blobs"])?.keys().collect(),
        "collection inventory differs",
    )?;
    for (n, h) in object(&new["git_blobs"])? {
        ensure(
            remote.entries.get(n).map(|e| &e["sha"]) == Some(h)
                && remote.entries[n]["mode"] == "100644",
            "current ownership differs",
        )?;
    }
    for (n, d) in &controls {
        ensure(
            remote.entries.get(n).map(|e| &e["sha"]) == Some(&json!(blob_sha(d)))
                && new["sha256"][n] == sha(d),
            "deployment controls differ from checked publisher",
        )?;
    }
    Ok(changed)
}
pub fn publish_checked(root: &Path, workspace: &Path, ledger: &mut Ledger<'_>) -> Result<Value> {
    let ready = read(&workspace.join("ready.json"))?;
    let run = Path::new(s(&ready["run"]));
    let mut state = ledger
        .get(s(&ready["key"]))?
        .ok_or_else(|| Error::Invalid("missing job".into()))?;
    refresh_material_location(root, &mut state, ledger)?;
    if recover_publication(ledger, &mut state)? {
        return Ok(state);
    }
    ensure(
        state["phase"] == "sources_saved",
        "job not awaiting publication",
    )?;
    let env = read(&run.join("envelope.json"))?;
    let repo = Path::new(s(&env["repository_path"]));
    let source = Path::new(s(&env["source_repository_path"]));
    if env["publisher_stage"].is_object() {
        let stage = ready["factory_stage"]
            .as_str()
            .ok_or_else(|| Error::Invalid("checked publisher stage is missing".into()))?;
        stage_adaptation::verify_environment(root, Path::new(stage), &state, &env)?;
        stage_adaptation::verify_installed(repo, &env["publisher_stage"])?;
    }
    content::checked_run(repo, run)?;
    // Capture the current build before any publication-side fence can fail.
    // Historical products/build_receipt fields are never used as this evidence.
    retain_build_evidence(root, ledger, &mut state, run, true)?;
    let p = state["identity"]["paper"].clone();
    let repository = material_location::slug(&state)?.to_owned();
    let remote = ledger.api.state(&repository)?;
    let original = content::tracked_tree(source)?;
    let mut rebased = BTreeSet::new();
    let mut cumulative_rebase = Value::Null;
    let cumulative_collection = !original.contains_key(".mathesis/book.json")
        && env["publisher_stage"].is_object()
        && state["material_repository_location"].is_object();
    let base = state["publication_base"]
        .as_str()
        .or_else(|| state["paper_commit"].as_str())
        .unwrap_or("")
        .to_owned();
    if cumulative_collection {
        let adaptation = read(&run.join("source-template-adaptation.json"))?;
        if adaptation["collection_conversion_archive"].is_object() {
            ensure(
                adaptation["checked_remote_revision"] == remote.parent
                    && adaptation["checked_remote_tree"] == remote.tree
                    && remote.parent != base,
                "checked cumulative collection publication base changed",
            )?;
        }
    }
    if remote.parent != base {
        if cumulative_collection && collection_intent::pending(&state) {
            collection_intent::permit_retry(&state, &remote)?;
        } else {
            ensure(
                state["publication_intent"].is_null(),
                "reconcile original uncertain publication before rebasing",
            )?;
        }
        let projection = ready["factory_stage"]
            .as_str()
            .map(|p| Path::new(p).join("output/papers").join(&repository));
        if original.contains_key(".mathesis/book.json") {
            ensure(
                cmd(&["git", "rev-parse", "HEAD"], Some(source))? == base,
                "saved publication base differs from source checkout",
            )?;
            let projection = projection.as_deref().ok_or_else(|| {
                Error::Conflict("book rebase needs checked publisher projection".into())
            })?;
            let template = Path::new(s(&env["template_path"]));
            ensure(
                cmd(&["git", "rev-parse", "HEAD"], Some(template))?
                    == env["identity"]["template_commit"]
                    && (env["publisher_stage"].is_object()
                        || env["identity"]["template_commit"]
                            == read(&root.join("production.json"))?["template_commit"]),
                "checked template differs from admitted production pin",
            )?;
            let expected =
                replay_saved_book(&original, &base, &state, projection, template, ledger.api)?;
            rebased = checked_book_rebase(&original, &expected, &remote)?;
            let checked = content::working_tree(repo)?;
            ensure(
                rebased.iter().all(|n| checked.get(n) == expected.get(n)),
                "checked book lacks publisher advance; rebuild without new authoring",
            )?;
        } else if env["publisher_stage"].is_object()
            && state["material_repository_location"].is_object()
        {
            ensure(
                cmd(&["git", "rev-parse", "HEAD"], Some(source))? == base,
                "saved collection base differs from the source checkout",
            )?;
            let stage = ready["factory_stage"].as_str().ok_or_else(|| {
                Error::Conflict("collection rebase needs checked publisher projection".into())
            })?;
            let adaptation = read(&run.join("source-template-adaptation.json"))?;
            rebased = collection_replay::publication(
                &state,
                &original,
                &remote,
                repo,
                Path::new(stage),
                Path::new(s(&env["template_path"])),
                &adaptation,
                ledger.api,
            )?;
        } else {
            rebased = {
                let mut navigation_paper = p.clone();
                navigation_paper["repository"] = json!(material_location::repository(&state));
                checked_control_rebase(
                    &original,
                    &remote,
                    &navigation_paper,
                    ledger.api,
                    projection.as_deref(),
                )?
            };
        }
        let archive_hash = state["source_archive_sha256"].clone();
        let rebase = json!({"from_commit":base,"to_commit":remote.parent,"paths":rebased,"source_archive_sha256":archive_hash,"observed_at":now()});
        if cumulative_collection {
            cumulative_rebase = rebase;
        } else {
            if !state["publication_rebase_history"].is_array() {
                state["publication_rebase_history"] = json!([])
            }
            state["publication_rebase_history"]
                .as_array_mut()
                .unwrap()
                .push(rebase);
            state["publication_base"] = json!(remote.parent);
            ledger.save(&state)?;
        }
    }
    let works = read(&root.join("works.json"))?;
    let w = arr(&works["works"])
        .iter()
        .find(|w| w["work"] == p["id"])
        .ok_or_else(|| Error::Invalid("missing current work".into()))?;
    public_detail(
        s(&read(&root.join("publisher.json"))?["api_base"]),
        w,
        &Http::new()?,
    )?;
    run_git(repo, &["add", "."])?;
    run_git(
        repo,
        &[
            "-c",
            "user.name=Mathesis materials",
            "-c",
            "user.email=contact@chrono-ai.fun",
            "commit",
            "--allow-empty",
            "-m",
            "Prepare checked exact-version paper materials",
        ],
    )?;
    let tree = content::tracked_tree(repo)?;
    if cumulative_rebase.is_null() {
        reserve_book(ledger.api, s(&p["id"]))?;
    }
    let files: BTreeMap<_, _> = tree
        .iter()
        .map(|(n, (d, _))| (n.clone(), d.clone()))
        .collect();
    let modes: BTreeMap<_, _> = tree
        .iter()
        .map(|(n, (_, m))| (n.clone(), m.clone()))
        .collect();
    let mut build_receipt = json!({"checkpoint":read(&run.join("checkpoint.json"))?,"source_inventory_sha256":digest(&content::source_inventory(repo)?),"toolchain_image":read(&root.join("production.json"))?["toolchain_image"]});
    if env["publisher_stage"].is_object() {
        build_receipt["publisher_stage"] = env["publisher_stage"].clone();
    }
    if run.join("source-template-adaptation.json").is_file() {
        build_receipt["source_template_adaptation"] =
            read(&run.join("source-template-adaptation.json"))?;
    }
    let source_tree = json!(files
        .iter()
        .map(|(n, d)| (n.clone(), json!({"sha":blob_sha(d),"mode":modes[n]})))
        .collect::<serde_json::Map<_, _>>());
    let manifest = read(&repo.join("_site/mathesis-materials.json"))?;
    if cumulative_rebase.is_object() {
        collection_intent::admit(
            &mut state,
            &remote,
            cumulative_rebase,
            source_tree,
            manifest,
            build_receipt,
        )?;
    } else {
        state["build_receipt"] = build_receipt;
        state["publication_intent"] = json!({"source_tree":source_tree,"manifest":manifest});
    }
    let managed = |p: &str| original.contains_key(p) || tree.contains_key(p) || rebased.contains(p);
    if collection_intent::pending(&state) {
        collection_intent::publish(ledger, &mut state, remote, &files, &modes, &managed)?;
        return Ok(state);
    }
    ledger.save(&state)?;
    let receipt = ledger.api.sync(
        &repository,
        &files,
        &managed,
        "Publish checked bilingual paper materials",
        Some(remote),
        &modes,
    )?;
    state["phase"] = json!("publication_pending");
    state["published_commit"] = receipt["after"].clone();
    state["expected_manifest"] = state["publication_intent"]["manifest"].clone();
    ledger.save(&state)?;
    Ok(state)
}
fn reserve_book(api: &mut dyn Api, work: &str) -> Result<()> {
    let control_state = api.state("catalog")?;
    let mut control: Value =
        serde_json::from_slice(&api.blob("catalog", &control_state.entries["publisher.json"])?)?;
    let mut books: BTreeSet<_> = arr(&control["book_works"])
        .iter()
        .map(|v| s(v).to_owned())
        .collect();
    if !books.insert(work.into()) {
        return Ok(());
    }
    control["book_works"] = json!(books);
    let controls = BTreeMap::from([("publisher.json".into(), packed(&control))]);
    api.sync(
        "catalog",
        &controls,
        &|p| p == "publisher.json",
        "Reserve checked authored paper from collection refresh",
        Some(control_state),
        &BTreeMap::new(),
    )?;
    Ok(())
}
fn run_git(repo: &Path, args: &[&str]) -> Result<()> {
    let mut a = vec!["git".into()];
    a.extend(args.iter().map(|s| s.to_string()));
    run(&a, Some(repo))
}

/// Only the adaptation retained by publish_checked belongs to this build.
/// The top-level adaptation describes restored inputs and may be newer than
/// the published work; template_adaptation is merely the SDK's migration plan.
fn checked_publication_template(state: &Value) -> Result<Option<&str>> {
    let receipt = &state["build_receipt"];
    let adaptation = &receipt["source_template_adaptation"];
    stage_adaptation::verify_receipt(state, adaptation, receipt)?;
    if adaptation.is_null() {
        return Ok(None); // Older receipts retain their existing legacy fallback.
    }
    let checkpoint = &receipt["checkpoint"];
    let hash = |v: &Value| matches(r"^[a-f0-9]{64}$", s(v));
    let completed: BTreeSet<_> = arr(&checkpoint["completed_checks"])
        .iter()
        .filter(|c| c["finished_at"].is_string())
        .map(|c| s(&c["name"]))
        .collect();
    ensure(
        adaptation["schema"] == "mathesis.saved-source-template-adaptation.v1"
            && state["identity"].is_object()
            && adaptation["identity"] == state["identity"]
            && state["key"].is_string()
            && adaptation["key"] == state["key"]
            && hash(&state["source_archive_sha256"])
            && adaptation["original_source_archive_sha256"] == state["source_archive_sha256"]
            && hash(&adaptation["consumed_source_archive_sha256"])
            && adaptation["validated_handoff"] == state["validated_handoff"]
            && (state["validated_handoff"].is_object()
                || adaptation["consumed_source_archive_sha256"] == state["source_archive_sha256"])
            && hash(&adaptation["template_manifest_sha256"])
            && hash(&receipt["source_inventory_sha256"])
            && checkpoint["state"] == "local_checks_passed"
            && checkpoint["active_check"].is_null()
            && checkpoint["last_failure"].is_null()
            && checkpoint["source_sha256"] == receipt["source_inventory_sha256"]
            && checkpoint["visualization"] == state["visualization"]
            && [
                "Validate EPUB editions",
                "Inspect rendered pages",
                "Inspect PDFs, slides and video",
            ]
            .iter()
            .all(|name| completed.contains(name))
            && state["expected_manifest"].is_object()
            && state["publication_intent"]["manifest"] == state["expected_manifest"],
        "checked template receipt does not match this publication",
    )?;
    full_sha(s(&adaptation["template_commit"]))?;
    // adaptation.source_inventory_sha256 records the import, before rendering
    // can measure narration/update sources. The checked inventory is above.
    Ok(adaptation["template_commit"].as_str())
}

fn verify_published_template(ledger: &mut Ledger<'_>, state: &Value) -> Result<()> {
    let repository = material_location::slug(state)?;
    // Publisher-owned snapshots, history and admitted layers may advance the
    // default branch before readback. The receipt belongs to this immutable
    // publication, whose exact tree and template bytes still have to match.
    let published = s(&state["published_commit"]);
    full_sha(published)?;
    let prefix = format!("/repos/{ORG}/{repository}/git");
    let commit = ledger
        .api
        .call("GET", &format!("{prefix}/commits/{published}"), None, false)?
        .ok_or_else(|| Error::Retryable("published commit unavailable".into()))?;
    ensure(
        commit["sha"] == published,
        "published commit receipt differs",
    )?;
    let tree_sha = s(&commit["tree"]["sha"]);
    full_sha(tree_sha)?;
    let data = ledger
        .api
        .call(
            "GET",
            &format!("{prefix}/trees/{tree_sha}?recursive=1"),
            None,
            false,
        )?
        .ok_or_else(|| Error::Retryable("published tree unavailable".into()))?;
    ensure(
        data["sha"] == tree_sha && data["truncated"] != true && data["tree"].is_array(),
        "published tree receipt differs or is incomplete",
    )?;
    let entries: BTreeMap<_, _> = arr(&data["tree"])
        .iter()
        .filter(|row| row["type"] != "tree")
        .map(|row| (s(&row["path"]).to_owned(), row.clone()))
        .collect();
    let tree: Value = entries
        .iter()
        .map(|(name, row)| (name.clone(), json!({"sha":row["sha"],"mode":row["mode"]})))
        .collect();
    ensure(
        tree == state["publication_intent"]["source_tree"],
        "checked template publication differs from saved publication tree",
    )?;
    let entry = entries
        .get("template.d/mathesis.manifest.json")
        .ok_or_else(|| Error::Invalid("published template manifest missing".into()))?;
    let bytes = ledger.api.blob(repository, entry)?;
    ensure(
        entry["mode"] == "100644"
            && entry["type"] == "blob"
            && entry["sha"] == blob_sha(&bytes)
            && sha(&bytes)
                == state["build_receipt"]["source_template_adaptation"]["template_manifest_sha256"],
        "checked template manifest differs from published bytes",
    )
}

fn repair_published_template(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    http: &dyn crate::doi::Fetch,
) -> Result<bool> {
    let Some(template) = checked_publication_template(state)? else {
        return Ok(true);
    };
    if state["last_published_template"] == template {
        return Ok(true);
    }
    readback(ledger, state, http)
}

pub fn readback(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    http: &dyn crate::doi::Fetch,
) -> Result<bool> {
    let checked_template = checked_publication_template(state)?.map(str::to_owned);
    let manifest = state["expected_manifest"].clone();
    let base = s(&manifest["site_url"]);
    let original = s(&state["identity"]["paper"]["repository"]);
    let repository = material_location::repository(state);
    let slug = original
        .split('/')
        .nth(1)
        .ok_or_else(|| Error::Invalid("invalid repo".into()))?;
    let current_base = format!("{SITE}/{}/", material_location::slug(state)?);
    ensure(
        base == format!("{SITE}/{slug}/") || base == current_base,
        "unexpected material site",
    )?;
    let projected = if base != current_base {
        crate::collection::relocate_materials(&manifest, slug, material_location::slug(state)?)?
    } else {
        manifest.clone()
    };
    let runs: Value = serde_json::from_slice(&http.fetch(
        &format!(
            "https://api.github.com/repos/{repository}/actions/runs?head_sha={}&per_page=100",
            s(&state["published_commit"])
        ),
        4 * 1024 * 1024,
    )?)?;
    let Some(deployed) = arr(&runs["workflow_runs"]).iter().find(|r| {
        r["path"] == ".github/workflows/pages.yml"
            && r["head_sha"] == state["published_commit"]
            && r["status"] == "completed"
            && r["conclusion"] == "success"
    }) else {
        return Ok(false);
    };
    let current: Value = serde_json::from_slice(&http.fetch(
        &format!("{current_base}mathesis-materials.json"),
        1024 * 1024,
    )?)?;
    if current != manifest && current != projected {
        return Ok(false);
    }
    let observed_base = s(&current["site_url"]);
    let navigate = |url: &str| -> Result<String> {
        crate::publisher::media_url(observed_base, url)?;
        let path = url
            .strip_prefix(observed_base)
            .ok_or_else(|| Error::Invalid("material receipt URL differs".into()))?;
        Ok(format!("{current_base}{path}"))
    };
    content::check_material_products(&current, &state["visualization"])?;
    if let Some(reading) = current["reading"].as_object() {
        for url in reading.values() {
            crate::publisher::media_url(observed_base, s(url))?;
            ensure(
                String::from_utf8_lossy(&http.fetch(&navigate(s(url))?, 8 * 1024 * 1024)?)
                    .to_lowercase()
                    .contains("<html"),
                "reading readback failed",
            )?;
        }
    }
    for slide in arr(&current["slides"]) {
        for field in ["pdf_url", "notes_url"] {
            crate::publisher::media_url(observed_base, s(&slide[field]))?;
            ensure(
                http.fetch(&navigate(s(&slide[field]))?, 128 * 1024 * 1024)?
                    .starts_with(b"%PDF-"),
                "slide readback failed",
            )?;
        }
    }
    for video in arr(&current["videos"]) {
        crate::publisher::media_url(observed_base, s(&video["mp4_url"]))?;
        ensure(
            http.fetch(&navigate(s(&video["mp4_url"]))?, 256 * 1024 * 1024)?
                .get(4..8)
                == Some(b"ftyp"),
            "film readback failed",
        )?;
    }
    for visual in arr(&current["visualizations"]) {
        crate::publisher::media_url(observed_base, s(&visual["url"]))?;
        ensure(
            String::from_utf8_lossy(&http.fetch(&navigate(s(&visual["url"]))?, 8 * 1024 * 1024)?)
                .to_lowercase()
                .contains("<html"),
            "visual readback failed",
        )?;
    }
    if checked_template.is_some() {
        verify_published_template(ledger, state)?;
    }
    if state["phase"] == "published" && checked_template.is_none() {
        return Ok(true); // No checked evidence authorizes changing a legacy stamp.
    }
    let template = checked_template.map(Value::String).unwrap_or_else(|| {
        state["template_adaptation"]["template_commit"]
            .as_str()
            .or_else(|| state["identity"]["template_commit"].as_str())
            .map(|s| json!(s))
            .unwrap_or(Value::Null)
    });
    if state["phase"] == "published" {
        // A metadata correction is not a new publication or a new receipt.
        if state["last_published_template"] != template {
            state["last_published_template"] = template;
            ledger.save(state)?;
        }
        return Ok(true);
    }
    state["pages_receipt"] =
        json!({"run_id":deployed["id"],"head_sha":deployed["head_sha"],"conclusion":"success"});
    state["phase"] = json!("published");
    state["last_published_template"] = template;
    state["published_at"] = json!(now());
    state["products"] = json!({"story":"published","slides":"published","video":if arr(&current["videos"]).is_empty(){"pending"}else{"published"},"visualization":state["visualization"]["decision"]});
    ledger.save(state)?;
    Ok(true)
}

#[cfg(test)]
mod publication_template_tests {
    use super::*;
    use crate::{doi::Fetch, github::State};
    use std::cell::Cell;

    mod requeue {
        include!("hosted/published_requeue/tests.rs");
    }

    const ORIGINAL: &str = "88758ae8979dc316442ab8ec6e8de45442a2e36b";
    const PLANNED: &str = "d4dbffed13e867a6e67e938689ee159f477b47c8";
    const EXECUTED: &str = "5cdf555de3c77d55930693454002e3c42b0b3e77";
    const ARCHIVE: &str = "aaed4513576beb3a6cf970d616293bf401f6737f7d94b2da8797790d412ac172";
    const KEY: &str = "2bb1817dbe1be03c3ed382ed4da02a3bcac7c54dd05b873e2d928f68acf760c1";
    const MANIFEST: &[u8] =
        include_bytes!("../tests/fixtures/executed-template-5cdf-manifest.json");

    struct Git {
        paper: State,
        publication: State,
        historical_available: bool,
        truncated: bool,
        reads: Vec<String>,
        template: Vec<u8>,
        job: Value,
        writes: usize,
        concurrent_update: bool,
    }
    impl Api for Git {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            assert_eq!(method, "GET", "historical verification is read-only");
            assert!(body.is_none());
            self.reads.push(path.into());
            if !self.historical_available {
                return Err(Error::Retryable("historical evidence unavailable".into()));
            }
            if path == format!("/repos/{ORG}/fixture/git/commits/{}", "e".repeat(40)) {
                if self.concurrent_update {
                    self.job["concurrent_operator"] = json!("preserve");
                }
                return Ok(Some(
                    json!({"sha":self.publication.parent,"tree":{"sha":self.publication.tree}}),
                ));
            }
            if path
                == format!(
                    "/repos/{ORG}/fixture/git/trees/{}?recursive=1",
                    self.publication.tree
                )
            {
                let rows: Vec<_> = self
                    .publication
                    .entries
                    .iter()
                    .map(|(name, row)| {
                        let mut row = row.clone();
                        row["path"] = json!(name);
                        row
                    })
                    .collect();
                return Ok(Some(
                    json!({"sha":self.publication.tree,"truncated":self.truncated,"tree":rows}),
                ));
            }
            Err(Error::Retryable("historical object unavailable".into()))
        }
        fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
            assert_eq!(name, "production-state");
            Ok(Some(json!({"private":true})))
        }
        fn state(&mut self, name: &str) -> Result<State> {
            if name == "fixture" {
                self.reads.push("current default branch".into());
                return Ok(self.paper.clone());
            }
            assert_eq!(name, "production-state");
            Ok(State {
                branch: "main".into(),
                parent: "a".repeat(40),
                tree: String::new(),
                entries: BTreeMap::from([(
                    format!("jobs/{}.json", s(&self.job["key"])),
                    json!({"sha":blob_sha(&packed(&self.job))}),
                )]),
            })
        }
        fn blob(&mut self, name: &str, _: &Value) -> Result<Vec<u8>> {
            Ok(if name == "fixture" {
                self.template.clone()
            } else {
                assert_eq!(name, "production-state");
                packed(&self.job)
            })
        }
        fn sync(
            &mut self,
            name: &str,
            files: &BTreeMap<String, Vec<u8>>,
            _: &dyn Fn(&str) -> bool,
            _: &str,
            _: Option<State>,
            _: &BTreeMap<String, String>,
        ) -> Result<Value> {
            assert_eq!(
                name, "production-state",
                "only the local checkpoint may change"
            );
            assert_eq!(files.len(), 1);
            self.job =
                serde_json::from_slice(&files[&format!("jobs/{}.json", s(&self.job["key"]))])?;
            self.writes += 1;
            Ok(json!({}))
        }
    }
    struct Public {
        responses: BTreeMap<String, Vec<u8>>,
        calls: Cell<usize>,
    }
    impl Fetch for Public {
        fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
            self.calls.set(self.calls.get() + 1);
            self.responses
                .get(url)
                .cloned()
                .ok_or_else(|| Error::Retryable("product not deployed".into()))
        }
    }
    struct NoProvider;
    impl Provider for NoProvider {
        fn call(
            &mut self,
            _: &str,
            _: &str,
            _: &str,
            _: Option<&[u8]>,
            _: Option<&str>,
            _: bool,
        ) -> Result<Option<Value>> {
            panic!("same-pin reconcile must not allocate/observe a provider")
        }
        fn file(&mut self, _: &Value, _: &str) -> Result<Vec<u8>> {
            panic!("no regeneration")
        }
    }
    // The authoring/planned/executed pins, archive/key and executed manifest are
    // captured source facts from the supplied immutable incident. Completion,
    // Pages and products below are synthetic transport fixtures, not a claim
    // that the live 90aa publisher has finished or that these products rendered.
    fn fixture(phase: &str) -> (Git, Public, Value) {
        assert_eq!(
            sha(MANIFEST),
            "a154bd0e0f0f7f4348c27fc3f6ec98be9ae355a1af0b1cd2ae56b4fa0902631c"
        );
        let base = format!("{SITE}/fixture/");
        let manifest = json!({"schema":"mathesis.materials.v1","site_url":base,
            "reading":{"en":format!("{base}en/"),"zh":format!("{base}zh/")},
            "slides":[{"language":"en","pdf_url":format!("{base}slides/en.pdf"),"notes_url":format!("{base}slides/notes.pdf")}],
            "videos":[{"mp4_url":format!("{base}films/main.mp4")}],"visualizations":[]});
        let identity = json!({"paper":{"id":"fixture","version":2,"repository":"mathesis-papers/fixture"},"template_commit":ORIGINAL});
        let adaptation = json!({"schema":"mathesis.saved-source-template-adaptation.v1","key":KEY,"identity":identity,
            "original_source_archive_sha256":ARCHIVE,"consumed_source_archive_sha256":ARCHIVE,"handoff_prefix":format!("sources/{KEY}/"),
            "validated_handoff":null,"template_commit":EXECUTED,"template_manifest_sha256":sha(MANIFEST),
            "source_inventory_sha256":"1".repeat(64)});
        let checks = [
            "Validate EPUB editions",
            "Inspect rendered pages",
            "Inspect PDFs, slides and video",
        ]
        .map(|name| json!({"name":name,"finished_at":"2026-11-30T12:00:00Z"}));
        let checkpoint = json!({"state":"local_checks_passed","source_sha256":"2".repeat(64),
            "finished_at":"2026-11-30T12:00:00Z","visualization":{"decision":"not_useful"},
            "completed_checks":checks});
        let entries: BTreeMap<String, Value> = BTreeMap::from([
            (
                "template.d/mathesis.manifest.json".into(),
                json!({"sha":blob_sha(MANIFEST),"mode":"100644","type":"blob"}),
            ),
            (
                "manuscript/original-source.archive".into(),
                json!({"sha":"a".repeat(40),"mode":"100644","type":"blob"}),
            ),
        ]);
        let tree: Value = entries
            .iter()
            .map(|(n, r)| (n.clone(), json!({"sha":r["sha"],"mode":r["mode"]})))
            .collect();
        let state = json!({"schema":"mathesis.cma-content.v1","phase":phase,"key":KEY,"identity":identity,"template_adaptation":{"template_commit":PLANNED,"reused_source_archive_sha256":ARCHIVE},
            "last_published_template":PLANNED,"source_archive_sha256":ARCHIVE,"source_template_adaptation":adaptation,
            "build_receipt":{"checkpoint":checkpoint,"source_inventory_sha256":"2".repeat(64),"source_template_adaptation":adaptation},
            "published_commit":"e".repeat(40),"expected_manifest":manifest,"publication_intent":{"source_tree":tree,"manifest":manifest},
            "visualization":{"decision":"not_useful"},"cleanup_complete":true,
            "published_at":"2026-11-01T01:02:03Z","pages_receipt":{"run_id":7,"head_sha":"e".repeat(40),"conclusion":"success","future":"keep"},
            "products":{"story":"published","future":"keep"},"publication_history":[{"original_receipt":"keep"}],
            "request":{"serialized":"original opaque request"},"idempotency_key":"original operation","agent_id":"original agent",
            "proof":{"source":"unchanged"},"credit":{"author":"unchanged"},"unknown_future_field":{"keep":true}});
        let mut responses = BTreeMap::from([
            (format!("https://api.github.com/repos/mathesis-papers/fixture/actions/runs?head_sha={}&per_page=100", "e".repeat(40)), packed(&json!({"workflow_runs":[{"id":8,"path":".github/workflows/pages.yml","head_sha":"e".repeat(40),"status":"completed","conclusion":"success"}]}))),
            (format!("{base}mathesis-materials.json"),packed(&manifest)),
        ]);
        for (name, bytes) in [
            ("en/", b"<html>English".as_slice()),
            ("zh/", b"<html>Chinese"),
            ("slides/en.pdf", b"%PDF-audience"),
            ("slides/notes.pdf", b"%PDF-speaker"),
            ("films/main.mp4", b"0000ftypfixture"),
        ] {
            responses.insert(format!("{base}{name}"), bytes.to_vec());
        }
        let publication = State {
            branch: "main".into(),
            parent: "e".repeat(40),
            tree: "b".repeat(40),
            entries,
        };
        (
            Git {
                paper: publication.clone(),
                publication,
                historical_available: true,
                truncated: false,
                reads: Vec::new(),
                template: MANIFEST.to_vec(),
                job: state.clone(),
                writes: 0,
                concurrent_update: false,
            },
            Public {
                responses,
                calls: Cell::new(0),
            },
            state,
        )
    }
    fn ledger(git: &mut Git) -> Ledger<'_> {
        let key = s(&git.job["key"]).to_owned();
        let mut ledger = Ledger::new(git, "production-state").unwrap();
        ledger.get(&key).unwrap();
        ledger
    }

    #[test]
    fn migrated_material_readback_uses_current_visual_and_preserves_original_manifest() {
        for projected in [false, true] {
            let (mut git, mut public, mut state) = fixture("published");
            state["build_receipt"]["source_template_adaptation"] = Value::Null;
            state["material_repository_location"] =
                json!({"current_repository":"mathesis-papers/current"});
            state["visualization"]["decision"] = json!("built");
            let old_base = format!("{SITE}/fixture/");
            let current_base = format!("{SITE}/current/");
            state["expected_manifest"]["repository_url"] =
                json!("https://github.com/mathesis-papers/fixture");
            state["expected_manifest"]["visualizations"] =
                json!([{"url":format!("{old_base}viz/example/")}]);
            let original = state.clone();
            let manifest = if projected {
                crate::collection::relocate_materials(
                    &state["expected_manifest"],
                    "fixture",
                    "current",
                )
                .unwrap()
            } else {
                state["expected_manifest"].clone()
            };
            let mut responses = BTreeMap::new();
            for (url, bytes) in std::mem::take(&mut public.responses) {
                if let Some(path) = url.strip_prefix(&old_base) {
                    responses.insert(format!("{current_base}{path}"), bytes);
                } else {
                    responses.insert(
                        url.replace(
                            "/repos/mathesis-papers/fixture/",
                            "/repos/mathesis-papers/current/",
                        ),
                        bytes,
                    );
                }
            }
            responses.insert(
                format!("{current_base}mathesis-materials.json"),
                packed(&manifest),
            );
            responses.insert(
                format!("{current_base}viz/example/"),
                b"<html>Visual rendering</html>".to_vec(),
            );
            public.responses = responses;
            git.job = state.clone();
            // Older template receipts still require public products; the original
            // saved manifest and Pages evidence remain byte-identical.
            assert!(readback(&mut ledger(&mut git), &mut state, &public).unwrap());
            assert_eq!(state, original);
        }
    }

    fn advance_publisher(git: &mut Git) {
        // The existing publisher applies snapshot/history/admitted-layer
        // updates before material reconciliation, preserving material output.
        git.paper.parent = "f".repeat(40);
        git.paper.tree = "c".repeat(40);
        for path in [
            "versions/v2/publication/paper.json",
            "paper.json",
            "template.d/mathesis.manifest.json",
        ] {
            git.paper.entries.insert(
                path.into(),
                json!({"sha":"d".repeat(40),"mode":"100644","type":"blob"}),
            );
        }
        assert_ne!(git.paper.parent, git.publication.parent);
        assert_ne!(git.paper.entries, git.publication.entries);
    }

    #[test]
    fn publisher_advance_allows_pending_acknowledgement_and_stale_stamp_correction() {
        for phase in ["publication_pending", "published"] {
            let (mut git, public, mut state) = fixture(phase);
            let original = state.clone();
            advance_publisher(&mut git);
            assert!(readback(&mut ledger(&mut git), &mut state, &public).unwrap());
            assert_eq!(state["phase"], "published");
            assert_eq!(state["last_published_template"], EXECUTED);
            for (name, value) in object(&original).unwrap() {
                let changes = if phase == "published" {
                    vec!["last_published_template"]
                } else {
                    vec![
                        "phase",
                        "last_published_template",
                        "pages_receipt",
                        "products",
                        "published_at",
                    ]
                };
                if !changes.contains(&name.as_str()) {
                    assert_eq!(&state[name], value, "{phase}: preserve {name}");
                }
            }
            assert_eq!(git.reads.len(), 2);
            assert!(git.reads[0].ends_with(&format!("/commits/{}", "e".repeat(40))));
            assert!(git.reads[1].ends_with(&format!("/trees/{}?recursive=1", "b".repeat(40))));
            assert_eq!(git.writes, 1);
        }
    }

    #[test]
    fn unavailable_historical_evidence_defers_without_stamping_then_retries() {
        for phase in ["publication_pending", "published"] {
            let (mut git, public, mut state) = fixture(phase);
            advance_publisher(&mut git);
            git.historical_available = false;
            let original = state.clone();
            assert!(matches!(
                readback(&mut ledger(&mut git), &mut state, &public),
                Err(Error::Retryable(_))
            ));
            assert_eq!(state, original);
            assert_eq!(git.writes, 0);
            git.historical_available = true;
            assert!(readback(&mut ledger(&mut git), &mut state, &public).unwrap());
            assert_eq!(state["last_published_template"], EXECUTED);
            assert_eq!(state["phase"], "published");
            assert_eq!(git.writes, 1);
        }
    }

    #[test]
    fn checked_execution_wins_over_original_and_older_plan_after_product_readback() {
        let (mut git, public, mut state) = fixture("publication_pending");
        let original = state.clone();
        assert!(readback(&mut ledger(&mut git), &mut state, &public).unwrap());
        assert_eq!(state["last_published_template"], EXECUTED);
        assert_eq!(state["phase"], "published");
        assert_eq!(state["pages_receipt"]["run_id"], 8);
        assert_eq!(public.calls.get(), 7);
        for (name, value) in object(&original).unwrap() {
            if ![
                "last_published_template",
                "phase",
                "pages_receipt",
                "products",
                "published_at",
            ]
            .contains(&name.as_str())
            {
                assert_eq!(&state[name], value, "preserve {name}");
            }
        }
        let published = state.clone();
        assert!(readback(&mut ledger(&mut git), &mut state, &public).unwrap());
        assert_eq!(
            state, published,
            "repeat readback preserves publication time/receipts"
        );
        assert_eq!(git.writes, 1);
    }

    #[test]
    fn selected_published_observation_reads_once_and_preserves_frozen_wait_history() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("works.json"),
            &json!({"works":[{"work":"fixture","current_version":2}]}),
        )
        .unwrap();
        write(
            &root.path().join("repositories.json"),
            &json!({"fixture":"fixture"}),
        )
        .unwrap();
        let config = json!({"template_commit":EXECUTED,"authoring_concurrency":1,"toolchain_image":"fixture-renderer"});
        for response in ["passed", "failed", "pending"] {
            let (mut git, mut public, mut original) = fixture("published");
            original["last_published_template"] = json!(EXECUTED);
            original["waiting_stage"] = json!("source_restore");
            original["last_error"] = json!({"reason":"frozen historical restore failure"});
            git.job = original.clone();
            if response == "failed" {
                public
                    .responses
                    .insert(format!("{SITE}/fixture/en/"), b"missing HTML".to_vec());
            } else if response == "pending" {
                public.responses.insert(
                    format!("https://api.github.com/repos/mathesis-papers/fixture/actions/runs?head_sha={}&per_page=100", "e".repeat(40)),
                    packed(&json!({"workflow_runs":[]})),
                );
            }
            let result = reconcile_selected_with_readback(
                root.path(),
                root.path(),
                &config,
                &mut ledger(&mut git),
                &mut NoProvider,
                &BTreeMap::new(),
                None,
                &public,
                true,
                Some(KEY),
            )
            .unwrap();
            let observed = &result["selected_publication_readback"];
            assert_eq!(observed["outcome"], response);
            assert_eq!(observed["key"], KEY);
            assert_eq!(observed["published_commit"], original["published_commit"]);
            assert_eq!(observed["checked_template_commit"], EXECUTED);
            assert_eq!(
                observed["manifest_sha256"],
                digest(&original["expected_manifest"])
            );
            assert_eq!(git.job["phase"], "published");
            if response == "passed" {
                assert_eq!(git.job, original);
                assert_eq!(git.writes, 0);
                assert_eq!(
                    public.calls.get(),
                    7,
                    "one full readback, no repeated products"
                );
            } else if response == "failed" {
                assert_eq!(git.job["waiting_stage"], "public_readback");
                assert_eq!(observed["reason"], "reading readback failed");
                let mut restored = git.job.clone();
                restored["waiting_stage"] = original["waiting_stage"].clone();
                restored["last_error"] = original["last_error"].clone();
                assert_eq!(restored, original);
            } else {
                assert_eq!(git.job, original);
                assert_eq!(git.writes, 0);
                assert_eq!(public.calls.get(), 1);
            }
        }
    }

    #[test]
    fn selected_pending_publication_reports_fresh_success_without_clearing_old_failure() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("works.json"),
            &json!({"works":[{"work":"fixture","current_version":2}]}),
        )
        .unwrap();
        write(
            &root.path().join("repositories.json"),
            &json!({"fixture":"fixture"}),
        )
        .unwrap();
        let (mut git, public, mut original) = fixture("publication_pending");
        original["waiting_stage"] = json!("source_restore");
        original["last_error"] = json!({"reason":"frozen historical restore failure"});
        git.job = original.clone();
        let config = json!({"template_commit":EXECUTED,"authoring_concurrency":1,"toolchain_image":"fixture-renderer"});
        let result = reconcile_selected_with_readback(
            root.path(),
            root.path(),
            &config,
            &mut ledger(&mut git),
            &mut NoProvider,
            &BTreeMap::new(),
            None,
            &public,
            true,
            Some(KEY),
        )
        .unwrap();
        assert_eq!(result["selected_publication_readback"]["outcome"], "passed");
        assert_eq!(git.job["phase"], "published");
        assert_eq!(git.job["last_published_template"], EXECUTED);
        assert_eq!(git.job["waiting_stage"], original["waiting_stage"]);
        assert_eq!(git.job["last_error"], original["last_error"]);
        assert_eq!(git.job["credit"], original["credit"]);
        assert_eq!(git.job["idempotency_key"], original["idempotency_key"]);
        assert_eq!(git.writes, 1);
        assert_eq!(public.calls.get(), 7);
    }

    #[test]
    fn selected_legacy_readback_does_not_invent_checked_template_evidence() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("works.json"),
            &json!({"works":[{"work":"fixture","current_version":2}]}),
        )
        .unwrap();
        write(
            &root.path().join("repositories.json"),
            &json!({"fixture":"fixture"}),
        )
        .unwrap();
        let (mut git, public, mut original) = fixture("published");
        original["last_published_template"] = json!(EXECUTED);
        original["build_receipt"]
            .as_object_mut()
            .unwrap()
            .remove("source_template_adaptation");
        git.job = original.clone();
        let config = json!({"template_commit":EXECUTED,"authoring_concurrency":1,"toolchain_image":"fixture-renderer"});
        let result = reconcile_selected_with_readback(
            root.path(),
            root.path(),
            &config,
            &mut ledger(&mut git),
            &mut NoProvider,
            &BTreeMap::new(),
            None,
            &public,
            true,
            Some(KEY),
        )
        .unwrap();
        assert_eq!(result["selected_publication_readback"]["outcome"], "passed");
        assert!(result["selected_publication_readback"]["checked_template_commit"].is_null());
        assert_eq!(git.job, original);
        assert_eq!(git.writes, 0);
        assert_eq!(public.calls.get(), 7);
        assert!(git.reads.is_empty());
    }

    struct PagesWait<'a> {
        public: &'a Public,
        pending: Cell<u64>,
    }
    impl Fetch for PagesWait<'_> {
        fn fetch(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
            if url.contains("/actions/runs?") && self.pending.get() > 0 {
                self.pending.set(self.pending.get() - 1);
                self.public.calls.set(self.public.calls.get() + 1);
                return Ok(packed(&json!({"workflow_runs":[]})));
            }
            self.public.fetch(url, cap)
        }
    }

    #[test]
    fn publication_wait_retries_only_pending_pages_then_finishes_the_same_checked_commit() {
        let root = tempfile::tempdir().unwrap();
        let (mut git, public, mut state) = fixture("publication_pending");
        state["waiting_stage"] = json!("source_restore");
        state["last_error"] = json!({"reason":"frozen original failure"});
        git.job = state.clone();
        let original = state.clone();
        let transport = PagesWait {
            public: &public,
            pending: Cell::new(2),
        };
        let mut pauses = Vec::new();
        let report = publication_wait::run_using(
            root.path(),
            &mut ledger(&mut git),
            &mut state,
            PublicationWaitBudget::new(3, 15).unwrap(),
            &transport,
            &mut |delay| {
                pauses.push(delay);
                let pending = read(
                    &root
                        .path()
                        .join("reconciliation/qa-receipt/publication-readback.json"),
                )
                .unwrap();
                assert_eq!(pending["outcome"], "pending");
                assert_eq!(pending["attempts"], pauses.len());
            },
        )
        .unwrap();
        require_publication_readback(&report).unwrap();
        assert_eq!(report["attempts"], 3);
        assert_eq!(report["outcome"], "published");
        assert_eq!(report["published_commit"], original["published_commit"]);
        assert_eq!(report["checked_template_commit"], EXECUTED);
        assert_eq!(report["pages_receipt"], state["pages_receipt"]);
        assert_eq!(state["phase"], "published");
        assert_eq!(
            state["pages_receipt"]["head_sha"],
            original["published_commit"]
        );
        assert_eq!(pauses, vec![std::time::Duration::from_secs(15); 2]);
        assert_eq!(public.calls.get(), 9);
        assert_eq!(
            git.writes, 1,
            "only the existing successful readback records publication"
        );
        assert_eq!(git.job["credit"], original["credit"]);
        assert_eq!(git.job["request"], original["request"]);
        assert_eq!(git.job["last_error"], original["last_error"]);
        assert_eq!(git.job["waiting_stage"], original["waiting_stage"]);
        assert_eq!(git.job["build_receipt"], original["build_receipt"]);
        assert_eq!(
            read(
                &root
                    .path()
                    .join("reconciliation/qa-receipt/publication-readback.json")
            )
            .unwrap(),
            report
        );
        assert!(packed(&report).len() < 8192);
    }

    #[test]
    fn publication_wait_exhaustion_or_actual_error_preserves_the_original_pending_job() {
        for failure in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let (mut git, mut public, mut state) = fixture("publication_pending");
            let original = state.clone();
            if failure {
                public.responses.remove(&format!("{SITE}/fixture/en/"));
            }
            let transport = PagesWait {
                public: &public,
                pending: Cell::new(if failure { 0 } else { 40 }),
            };
            let mut pauses = 0;
            let report = publication_wait::run_using(
                root.path(),
                &mut ledger(&mut git),
                &mut state,
                PublicationWaitBudget::new(3, 15).unwrap(),
                &transport,
                &mut |_| pauses += 1,
            )
            .unwrap();
            assert!(require_publication_readback(&report).is_err());
            assert_eq!(
                report["outcome"],
                if failure { "failed" } else { "pending" }
            );
            assert_eq!(report["attempts"], if failure { 1 } else { 3 });
            assert_eq!(pauses, if failure { 0 } else { 2 });
            assert_eq!(state, original);
            assert_eq!(git.job, original);
            assert_eq!(git.writes, 0);
            assert_eq!(public.calls.get(), 3);
            assert_eq!(
                read(
                    &root
                        .path()
                        .join("reconciliation/qa-receipt/publication-readback.json")
                )
                .unwrap(),
                report
            );
        }
    }

    #[test]
    fn publication_wait_does_not_invent_missing_checked_template_evidence() {
        let root = tempfile::tempdir().unwrap();
        let (mut git, public, mut state) = fixture("publication_pending");
        state["build_receipt"]
            .as_object_mut()
            .unwrap()
            .remove("source_template_adaptation");
        git.job = state.clone();
        let mut pauses = 0;
        let report = publication_wait::run_using(
            root.path(),
            &mut ledger(&mut git),
            &mut state,
            PublicationWaitBudget::new(3, 15).unwrap(),
            &public,
            &mut |_| pauses += 1,
        )
        .unwrap();
        assert!(require_publication_readback(&report).is_err());
        assert_eq!(report["outcome"], "failed");
        assert!(report["checked_template_commit"].is_null());
        assert_eq!(report["attempts"], 1);
        assert_eq!(pauses, 0);
        assert!(git.job["build_receipt"]["source_template_adaptation"].is_null());
    }

    #[test]
    fn publication_wait_rejects_a_stale_or_unsuccessful_stored_pages_receipt() {
        for (field, value) in [
            ("head_sha", json!("d".repeat(40))),
            ("conclusion", json!("failure")),
            ("run_id", json!(0)),
        ] {
            let root = tempfile::tempdir().unwrap();
            let (mut git, public, mut state) = fixture("published");
            state["last_published_template"] = json!(EXECUTED);
            state["pages_receipt"][field] = value;
            git.job = state.clone();
            let original = state.clone();
            let mut pauses = 0;
            let report = publication_wait::run_using(
                root.path(),
                &mut ledger(&mut git),
                &mut state,
                PublicationWaitBudget::new(3, 15).unwrap(),
                &public,
                &mut |_| pauses += 1,
            )
            .unwrap();
            assert!(require_publication_readback(&report).is_err());
            assert_eq!(report["outcome"], "failed");
            assert_eq!(report["attempts"], 1);
            assert_eq!(object(&report["pages_receipt"]).unwrap().len(), 3);
            assert_eq!(
                report["pages_receipt"][field],
                original["pages_receipt"][field]
            );
            assert_eq!(pauses, 0);
            assert_eq!(state, original);
            assert_eq!(git.job, original);
            assert_eq!(git.writes, 0);
        }
    }

    #[test]
    fn stale_published_stamp_repair_changes_only_stamp_and_repeats_without_read_or_write() {
        let (mut git, public, mut state) = fixture("published");
        let mut expected = state.clone();
        expected["last_published_template"] = json!(EXECUTED);
        assert!(repair_published_template(&mut ledger(&mut git), &mut state, &public).unwrap());
        assert_eq!(state, expected);
        assert_eq!(git.writes, 1);
        let calls = public.calls.get();
        assert_eq!(calls, 7);
        assert!(repair_published_template(&mut ledger(&mut git), &mut state, &public).unwrap());
        assert_eq!(state, expected);
        assert_eq!(public.calls.get(), calls);
        assert_eq!(git.writes, 1);
    }

    #[test]
    fn failed_or_mismatched_receipts_and_unpublished_newer_inputs_cannot_stamp() {
        for (pointer, value) in [
            ("/build_receipt/checkpoint/state", json!("needs_attention")),
            (
                "/build_receipt/checkpoint/active_check",
                json!({"name":"new build"}),
            ),
            (
                "/build_receipt/checkpoint/last_failure",
                json!({"reason":"synthetic failure"}),
            ),
            (
                "/build_receipt/checkpoint/source_sha256",
                json!("3".repeat(64)),
            ),
            ("/build_receipt/checkpoint/completed_checks", json!([])),
            (
                "/build_receipt/source_template_adaptation/key",
                json!("another job"),
            ),
            (
                "/build_receipt/source_template_adaptation/identity/template_commit",
                json!(PLANNED),
            ),
            (
                "/build_receipt/source_template_adaptation/original_source_archive_sha256",
                json!("3".repeat(64)),
            ),
            (
                "/build_receipt/source_template_adaptation/consumed_source_archive_sha256",
                json!("3".repeat(64)),
            ),
            (
                "/build_receipt/source_template_adaptation/template_commit",
                json!("mutable-main"),
            ),
            (
                "/build_receipt/source_template_adaptation/template_manifest_sha256",
                json!("3".repeat(64)),
            ),
            ("/publication_intent/manifest/version", json!(99)),
            (
                "/publication_intent/source_tree/manuscript~1original-source.archive/sha",
                json!("f".repeat(40)),
            ),
            ("/published_commit", json!("f".repeat(40))),
        ] {
            let (mut git, public, mut state) = fixture("published");
            // Add the optional failure/manifest fields before changing them.
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            let key = key.replace("~1", "/");
            state.pointer_mut(parent).unwrap()[&key] = value;
            git.job = state.clone();
            let original = state.clone();
            assert!(
                repair_published_template(&mut ledger(&mut git), &mut state, &public).is_err(),
                "{pointer}"
            );
            assert_eq!(state, original, "{pointer}");
            assert_eq!(git.writes, 0);
        }
        let (mut git, public, mut state) = fixture("published");
        state["source_template_adaptation"]["template_commit"] = json!("f".repeat(40));
        let mut expected = state.clone();
        expected["last_published_template"] = json!(EXECUTED);
        assert!(repair_published_template(&mut ledger(&mut git), &mut state, &public).unwrap());
        assert_eq!(
            state, expected,
            "unpublished top-level adaptation has no publication authority"
        );
    }

    #[test]
    fn stale_stamp_requires_successful_exact_pages_manifest_products_and_publication_tree() {
        for case in [
            "pages",
            "manifest",
            "product",
            "commit",
            "tree",
            "mode",
            "blob",
            "truncated",
        ] {
            let (mut git, mut public, mut state) = fixture("published");
            match case {
                "pages" => public
                    .responses
                    .iter_mut()
                    .find(|(k, _)| k.contains("actions/runs?"))
                    .unwrap()
                    .1
                    .clone_from(&packed(&json!({"workflow_runs":[]}))),
                "manifest" => {
                    public.responses.insert(
                        format!("{SITE}/fixture/mathesis-materials.json"),
                        packed(&json!({"stale":true})),
                    );
                }
                "product" => {
                    public.responses.insert(
                        format!("{SITE}/fixture/slides/notes.pdf"),
                        b"not a PDF".to_vec(),
                    );
                }
                "commit" => git.publication.parent = "f".repeat(40),
                "tree" => {
                    git.publication
                        .entries
                        .get_mut("manuscript/original-source.archive")
                        .unwrap()["sha"] = json!("f".repeat(40));
                }
                "mode" => {
                    git.publication
                        .entries
                        .get_mut("template.d/mathesis.manifest.json")
                        .unwrap()["mode"] = json!("120000");
                }
                "blob" => git.template.push(b' '),
                "truncated" => git.truncated = true,
                _ => unreachable!(),
            }
            let original = state.clone();
            assert!(
                !repair_published_template(&mut ledger(&mut git), &mut state, &public)
                    .unwrap_or(false),
                "{case}"
            );
            assert_eq!(state, original, "{case}");
            assert_eq!(git.writes, 0);
        }
    }

    #[test]
    fn legacy_pending_fallback_and_published_metadata_remain_honest_without_checked_adaptation() {
        for planned in [true, false] {
            let (mut git, public, mut state) = fixture("publication_pending");
            state["build_receipt"]
                .as_object_mut()
                .unwrap()
                .remove("source_template_adaptation");
            if !planned {
                state.as_object_mut().unwrap().remove("template_adaptation");
            }
            assert!(readback(&mut ledger(&mut git), &mut state, &public).unwrap());
            assert_eq!(
                state["last_published_template"],
                if planned { PLANNED } else { ORIGINAL }
            );
            let published = state.clone();
            assert!(repair_published_template(&mut ledger(&mut git), &mut state, &public).unwrap());
            assert_eq!(state, published);
            assert_eq!(git.writes, 1);
        }
    }

    // Ordinary CI supplies the admitted SDK. Local bounded verification must
    // report this test unrun if that existing helper is unavailable; never
    // substitute a second policy implementation or compile the SDK here.
    #[test]
    fn material_recovery_keeps_legacy_jobs_and_ignores_other_protocols() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("works.json"),
            &json!({"works":[{"work":"fixture","current_version":2}]}),
        )
        .unwrap();
        write(
            &root.path().join("repositories.json"),
            &json!({"fixture":"fixture"}),
        )
        .unwrap();
        let config = json!({"template_commit":EXECUTED,"authoring_concurrency":1,"toolchain_image":"fixture-renderer"});
        let (_, _, legacy) = fixture("published");
        // Legacy producers omitted these newer optional fields, but always
        // saved the schema, original identity, request and explicit phase.
        for field in ["kind", "request_serialized", "cma_origin"] {
            assert!(legacy.get(field).is_none());
        }
        let mut cases = vec![("legacy", legacy.clone(), true)];
        let mut explicit_null = legacy.clone();
        explicit_null["kind"] = Value::Null;
        cases.push(("legacy null kind", explicit_null, true));
        let mut serialized = legacy.clone();
        serialized["request_serialized"] =
            json!("{\n  \"serialized\" : \"original opaque request\"\n}\n");
        cases.push(("saved request bytes", serialized, true));
        for kind in [
            "mathesis.target-preparation.v1",
            "mathesis.paper-preparation.v1",
            "mathesis.paper-pipeline.v1",
            "unknown.future-protocol.v1",
            "",
        ] {
            let mut job = legacy.clone();
            job["kind"] = json!(kind);
            cases.push((kind, job, false));
        }
        for (name, field, value) in [
            ("null schema", "schema", Value::Null),
            (
                "unknown schema",
                "schema",
                json!("unknown.future-protocol.v1"),
            ),
            ("missing paper", "identity", json!({})),
            ("empty paper id", "identity", json!({"paper":{"id":""}})),
        ] {
            let mut job = legacy.clone();
            job[field] = value;
            cases.push((name, job, false));
        }
        let mut missing_schema = legacy;
        missing_schema.as_object_mut().unwrap().remove("schema");
        cases.push(("missing schema", missing_schema, false));
        for (name, original, owned) in cases {
            let wire = provider::request_bytes(&original).unwrap();
            let (mut git, public, _) = fixture("published");
            git.job = original.clone();
            let result = reconcile_with_readback(
                root.path(),
                root.path(),
                &config,
                &mut ledger(&mut git),
                &mut NoProvider,
                &BTreeMap::new(),
                None,
                &public,
                true,
            )
            .unwrap();
            assert_eq!(result["admission_mode"], "saved_only", "{name}");
            let mut expected = original;
            if owned {
                expected["last_published_template"] = json!(EXECUTED);
                assert_eq!(result["phases"], json!({"published":1}), "{name}");
                assert_eq!(git.writes, 1, "{name}");
                assert!(public.calls.get() > 0, "{name}");
            } else {
                assert_eq!(result["phases"], json!({}), "{name}");
                assert_eq!(git.writes, 0, "{name}");
                assert!(git.reads.is_empty(), "{name}");
                assert_eq!(public.calls.get(), 0, "{name}");
            }
            assert_eq!(git.job, expected, "{name}");
            assert_eq!(provider::request_bytes(&git.job).unwrap(), wire, "{name}");
            assert!(!root.path().join("ready.json").exists(), "{name}");
        }
    }

    #[test]
    fn absent_lanes_preserve_sdk_capacity_status_without_fresh_admission() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("works.json"),
            &json!({"works":[{"work":"fresh-not-admitted","current_version":1,"publication":"public"}]}),
        )
        .unwrap();
        // There is intentionally no fresh-admission repository inventory.
        // Legacy recovery must not consult it or allocate a provider task.
        for phase in ["published", "authoring"] {
            for lanes in [None, Some(json!([]))] {
                let (mut git, public, _) = fixture(phase);
                git.job["kind"] = json!("mathesis.target-preparation.v1");
                let original = git.job.clone();
                let mut config = json!({"template_commit":EXECUTED,"authoring_concurrency":1,"toolchain_image":"fixture-renderer"});
                if let Some(lanes) = lanes {
                    config["lanes"] = lanes;
                }
                let result = reconcile_with_readback(
                    root.path(),
                    root.path(),
                    &config,
                    &mut ledger(&mut git),
                    &mut NoProvider,
                    &BTreeMap::new(),
                    None,
                    &public,
                    false,
                )
                .unwrap();
                assert_eq!(
                    result["state"],
                    if phase == "authoring" {
                        "waiting_for_original_job"
                    } else {
                        "waiting_or_up_to_date"
                    }
                );
                assert_eq!(result["admitted"], json!([]));
                assert_eq!(result["lane_capacity"], json!({}));
                assert_eq!(git.job, original);
                assert_eq!(git.writes, 0);
                assert_eq!(public.calls.get(), 0);
            }
        }
    }

    #[test]
    fn sdk_reconcile_after_publisher_advance_acknowledges_repairs_and_adapts_once() {
        let root = tempfile::tempdir().unwrap();
        write(
            &root.path().join("works.json"),
            &json!({"works":[{"work":"fixture","current_version":2,"publication":"public"}]}),
        )
        .unwrap();
        write(
            &root.path().join("repositories.json"),
            &json!({"fixture":"fixture"}),
        )
        .unwrap();
        write(&root.path().join("production.json"), &json!({})).unwrap();
        for phase in ["publication_pending", "published"] {
            let (mut git, public, original) = fixture(phase);
            advance_publisher(&mut git);
            let mut config = json!({"template_commit":EXECUTED,"authoring_concurrency":1,"toolchain_image":"fixture-renderer"});
            // Run the real loop in workflow order: the publisher has already
            // advanced the book; no manual stamp repair precedes reconciliation.
            let result = reconcile_with_readback(
                root.path(),
                root.path(),
                &config,
                &mut ledger(&mut git),
                &mut NoProvider,
                &BTreeMap::new(),
                None,
                &public,
                false,
            )
            .unwrap();
            assert_eq!(result["state"], "waiting_or_up_to_date");
            assert_eq!(git.job["phase"], "published");
            assert_eq!(git.job["last_published_template"], EXECUTED);
            if phase == "published" {
                let mut corrected = original;
                corrected["last_published_template"] = json!(EXECUTED);
                assert_eq!(git.job, corrected);
            }
            let published = git.job.clone();
            // A failed projection must not require an unrelated fresh work to
            // be admitted before this original publication can be reconciled.
            // Omit the fresh-admission inventory entirely: touching that path
            // would fail this recovery, even though the saved job is valid.
            fs::remove_file(root.path().join("repositories.json")).unwrap();
            write(
                &root.path().join("works.json"),
                &json!({"works":[
                    {"work":"fixture","current_version":2,"publication":"public"},
                    {"work":"fresh-not-admitted","current_version":1,"publication":"public"}
                ]}),
            )
            .unwrap();
            let resumed = reconcile_with_readback(
                root.path(),
                root.path(),
                &config,
                &mut ledger(&mut git),
                &mut NoProvider,
                &BTreeMap::new(),
                None,
                &public,
                true,
            )
            .unwrap();
            assert_eq!(resumed["admission_mode"], "saved_only");
            assert_eq!(git.job, published);
            write(
                &root.path().join("works.json"),
                &json!({"works":[
                    {"work":"fixture","current_version":2,"publication":"public"}
                ]}),
            )
            .unwrap();
            write(
                &root.path().join("repositories.json"),
                &json!({"fixture":"fixture"}),
            )
            .unwrap();
            for _ in 0..2 {
                reconcile_with_readback(
                    root.path(),
                    root.path(),
                    &config,
                    &mut ledger(&mut git),
                    &mut NoProvider,
                    &BTreeMap::new(),
                    None,
                    &public,
                    false,
                )
                .unwrap();
                assert_eq!(git.job, published);
            }
            assert!(!root.path().join("ready.json").exists());
            assert_eq!(git.writes, 1, "no repeated rendering or checkpoint write");
            let future = "f".repeat(40);
            config["template_commit"] = json!(future);
            reconcile_with_readback(
                root.path(),
                root.path(),
                &config,
                &mut ledger(&mut git),
                &mut NoProvider,
                &BTreeMap::new(),
                None,
                &public,
                false,
            )
            .unwrap();
            // This fixture has no public source projection/license. The loop
            // durably adapts through SDK policy, then stops at the existing
            // source-restore guard before network, rendering or provider work.
            assert_eq!(git.job["phase"], "needs_attention");
            assert_eq!(git.job["blocked_stage"], "source_restore");
            assert_eq!(git.job["template_adaptation"]["template_commit"], future);
            assert_eq!(git.job["last_published_template"], EXECUTED);
            assert_eq!(arr(&git.job["publication_history"]).len(), 2);
            assert_eq!(
                git.job["publication_history"][1]["build_receipt"],
                published["build_receipt"]
            );
            for field in [
                "identity",
                "source_archive_sha256",
                "request",
                "credit",
                "proof",
                "published_at",
                "unknown_future_field",
                "agent_id",
                "idempotency_key",
            ] {
                assert_eq!(git.job[field], published[field], "{field}");
            }
            let adapted = git.job.clone();
            let writes = git.writes;
            reconcile_with_readback(
                root.path(),
                root.path(),
                &config,
                &mut ledger(&mut git),
                &mut NoProvider,
                &BTreeMap::new(),
                None,
                &public,
                false,
            )
            .unwrap();
            assert_eq!(git.job, adapted);
            assert_eq!(git.writes, writes);
        }
    }
}
