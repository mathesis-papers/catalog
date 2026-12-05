use crate::{
    common::*,
    content, curation,
    github::{Github, Http, Ledger},
    hosted, material_evidence, material_runtime, paper_pipeline,
    provider::{self, Cma, Provider},
    publisher,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
mod material_outcome;
struct Args {
    values: BTreeMap<String, String>,
    positionals: Vec<String>,
}
impl Args {
    fn parse(raw: Vec<String>) -> Result<Self> {
        let mut values = BTreeMap::new();
        let mut positionals = Vec::new();
        let flags = [
            "apply",
            "rebuild",
            "source-only",
            "resume-only",
            "wait-for-readback",
            "allow-request-registration",
            "rehearsal",
            "whole-paper",
            "source-first",
            "snapshot-only",
        ];
        let mut i = 0;
        while i < raw.len() {
            let a = &raw[i];
            if let Some(k) = a.strip_prefix("--") {
                if flags.contains(&k) {
                    ensure(
                        values.insert(k.into(), "true".into()).is_none(),
                        "duplicate flag",
                    )?;
                } else {
                    let value = raw
                        .get(i + 1)
                        .ok_or_else(|| Error::Invalid(format!("missing {a} value")))?;
                    ensure(!value.starts_with("--"), format!("missing {a} value"))?;
                    ensure(
                        values.insert(k.into(), value.clone()).is_none(),
                        "duplicate option",
                    )?;
                    i += 1
                }
            } else {
                positionals.push(a.clone());
            }
            i += 1;
        }
        Ok(Self {
            values,
            positionals,
        })
    }
    fn get(&self, k: &str) -> Result<&str> {
        self.values
            .get(k)
            .map(String::as_str)
            .ok_or_else(|| Error::Invalid(format!("--{k} required")))
    }
    fn path(&self, k: &str) -> Result<PathBuf> {
        absolute(Path::new(self.get(k)?))
    }
    fn optional(&self, k: &str) -> Option<&str> {
        self.values.get(k).map(String::as_str)
    }
    fn flag(&self, k: &str) -> bool {
        self.optional(k) == Some("true")
    }
    fn action(&self) -> Result<&str> {
        self.positionals
            .first()
            .map(String::as_str)
            .ok_or_else(|| Error::Invalid("action required".into()))
    }
    fn root(&self) -> Result<PathBuf> {
        absolute(Path::new(
            self.optional("root")
                .or_else(|| self.optional("source"))
                .unwrap_or("."),
        ))
    }
}
fn absolute(p: &Path) -> Result<PathBuf> {
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()?.join(p)
    })
}
fn print(v: &Value) -> Result<()> {
    println!("{}", serde_json::to_string(v)?);
    Ok(())
}
fn stdin_json() -> Result<Value> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(40 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    ensure(bytes.len() <= 40 * 1024 * 1024, "stdin exceeds bound")?;
    Ok(serde_json::from_slice(&bytes)?)
}
pub fn execute(mut raw: Vec<String>) -> Result<()> {
    if raw.is_empty() || raw[0] == "--help" || raw[0] == "help" {
        println!("mathesis-catalog-control <archive-publications|lean4human-delivery|paper-pipeline|publish|factory|collection|pins|verify-factory|discover-paper-doi|deploy-pages|check-monitor-repair|request-curation|curate-targets|material-policy|cma-content|hosted-materials|plan-content|serial-content|produce-video|promote-content|paper-products|bootstrap> [action] [options]\nNative Mathesis controls. paper-pipeline resources --whole-paper and plan/run --input SOURCE_SELECTION discover a complete paper before existing target preparation; --intake retains the single-target route. reconcile consumes the ordinary sealed publisher stage and its production admission controls; resume/status use original saved keys; publish uses per-target keys and existing admission/publication. hosted-materials reconcile --resume-only --key KEY selects one existing material job with its original gates. prepare/plan are read-only; --apply authorizes existing remote effects; --rehearsal isolates provider testing with no public writes/credit. curate-targets --apply prepares and publishes upstream curation only; --maintenance additionally opens the protected downstream maintenance PR. paper-pipeline check-prepared --workspace LEAN_WORKSPACE [--limit N] [--parallel N] [--apply] elaborates saved prepared statements once with the pinned harness (statement check only; no proof or credit); paper-pipeline check-target --workspace LEAN_WORKSPACE --target FILE checks one local Target.lean the same way; paper-pipeline direct-run --works all|W1,W2 --state DIR --registry PAPER_TARGETS_JSON --workspace LEAN_WORKSPACE [--stages prepare,reading,export] [--agent claude|codex] [--parallel N] prepares accepted papers directly into prepared-batch/ (agents use direct-leancheck and direct-selfcheck).");
        return Ok(());
    }
    let command = raw.remove(0);
    let args = Args::parse(raw)?;
    match command.as_str() {
        "paper-engineering" => {
            let id = args
                .get("repository-id")?
                .parse::<u64>()
                .map_err(|_| Error::Invalid("invalid paper repository ID".into()))?;
            let version = args
                .get("version")?
                .parse::<u64>()
                .map_err(|_| Error::Invalid("invalid paper version".into()))?;
            print(&paper_pipeline::engineering::run(
                &args.root()?,
                args.get("work")?,
                id,
                version,
                args.action()?,
                args.flag("apply"),
                &mut Github::engineering_environment(id)?,
                &Http::new()?,
            )?)
        }
        "archive-publications" => {
            ensure(
                args.action()? == "reconcile",
                "archive-publications action must be reconcile",
            )?;
            let report = crate::archive::run(&args.path("output")?, args.flag("apply"))?;
            print(&crate::archive::summary(&report)?)
        }
        "repository-names" => {
            let output = args.path("state")?;
            match args.action()? {
                "prepare" => print(&crate::repository_names::prepare(
                    &args.root()?,
                    &output,
                    &mut Github::environment()?,
                    &Http::new()?,
                )?),
                "retry-blocked" => print(&crate::repository_names::retry_blocked(
                    &args.root()?,
                    &output,
                    &mut Github::environment()?,
                    &Http::new()?,
                )?),
                "refresh-work" => print(&crate::repository_names::refresh_work(
                    &args.root()?,
                    &output,
                    &args.path("receipts")?,
                    args.get("work")?,
                    &mut Github::environment()?,
                    &Http::new()?,
                )?),
                "redirects" => print(&crate::repository_names::redirects(
                    &output,
                    &args.path("output")?,
                    &Http::new()?,
                )?),
                "adopt-source" => print(&crate::repository_names::adopt_source(
                    &output,
                    &args.path("receipts")?,
                    args.get("work")?,
                    &mut Github::environment()?,
                )?),
                "apply" => {
                    ensure(args.flag("apply"), "repository rename requires --apply")?;
                    let mut api=Github::environment()?;
                    let fetch=Http::new()?;
                    let receipts=args.path("receipts")?;
                    if let Some(work)=args.optional("work") {
                        print(&crate::repository_names::apply(&output,&receipts,work,&mut api,&fetch)?)
                    } else {
                        let limit=args.optional("limit").unwrap_or("500").parse::<usize>().map_err(|_|Error::Invalid("invalid migration batch limit".into()))?;
                        print(&crate::repository_names::apply_pending(&output,&receipts,limit,&mut api,&fetch)?)
                    }
                }
                "controls" => print(&crate::repository_names::controls(
                    &output,
                    &args.path("receipts")?,
                    &args.root()?,
                    &mut Github::environment()?,
                )?),
                _ => Err(Error::Invalid(
                    "repository-names action must be prepare/retry-blocked/refresh-work/redirects/adopt-source/apply/controls".into(),
                )),
            }
        }
        "lean4human-delivery" => {
            let root = args.root()?;
            match args.action()? {
                "reconcile" => {
                    ensure(args.flag("apply"), "reconcile requires --apply")?;
                    print(&crate::lean4human_delivery::reconcile(
                        &root,
                        &args.path("factory-stage")?,
                        args.get("service-id")?,
                        args.get("connection-id")?,
                    )?)
                }
                "prepare" => print(&crate::lean4human_delivery::prepare(
                    &root,
                    &args.path("state-dir")?,
                    args.get("identity")?,
                    args.get("service-id")?,
                    args.get("connection-id")?,
                )?),
                "status" | "resume" => {
                    let apply = args.action()? == "resume" && args.flag("apply");
                    ensure(
                        args.action()? != "resume" || apply,
                        "resume requires --apply",
                    )?;
                    print(&crate::lean4human_delivery::run(
                        &root,
                        &args.path("state-dir")?,
                        args.get("key")?,
                        apply,
                    )?)
                }
                _ => Err(Error::Invalid(
                    "lean4human-delivery action must be prepare/status/resume/reconcile".into(),
                )),
            }
        }
        "pins" => {
            let root = args.root()?;
            let config = read(&root.join("publisher.json"))?;
            let repo = s(&config["mathesis_repository"]);
            let commit = s(&config["mathesis_commit"]);
            ensure(
                matches(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$", repo),
                "invalid Mathesis repository",
            )?;
            full_sha(commit)?;
            append_env(
                "GITHUB_OUTPUT",
                &format!("repository={repo}\ncommit={commit}\n"),
            )?;
            print(&json!({"repository":repo,"commit":commit}))
        }
        "publish" => {
            let source = args.root()?;
            let stage = args.path("stage")?;
            match args.action()? {
                "prepare" => publisher::prepare_with_archives(
                    &args.path("catalog-binary")?,
                    &source,
                    &stage,
                    args.optional("archive-report").map(Path::new),
                ),
                "apply" => {
                    let report = args
                        .optional("report")
                        .map(PathBuf::from)
                        .unwrap_or_else(|| {
                            stage.with_file_name(format!(
                                "{}-apply.json",
                                stage.file_name().unwrap().to_string_lossy()
                            ))
                        });
                    let report = absolute(&report)?;
                    ensure(
                        !report.starts_with(&stage),
                        "report must be outside sealed stage",
                    )?;
                    let mut api = Github::environment()?;
                    let mut receipts = json!({});
                    let result = publisher::apply(&mut api, &source, &stage, &mut receipts);
                    write(
                        &report,
                        &json!({"schema":"mathesis.paper-factory-publication.v1","completed":result.is_ok(),"repositories":receipts,"error":result.as_ref().err().map(ToString::to_string)}),
                    )?;
                    result
                }
                _ => Err(Error::Invalid(
                    "publish action must be prepare/apply".into(),
                )),
            }
        }
        "factory" => {
            let output = args.path("output")?;
            let map = read(&args.path("mapping")?)?;
            let details = read(&args.path("details")?)?;
            let books = read(&args.path("book-works")?)?;
            let result = publisher::factory(
                &output,
                &map,
                &object(&details)?
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                &arr(&books).iter().map(|v| s(v).into()).collect(),
            )?;
            print(&result)
        }
        "guidance" => match args.action()? {
            "plan" => print(&crate::guidance::owner_plan(
                &args.root()?,
                args.optional("projection").map(Path::new),
                &args.path("output")?,
            )?),
            _ => Err(Error::Invalid("guidance action must be plan".into())),
        },
        "collection" => match args.action()? {
            "prepare" => crate::collection::prepare(
                &args.path("projection")?,
                &read(&args.path("detail")?)?,
                &args.path("output")?,
                args.get("api-base")?,
            ),
            "legacy-projection" => crate::collection::legacy_projection(
                &args.path("projection")?,
                &args.path("output")?,
            ),
            "deployment-files" => {
                for (n, b) in crate::collection::deployment_files() {
                    atomic(&args.path("output")?.join(n), &b)?;
                }
                Ok(())
            }
            _ => Err(Error::Invalid("unknown collection action".into())),
        },
        "verify-factory" => {
            let stage = args.path("stage")?;
            let report = args.path("report")?;
            ensure(
                !report.starts_with(&stage),
                "report must be outside sealed stage",
            )?;
            let attempts = args
                .optional("attempts")
                .unwrap_or("1")
                .parse::<u64>()
                .map_err(|_| Error::Invalid("invalid attempts".into()))?;
            ensure((1..=10).contains(&attempts), "attempts must be 1..10")?;
            let production_path = args.root()?.join("production.json");
            let prepared_required = production_path.try_exists()?
                && read(&production_path)?["whole_paper"]["prepared_publication"] == true;
            let http = Http::new()?;
            for n in 0..attempts {
                let r = publisher::verify(&stage, &http)?;
                write(&report, &r)?;
                if publisher::verification_complete(&r, prepared_required) {
                    return print(&r);
                }
                if n + 1 < attempts {
                    std::thread::sleep(std::time::Duration::from_secs(20))
                }
            }
            Err(Error::Retryable(
                "public paper readback incomplete; inspect report".into(),
            ))
        }
        "discover-paper-doi" => {
            let repo = args
                .optional("repository")
                .map(PathBuf::from)
                .or_else(|| args.positionals.first().map(PathBuf::from))
                .ok_or_else(|| Error::Invalid("repository required".into()))?;
            let r = crate::doi::discover(&repo, &Http::new()?)?;
            if let Some(out) = args.optional("output") {
                let out = absolute(Path::new(out))?;
                ensure(
                    !out.starts_with(repo.canonicalize()?),
                    "DOI report must be outside paper",
                )?;
                write(&out, &r)?;
            }
            print(&r)
        }
        "deploy-pages" => {
            let result =
                crate::pages::deploy(&std::env::vars().collect(), &mut crate::pages::GhPages)?;
            append_env(
                "GITHUB_OUTPUT",
                &format!("page_url={}\n", s(&result["page_url"])),
            )?;
            print(&result)
        }
        "check-monitor-repair" => {
            let root = args.root()?;
            run(
                &[
                    "bash".into(),
                    root.join("scripts/check-monitor-repair.sh")
                        .to_string_lossy()
                        .into_owned(),
                ],
                Some(&root),
            )
        }
        "material-policy" => {
            let request = stdin_json()?;
            print(&sdk(
                "MATHESIS_CATALOG_BINARY",
                "mathesis-catalog",
                "material-plan",
                &request,
            )?)
        }
        "request-curation" => request_cli(&args),
        "curate-targets" => curate_cli(&args),
        "paper-pipeline" => paper_pipeline_cli(&args),
        "hosted-materials" => hosted_cli(&args),
        "plan-content" => {
            let repo = args.path("repository")?;
            let output = args.path("output")?;
            ensure(!output.starts_with(&repo), "plan must be outside paper")?;
            let site = args.optional("site").map(PathBuf::from);
            let r = content::plan(&repo, site.as_deref())?;
            write(&output, &r)?;
            print(&r)
        }
        "serial-content" => serial_cli(&args),
        "produce-video" => {
            let mut args = args;
            args.positionals = vec!["video".into()];
            serial_cli(&args)
        }
        "promote-content" => print(&content::promote(
            &args.path("run")?,
            &args
                .optional("catalog")
                .map(PathBuf::from)
                .unwrap_or(args.root()?),
            &args.path("output")?,
        )?),
        "paper-products" => {
            let repo = args
                .positionals
                .first()
                .ok_or_else(|| Error::Invalid("paper-products <repository> <output>".into()))?;
            let output = args
                .positionals
                .get(1)
                .ok_or_else(|| Error::Invalid("paper-products output required".into()))?;
            print(&crate::products::inspect(
                Path::new(repo),
                Path::new(output),
            )?)
        }
        "cma-content" => match args.action()? {
            "export" => provider::export_sources(&args.path("run")?, &args.path("output")?),
            "bootstrap" => bootstrap(&read(&args.path("spec")?)?),
            "import" => {
                let state = read(&args.path("state")?)?;
                let handoff = read(&args.path("handoff")?)?;
                provider::import_sources(
                    &handoff,
                    &fs::read(args.path("archive")?)?,
                    &state,
                    &args.path("repository")?,
                    &args.path("run")?,
                    false,
                    false,
                    None,
                    None,
                )
                .map(|_| ())
            }
            _ => Err(Error::Invalid(
                "cma-content action must be export/import/bootstrap".into(),
            )),
        },
        "bootstrap" => bootstrap(&read(&args.path("spec")?)?),
        _ => Err(Error::Invalid(format!("unknown control {command}"))),
    }
}
fn paper_pipeline_cli(a: &Args) -> Result<()> {
    paper_pipeline_cli_with_readback(a, None)
}
fn paper_pipeline_cli_with_readback(
    a: &Args,
    readback: Option<&dyn crate::doi::Fetch>,
) -> Result<()> {
    use paper_pipeline::{whole, Checkpoints, Phase};
    let action = a.action()?;
    ensure(
        !a.flag("snapshot-only") || (action == "run" && a.flag("source-first")),
        "snapshot-only applies to source-first run",
    )?;
    if action == "reconcile" {
        return whole_reconcile_cli(a);
    }
    if action == "lean-workspace" {
        // The pinned harness profile is the one environment prepared targets
        // name; Mathlib's build cache is fetched separately by `lake`.
        let profile =
            crate::common::preparation("paper-preparation-profile", json!({"profile":"mathlib"}))?;
        let output = a.path("output")?;
        ensure(!output.exists(), "use a new Lean workspace directory")?;
        fs::create_dir_all(&output)?;
        let files = profile["files"]
            .as_object()
            .ok_or_else(|| Error::Invalid("harness profile lacks files".into()))?;
        for name in ["lean-toolchain", "lakefile.toml", "lake-manifest.json"] {
            let text = files
                .get(name)
                .and_then(Value::as_str)
                .ok_or_else(|| Error::Invalid(format!("harness profile lacks {name}")))?;
            ensure(
                profile["file_sha256"][name] == sha(text.as_bytes()),
                "harness profile file digest differs",
            )?;
            fs::write(output.join(name), text)?;
        }
        return print(&json!({"workspace":output,"environment":profile["environment"]}));
    }
    if action == "check-target" {
        // Statement-only pinned elaboration of one local Target.lean file; no
        // ledger, network, proof, admission or credit.
        use whole::publication::lean_check;
        let harness = crate::paper_targets::harness()?;
        let workspace = lean_check::workspace(&a.path("workspace")?)?;
        let lean = fs::read_to_string(a.path("target")?)?;
        let target_sha256 = crate::common::sha(lean.as_bytes());
        let statement = lean_check::Statement {
            key: lean_check::key(&target_sha256, &workspace.environment),
            target_sha256: target_sha256.clone(),
            lean,
            environment: workspace.environment.clone(),
        };
        return print(
            &match lean_check::elaborate(&statement, &workspace, &harness)? {
                lean_check::Checked::Passed(receipt) => json!({"state":"passed",
                "target_sha256":target_sha256,"environment":statement.environment,
                "closed_prop_guard":true,"checked_at":receipt["checked_at"]}),
                lean_check::Checked::Failed(log) => json!({"state":"failed",
                "target_sha256":target_sha256,"environment":statement.environment,"log":log}),
            },
        );
    }
    if action == "direct-leancheck" {
        // The agents' tool: the same pinned check and Lean slots as the
        // orchestrator, configured by the environment it set for the agent.
        let var = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .ok_or_else(|| Error::Dependency(format!("{name} is not set")))
        };
        return print(&paper_pipeline::direct::leancheck(
            &var("MATHESIS_DIRECT_SLOTS")?,
            &var("MATHESIS_DIRECT_WORKSPACE")?,
            &crate::paper_targets::harness()?,
            &a.path("target")?,
        )?);
    }
    if action == "direct-selfcheck" {
        let problems = paper_pipeline::direct::validate::validate(&std::env::current_dir()?)?;
        return print(&if problems.is_empty() {
            json!({"ok": true})
        } else {
            json!(problems)
        });
    }
    if action == "direct-run" {
        use paper_pipeline::direct::{self, Backend, Stage};
        let backend = Backend::parse(a.optional("agent").unwrap_or("claude"))?;
        let default_binary = match backend {
            Backend::Claude => "claude",
            Backend::Codex => "codex",
        };
        let model = |name: &str, default: &str| a.optional(name).unwrap_or(default).to_owned();
        let cfg = direct::Config {
            catalog: a.root()?,
            state: a.path("state")?,
            registry: a.path("registry")?,
            papers_origin: a
                .optional("papers-origin")
                .unwrap_or("https://github.com/mathesis-papers")
                .to_owned(),
            workspace: a.path("workspace")?,
            harness: crate::paper_targets::harness()?,
            exe: std::env::current_exe()?,
            backend,
            agent_binary: PathBuf::from(a.optional("agent-binary").unwrap_or(default_binary)),
            producer: model("producer-model", "opus"),
            auditor: model("auditor-model", "opus"),
            reader: model("reader-model", "sonnet"),
            budget: a
                .optional("budget")
                .unwrap_or("15")
                .parse()
                .map_err(|_| Error::Invalid("invalid --budget".into()))?,
            repair: match a.optional("repair").unwrap_or("on") {
                "on" => true,
                "off" => false,
                _ => return Err(Error::Invalid("--repair is on or off".into())),
            },
            redo: false,
        };
        let names: Vec<String> = match a.get("works")? {
            "all" => direct::works(&cfg.catalog)?.into_keys().collect(),
            list => list.split(',').map(str::to_owned).collect(),
        };
        let stages = Stage::parse(a.optional("stages").unwrap_or("prepare,reading,export"))?;
        let parallel = a
            .optional("parallel")
            .unwrap_or("3")
            .parse()
            .map_err(|_| Error::Invalid("invalid --parallel".into()))?;
        return print(&direct::batch(&cfg, &names, &stages, parallel)?);
    }
    if action == "check-prepared" {
        // Statement-only pinned elaboration of saved prepared targets. Reads
        // the private ledger; writes only prepared-checks/ records with --apply.
        let number = |name: &str, default: &str| -> Result<usize> {
            a.optional(name)
                .unwrap_or(default)
                .parse()
                .map_err(|_| Error::Invalid(format!("invalid --{name}")))
        };
        let config = read(&a.root()?.join("production.json"))?;
        let harness = crate::paper_targets::harness()?;
        let workspace = a.path("workspace")?;
        let mut api = Github::environment()?;
        let mut ledger = Ledger::new(&mut api, s(&config["state_repository"]))?;
        return print(&whole::publication::lean_check::run(
            &mut ledger,
            &whole::publication::lean_check::Lane {
                workspace: &workspace,
                harness: &harness,
                limit: number("limit", "40")?,
                parallel: number("parallel", "2")?,
                apply: a.flag("apply"),
                extra: whole::publication::bank::statements(&whole::publication::bank::load(
                    &a.root()?,
                )?)?,
            },
        )?);
    }
    let whole_requested = a.flag("whole-paper") || a.optional("input").is_some();
    ensure(
        !whole_requested || a.optional("intake").is_none(),
        "choose --input (whole paper) or --intake (existing fixed target)",
    )?;
    if action == "resources" {
        return print(&if whole_requested {
            whole::resources()?
        } else {
            paper_pipeline::resources()
        });
    }
    if a.flag("source-first") {
        ensure(
            a.optional("input").is_none()
                && a.optional("intake").is_none()
                && matches!(action, "plan" | "run"),
            "source-first plan/run uses the existing published repository name",
        )?;
    }
    if action == "plan" {
        if a.flag("source-first") {
            return print(
                &crate::paper_targets::whole_source::PublishedSources::direct_plan(
                    &a.root()?,
                    read(&a.root()?.join("publisher.json"))?,
                    a.get("repository")?,
                )?,
            );
        }
        if whole_requested {
            let input = serde_json::from_value(read(&a.path("input")?)?)?;
            return print(&whole::plan(&a.path("paper-repository")?, &input)?);
        }
        let intake: paper_pipeline::Intake = serde_json::from_value(read(&a.path("intake")?)?)?;
        let plan = paper_pipeline::plan(&a.path("paper-repository")?, &intake)?;
        return print(
            &json!({"key":plan["key"],"state":plan["phase"],"resources_sha256":plan["resources_sha256"],
            "registry_sha256":plan["identity"]["registry_sha256"],"provider_calls":0,"proof_credit":false}),
        );
    }
    ensure(
        matches!(
            action,
            "run"
                | "resume"
                | "status"
                | "revise"
                | "observe"
                | "publish"
                | "export"
                | "owner-stage"
                | "prepared-stage"
                | "adopt-prepared"
        ),
        "paper-pipeline action must be resources/plan/run/resume/status/revise/observe/publish/export/owner-stage/prepared-stage/adopt-prepared",
    )?;
    if matches!(action, "prepared-stage" | "adopt-prepared") {
        if action == "prepared-stage" {
            ensure(
                a.flag("rehearsal") && !a.flag("apply"),
                "prepared-stage reads isolated local checkpoints only",
            )?;
        }

        let root = a.root()?;
        let config = read(&root.join("publisher.json"))?;
        let allowed = read(&root.join("publish.json"))?;
        let work_document = read(&root.join("works.json"))?;
        let (works, eligible) =
            publisher::select_works(&config, &allowed, &work_document["works"])?;
        let selected = eligible
            .into_iter()
            .map(|key| (key.clone(), works[&key].clone()))
            .collect();
        let mut store = paper_pipeline::Rehearsal::open(&a.path("workspace")?.join("checkpoints"))?;
        if action == "adopt-prepared" {
            ensure(
                !a.flag("rehearsal") || !a.flag("apply"),
                "private Ledger adoption requires explicit apply outside rehearsal",
            )?;
            let (run, files) = whole::publication::adoption_files(
                a.get("key")?,
                &mut store,
                &selected,
                &read(&root.join("repositories.json"))?,
                &Http::new()?,
            )?;
            let mut result = json!({"status":"validated","key":run["key"],"files":files.len(),"provider_calls":0});
            if a.flag("apply") {
                let config = read(&root.join("production.json"))?;
                let mut api = Github::environment()?;
                let mut ledger = Ledger::new(&mut api, s(&config["state_repository"]))?;
                result["receipt"] = ledger.adopt_prepared(&run, &files)?;
                result["status"] = json!("adopted");
            }
            return print(&result);
        }
        let files = whole::publication::project(
            &mut store,
            &selected,
            &read(&root.join("repositories.json"))?,
            &Http::new()?,
        )?;
        let output = a.path("output")?;
        ensure(
            !output.exists(),
            "use a new prepared publication stage output",
        )?;
        for (name, bytes) in &files {
            atomic(&output.join(name), bytes)?;
        }
        return print(
            &json!({"status":"staged","feed":output.join(whole::publication::FEED),"targets":files.len()-1,"provider_calls":0}),
        );
    }
    let work = a.path("workspace")?;
    let mut api = if a.flag("rehearsal") {
        None
    } else {
        Some(Github::environment()?)
    };
    let config = if api.is_some() {
        read(&a.root()?.join("production.json"))?
    } else {
        json!({})
    };
    let mut store: Box<dyn Checkpoints + '_> = if let Some(api) = api.as_mut() {
        Box::new(Ledger::new(api, s(&config["state_repository"]))?)
    } else {
        Box::new(paper_pipeline::Rehearsal::open(&work.join("checkpoints"))?)
    };
    let mut run = if action == "run" {
        ensure(
            a.flag("apply") || a.flag("rehearsal"),
            "live paper run requires --apply; use --rehearsal for isolated provider testing",
        )?;
        let planned = if a.flag("source-first") {
            let plan = crate::paper_targets::whole_source::PublishedSources::direct_plan(
                &a.root()?,
                read(&a.root()?.join("publisher.json"))?,
                a.get("repository")?,
            )?;
            plan
        } else if whole_requested {
            let input = serde_json::from_value(read(&a.path("input")?)?)?;
            whole::plan(&a.path("paper-repository")?, &input)?
        } else {
            let intake = serde_json::from_value(read(&a.path("intake")?)?)?;
            paper_pipeline::plan(&a.path("paper-repository")?, &intake)?
        };
        if a.flag("source-first") {
            let plan: crate::whole_paper::Plan = serde_json::from_value(planned["plan"].clone())?;
            crate::whole_paper::operation(
                &plan,
                crate::whole_paper::Stage::Proposal,
                None,
                "local-codex",
                "local",
                provider::ORIGIN,
            )?;
        }
        let saved = if a.flag("source-first") {
            let retained = store.reserve_source(&planned, &mut |original| {
                crate::paper_targets::whole_source::reserved_by(&planned, original)
            })?;
            if let Some(original) = &retained {
                if original["key"] != planned["key"] {
                    return print(
                        &json!({"status":if original["kind"]==paper_pipeline::OPERATION {"recover_original_parent"} else {"retained_original"},"key":if original["kind"]==paper_pipeline::OPERATION {&original["identity"]["run"]}else{&original["key"]},"operation_key":if original["kind"]==paper_pipeline::OPERATION{original["key"].clone()}else{Value::Null},"phase":original["phase"],"provider_calls":0,"proof_credit":false,"published_source":planned["published_source"]}),
                    );
                }
            }
            retained.or_else(|| Some(planned.clone()))
        } else {
            store.get(s(&planned["key"]))?
        };
        if let Some(saved) = saved {
            ensure(
                saved["kind"] == planned["kind"]
                    && if planned["kind"] == whole::KIND {
                        saved["plan"] == planned["plan"]
                    } else {
                        saved["identity"] == planned["identity"]
                            && saved["source_bytes"] == planned["source_bytes"]
                    },
                "saved paper intake/source drift",
            )?;
            saved
        } else {
            store.save(&planned)?;
            planned
        }
    } else {
        store
            .get(a.get("key")?)?
            .ok_or_else(|| Error::Invalid("original paper pipeline checkpoint absent".into()))?
    };
    ensure(
        run["kind"] == paper_pipeline::KIND || run["kind"] == whole::KIND,
        "not a paper pipeline checkpoint",
    )?;
    let whole_run = run["kind"] == whole::KIND;
    if action == "owner-stage" {
        ensure(
            whole_run && !a.flag("apply"),
            "owner-stage prepares a whole-source maintenance patch without publication or apply",
        )?;
        let config = read(&a.root()?.join("publisher.json"))?;
        let owner_pr = a
            .optional("owner-pr")
            .map(|number| {
                number
                    .parse::<u64>()
                    .ok()
                    .filter(|number| *number > 0)
                    .ok_or_else(|| Error::Invalid("positive owner maintenance PR required".into()))
            })
            .transpose()?;
        return print(&whole::owner_stage::stage(
            &run,
            store.as_mut(),
            whole::owner_stage::Request {
                repo: &a.path("paper-repository")?,
                target: a.get("target")?,
                revision: s(&config["mathesis_commit"]),
                output: &a.path("output")?,
                owner_pr,
            },
            &Http::new()?,
        )?);
    }
    if a.flag("snapshot-only") {
        let plan: crate::whole_paper::Plan = serde_json::from_value(run["plan"].clone())?;
        let operation = crate::whole_paper::operation(
            &plan,
            crate::whole_paper::Stage::Proposal,
            None,
            "local-codex",
            "local",
            provider::ORIGIN,
        )?;
        return print(
            &json!({"schema":"mathesis.source-first-snapshot.v1","key":run["key"],"state":run["phase"],"published_source":run["published_source"],"proposal_operation":operation["key"],"proposal_prompt_bytes":s(&operation["request"]["initial_message"]).len(),"provider_calls":0,"proof_credit":false}),
        );
    }
    if action == "export" {
        ensure(
            whole_run,
            "export requires an original whole-paper checkpoint",
        )?;
        let version = a
            .get("version")?
            .parse::<u64>()
            .map_err(|_| Error::Invalid("published version required".into()))?;
        let export = whole::export(&run, store.as_mut(), &a.path("paper-repository")?, version)?;
        let output = a.path("output")?;
        atomic(&output, &packed(&export))?;
        return print(
            &json!({"schema":export["schema"],"state":export["state"],"output":output,"provider_calls":0,"new_admission":false,"new_proof_credit":false}),
        );
    }
    if action == "revise" {
        ensure(
            a.flag("apply") || a.flag("rehearsal"),
            "live preparation revision requires --apply",
        )?;
        let revised = if whole_run {
            ensure(
                a.optional("correction").is_none(),
                "whole-paper revision uses its original independent audit",
            )?;
            whole::revise(&run, &mut *store)?
        } else {
            let correction = String::from_utf8(read_cap(&a.path("correction")?, 12000)?)
                .map_err(|_| Error::Invalid("UTF-8 target correction required".into()))?;
            paper_pipeline::revision::revise(&run, &correction, &mut *store)?
        };
        return print(&json!({"key":revised["key"],"state":revised["phase"],
            "parent_key":run["key"],"provider_calls":0,"proof_credit":false,
            "next_action":"Explicitly resume this revised key with the original backend/workspace; the original run and operations remain preserved."}));
    }
    if action == "status" {
        return print(&serde_json::to_value(if whole_run {
            whole::outcome(&run)?
        } else {
            paper_pipeline::outcome(&run)?
        })?);
    }
    if action == "observe" {
        ensure(
            !whole_run,
            "observe uses the original per-target child key; resume the whole-paper key afterward",
        )?;
        ensure(
            a.flag("rehearsal") || a.flag("apply"),
            "live observation updates its original checkpoint and requires --apply",
        )?;
        let http;
        let public = if let Some(public) = readback {
            public
        } else {
            http = Http::new()?;
            &http
        };
        return print(&serde_json::to_value(paper_pipeline::observe_publication(
            &mut run,
            &mut *store,
            public,
        )?)?);
    }
    if matches!(action, "run" | "resume") {
        ensure(
            a.flag("apply") || a.flag("rehearsal"),
            "live paper resume requires --apply",
        )?;
        let backend = a
            .optional("provider")
            .or_else(|| {
                if whole_run || run["revision"].is_object() {
                    run["execution_backend"].as_str()
                } else {
                    None
                }
            })
            .unwrap_or("local-codex")
            .to_owned();
        ensure(
            matches!(backend.as_str(), "local-codex" | "cma"),
            "provider must be local-codex or cma",
        )?;
        ensure(
            !a.flag("rehearsal") || backend == "local-codex",
            "rehearsal permits only sequential local Codex, no fresh CMA admissions",
        )?;
        let mut cma = if backend == "cma" {
            Some(Cma::environment()?)
        } else {
            None
        };
        let lanes = if backend == "cma" {
            Some(hosted::workspaces()?)
        } else {
            None
        };
        let workspace = if let Some(lanes) = &lanes {
            lanes["collection"].clone()
        } else {
            "local".into()
        };
        if !a.flag("rehearsal") {
            ensure(config["enabled"] == true, "producer disabled")?;
        }
        let execution = paper_pipeline::Execution {
            backend: &backend,
            workspace: &workspace,
            work: &work,
            capacity: (!a.flag("rehearsal"))
                .then(|| config["authoring_concurrency"].as_u64().unwrap_or(1)),
            lanes: lanes.as_ref().map(|lanes| (&config, lanes)),
        };
        if whole_run && action == "resume" {
            if run["plan"]["revision"].is_object() {
                ensure(
                    run["execution_backend"] == backend && run["execution_workspace"] == workspace,
                    "resume preparation revision with its original backend/workspace",
                )?;
            }
            whole::activate_revision(&mut run, &mut *store)?;
        }
        if !whole_run && action == "resume" {
            paper_pipeline::revision::activate(&mut run, &mut *store, &backend, &workspace)?;
        }
        let mut advance = |store: &mut dyn Checkpoints| -> Result<paper_pipeline::Outcome> {
            if whole_run {
                let repo = a
                    .optional("paper-repository")
                    .map(|_| a.path("paper-repository"))
                    .transpose()?;
                whole::advance(
                    &mut run,
                    repo.as_deref(),
                    store,
                    cma.as_mut().map(|p| p as &mut dyn Provider),
                    &execution,
                )
            } else {
                paper_pipeline::advance(
                    &mut run,
                    store,
                    cma.as_mut().map(|p| p as &mut dyn Provider),
                    &execution,
                )
            }
        };
        let result = if a.flag("rehearsal") {
            advance(&mut *store)?
        } else {
            let http;
            let public = if let Some(readback) = readback {
                readback
            } else {
                http = Http::new()?;
                &http
            };
            advance(&mut paper_pipeline::reconcile::Admissions {
                store: &mut *store,
                public,
                enabled: true,
            })?
        };
        if result.state == Phase::AwaitingOwnerAdmission {
            let mut target = if whole_run {
                store.get(s(&run["active_child"]))?.ok_or_else(|| {
                    Error::Dependency("original candidate checkpoint absent".into())
                })?
            } else {
                run.clone()
            };
            let destination = if whole_run || target["whole_paper"].is_object() {
                work.join("owner-maintenance")
                    .join(s(&target["identity"]["intake"]["target_id"]))
            } else {
                work.join("owner-maintenance")
            };
            paper_pipeline::stage_bundle(&target, &mut *store, &destination)?;
            let audit = paper_pipeline::original_audit(&target, &mut *store)?;
            // Drop the ledger borrow before using its authenticated API. The
            // next ledger reads current state and fences the final checkpoint.
            if a.flag("apply") && !a.flag("rehearsal") {
                let checkpoint = target.clone();
                let parent_checkpoint = run.clone();
                drop(store);
                paper_pipeline::propose(&mut target, api.as_mut().unwrap(), &audit)?;
                let mut ledger =
                    Ledger::new(api.as_mut().unwrap(), s(&config["state_repository"]))?;
                ensure(ledger.get(s(&target["key"]))?.as_ref() == Some(&checkpoint),
                    "paper checkpoint advanced during owner maintenance; preserve the other operator's update")?;
                ledger.save(&target)?;
                if whole_run {
                    whole::observe_child(&mut run, &target, &mut ledger)?;
                    ensure(ledger.get(s(&run["key"]))?.as_ref() == Some(&parent_checkpoint),
                        "whole-paper checkpoint advanced during owner maintenance; preserve the other operator's update")?;
                    ledger.save(&run)?;
                } else {
                    run = target;
                }
            }
        }
        return print(&serde_json::to_value(if whole_run {
            whole::outcome(&run)?
        } else {
            paper_pipeline::outcome(&run)?
        })?);
    }
    ensure(
        run["identity"]["source_preparation"].is_null(),
        "source-first preparation is independent of publication",
    )?;
    ensure(!whole_run,"publish uses the active per-target child key from whole-paper status; original owner/CI/discovery gates apply to each target")?;
    ensure(!a.flag("rehearsal"), "rehearsal cannot publish")?;
    paper_pipeline::revision::gate(&run, &mut *store)?;
    ensure(
        run["preparation_revision"].is_null(),
        "use the selected target correction key for publication",
    )?;
    if run["revision"].is_object() {
        let audit = paper_pipeline::original_audit(&run, &mut *store)?;
        paper_pipeline::bundle(&run, None, &audit)?;
    }
    // Existing publisher prepares the whole admitted snapshot and seals its
    // inputs. No new feed writer, owner validator or publication authority.
    let root = a.root()?;
    let stage = a.path("stage")?;
    if !stage.exists() {
        if let Err(error) = publisher::prepare(&a.path("catalog-binary")?, &root, &stage) {
            run["phase"] = json!("needs_repair");
            run["repair"]=json!("Inspect the original publisher preparation failure and incomplete stage. Preserve unique evidence, repair its input, and use a fresh sealed publisher stage; retain these source operations.");
            run["last_error"] =
                json!({"message":error.to_string(),"stage":"publication_prepare","at":now()});
            store.save(&run)?;
            return print(&serde_json::to_value(paper_pipeline::outcome(&run)?)?);
        }
    }
    if !stage.join("seal.json").is_file() {
        run["phase"] = json!("needs_repair");
        run["repair"]=json!("The original publisher stage is incomplete. Inspect its preparation diagnostics and retain unique evidence before preparing a fresh stage; do not replay source preparation.");
        store.save(&run)?;
        return print(&serde_json::to_value(paper_pipeline::outcome(&run)?)?);
    }
    paper_pipeline::observe_feed(
        &mut run,
        &crate::paper_targets::feed::read(
            &stage.join("output/site").join(crate::paper_targets::FEED),
        )?,
    )?;
    store.save(&run)?;
    if run["phase"] == "stale_source" {
        return print(&serde_json::to_value(paper_pipeline::outcome(&run)?)?);
    }
    if a.flag("apply") {
        let checkpoint = run.clone();
        drop(store);
        let mut receipts = json!({});
        let published = publisher::apply(api.as_mut().unwrap(), &root, &stage, &mut receipts);
        run["publication_receipts"] = receipts;
        if let Err(error) = published {
            run["phase"] = json!("awaiting_discovery");
            run["repair"]=json!("Resume the original sealed publisher stage and inspect original publication receipts; do not regenerate provider work.");
            run["last_error"] = json!({"message":error.to_string(),"at":now()});
        } else if let Err(error) = paper_pipeline::readback(&mut run, &Http::new()?) {
            run["last_error"] = json!({"message":error.to_string(),"at":now()});
        }
        let mut ledger = Ledger::new(api.as_mut().unwrap(), s(&config["state_repository"]))?;
        ensure(ledger.get(s(&run["key"]))?.as_ref() == Some(&checkpoint),
            "paper checkpoint advanced during publication; retain original stage/receipts and the other operator's update")?;
        ledger.save(&run)?;
    }
    print(&serde_json::to_value(paper_pipeline::outcome(&run)?)?)
}

#[cfg(test)]
#[path = "cli/paper_observe_tests.rs"]
mod paper_observe_tests;
#[cfg(test)]
#[test]
fn snapshot_only_reconcile_is_rejected_before_dispatch() {
    let args = Args::parse(vec![
        "reconcile".into(),
        "--snapshot-only".into(),
        "--source-first".into(),
    ])
    .unwrap();
    let error = paper_pipeline_cli(&args).unwrap_err();
    assert!(error
        .to_string()
        .contains("snapshot-only applies to source-first run"));
}

#[cfg(test)]
#[test]
fn source_first_reconcile_rejects_tampered_stage_before_owner_effects() {
    let root = tempfile::tempdir().unwrap();
    let production = root.path().join("production.json");
    let mut config = json!({"enabled":true,"whole_paper":{"enabled":true}});
    write(&production, &config).unwrap();
    let stage = root.path().join("stage");
    let work = root.path().join("workspace");
    let feed_path = stage.join("output/site").join(crate::paper_targets::FEED);
    let seal_path = stage.join("seal.json");
    let mut feed = json!({"schema":"mathesis.paper-targets-index.v1","targets":[]});
    write(&feed_path, &feed).unwrap();
    let seal = publisher::seal_files(&stage).unwrap();
    write(&seal_path, &seal).unwrap();
    feed["generated_at"] = json!("changed after sealing");
    write(&feed_path, &feed).unwrap();
    crate::paper_targets::feed::Feed::new(&feed).unwrap();
    assert_eq!(read(&seal_path).unwrap(), seal);

    let mut arguments = vec![
        "reconcile".into(),
        "--source-first".into(),
        "--root".into(),
        root.path().to_str().unwrap().into(),
        "--stage".into(),
        stage.to_str().unwrap().into(),
        "--workspace".into(),
        work.to_str().unwrap().into(),
    ];
    let dry_run = Args::parse(arguments.clone()).unwrap();
    assert!(paper_pipeline_cli(&dry_run).is_ok());
    arguments.push("--apply".into());
    let apply = Args::parse(arguments).unwrap();
    let error = paper_pipeline_cli(&apply).unwrap_err();
    assert!(matches!(error, Error::Invalid(reason)
        if reason == "whole-paper reconciliation requires the exact sealed publisher stage"));
    config["whole_paper"]["enabled"] = json!(false);
    write(&production, &config).unwrap();
    assert!(paper_pipeline_cli(&apply).is_ok());
}

fn whole_reconcile_cli(a: &Args) -> Result<()> {
    ensure(
        a.optional("input").is_none()
            && a.optional("intake").is_none()
            && a.optional("paper-repository").is_none()
            && !a.flag("rehearsal"),
        "ordinary reconciliation consumes production Ledger and published source facts only",
    )?;
    let root = a.root()?;
    let config = read(&root.join("production.json"))?;
    // Disabled/dry-run must not require a credential, provider, source clone,
    // shared Ledger or an installed native proof harness.
    if let Some(skipped) = paper_pipeline::reconcile::skip(&config, a.flag("apply")) {
        return print(&skipped);
    }
    let stage = a.path("stage")?;
    let work = a.path("workspace")?;
    ensure(
        !work.starts_with(&stage),
        "whole caller workspace must be outside the sealed publisher stage",
    )?;
    ensure(
        read(&stage.join("seal.json"))? == publisher::seal_files(&stage)?,
        "whole-paper reconciliation requires the exact sealed publisher stage",
    )?;
    let http = Http::new()?;
    let mut sources = crate::paper_targets::whole_source::PublishedSources::new(
        &stage,
        read(&root.join("publisher.json"))?,
        http.clone(),
    )?;
    if a.flag("source-first") {
        sources = sources.prepare_sources();
    }
    let mut api = Github::environment()?;
    // Missing/unsupported saved execution is reported by the caller as an
    // actionable wait. Never substitute local Codex or change its workspace.
    let mut cma = Cma::environment().ok();
    // New sources use the configured lane; saved runs keep their own pins.
    // Paper preparation can then run beside media jobs instead of waiting for
    // the material lane's capacity.
    let lane = paper_pipeline::reconcile::preparation_lane(&config)?;
    let workspace = hosted::workspaces()
        .ok()
        .and_then(|m| m.get(lane).cloned())
        .unwrap_or_default();
    let feed = crate::paper_targets::feed::read(
        &stage.join("output/site").join(crate::paper_targets::FEED),
    )?;
    let controls = paper_pipeline::reconcile::Controls {
        apply: true,
        work: &work,
        workspace: &workspace,
        feed: &feed,
    };
    print(&paper_pipeline::reconcile::reconcile(
        &mut api,
        cma.as_mut().map(|p| p as &mut dyn Provider),
        &mut sources,
        &config,
        &controls,
        &http,
    )?)
}
fn request_cli(a: &Args) -> Result<()> {
    match a.action()? {
        "request" => {
            let v = read(&a.path("proposal")?)?;
            let body = preparation("request", json!({"value":v}))?["body"]
                .as_str()
                .ok_or_else(|| Error::Invalid("missing request Markdown".into()))?
                .to_owned();
            let title = format!("[Formalization] {}", s(&v["title"]));
            let query = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("title", &title)
                .append_pair("body", &body)
                .finish();
            print(
                &json!({"title":title,"body":body,"prefilled_url":format!("https://github.com/{}/issues/new?{query}",curation::QUEUE)}),
            )
        }
        "stage" => curation::stage(&read(&a.path("proposal")?)?, &a.path("output")?),
        "inventory" => {
            let (issues, observation) = if let Some(path) = a.optional("issues") {
                (
                    arr(&read(Path::new(path))?).to_vec(),
                    json!({"consistency":"operator-supplied exact fixture"}),
                )
            } else {
                curation::fetch()?
            };
            let (rows, _) = curation::prepare_records(&issues, &a.path("contribute")?)?;
            let out = a.path("output")?;
            let r = curation::write_inventory(&rows, &out)?;
            write(&out.with_extension("observation.json"), &observation)?;
            print(&r)
        }
        "check" => {
            let p = read(&a.path("proposal")?)?;
            let audit = read(&a.path("audit")?)?;
            let issues = if let Some(path) = a.optional("issues") {
                arr(&read(Path::new(path))?).to_vec()
            } else {
                curation::fetch()?.0
            };
            let rows =
                curation::inventory(&issues, &json!({"targets":{}}), &Default::default(), None)?;
            let r = rows
                .iter()
                .find(|r| r["request"] == p["request"])
                .ok_or_else(|| Error::Invalid("canonical request absent".into()))?;
            let sources = a.path("sources")?;
            let data = curation::local_sources(&sources, &sources, &p)?;
            print(&curation::validate(r, &p, &audit, &data)?)
        }
        "priority" => {
            let root = a.path("contribute")?;
            let sidecar = read(&a.path("sidecar")?)?;
            let registry = read(&root.join("targets.json"))?;
            let bindings = read(&root.join("source-bindings.json"))?;
            print(&preparation(
                "priority",
                json!({"registry":registry,"evidence":bindings,"priority":sidecar}),
            )?)
        }
        _ => Err(Error::Invalid("unknown request-curation action".into())),
    }
}
fn curate_cli(a: &Args) -> Result<()> {
    let root = a.root()?;
    let maintenance = a.flag("maintenance");
    let contribute = a.path("contribute")?;
    let out = a.path("output")?;
    let (issues, observation) = if let Some(path) = a.optional("issues") {
        (
            arr(&read(Path::new(path))?).to_vec(),
            json!({"consistency":"operator-supplied fixture"}),
        )
    } else {
        curation::fetch()?
    };
    let (mut records, mut registry) = curation::prepare_records(&issues, &contribute)?;
    curation::write_inventory(&records, &out)?;
    write(&out.with_extension("observation.json"), &observation)?;
    if !a.flag("apply") {
        return print(
            &json!({"records":records.len(),"provider_calls":0,"admission":false,"observation":observation}),
        );
    }
    let config = read(&root.join("production.json"))?;
    ensure(config["enabled"] == true, "producer disabled")?;
    let mut api = Github::environment()?;
    let mut ledger = Ledger::new(&mut api, s(&config["state_repository"]))?;
    let publication = curation::publish_inventory(ledger.api, &out)?;
    let mut cma = Cma::environment()?;
    let workspaces = hosted::workspaces()?;
    let workspace = workspaces["collection"].clone();
    let commit = cmd(&["git", "rev-parse", "HEAD"], Some(&root))?;
    let http = Http::new()?;
    if let Some(path) = a.optional("audit-proposal") {
        let p = read(Path::new(path))?;
        let r = records
            .iter()
            .find(|r| r["request"] == p["request"])
            .ok_or_else(|| Error::Invalid("candidate request absent".into()))?;
        ensure(
            r["state"] == "preparing"
                && r["request_kind"] == "formalization"
                && p["source_digest"] == r["source_digest"]
                && p["environment"] == registry["environment"]
                && p["target"]["target_digest"] == sha(s(&p["target"]["lean"]).as_bytes()),
            "stale/incompatible audit candidate",
        )?;
        preparation("reading", json!({"proposal":p}))?;
        curation::source_bytes(&p, &http)?;
        let fresh = ledger.jobs()?;
        let mut state = curation::intent(
            r,
            &commit,
            &workspace,
            "audit",
            Some(&p),
            cma.new_operation_origin(),
        )?;
        let key = s(&state["key"]).to_owned();
        let exists = ledger.get(&key)?.is_some()
            || fresh.iter().any(|j| {
                j["kind"] == curation::KIND
                    && j["identity"]["stage"] == "audit"
                    && j["identity"]["input"]["request"] == r["request"]
                    && j["identity"]["input"]["source_digest"] == r["source_digest"]
                    && j["identity"]["proposal_digest"] == sha(&packed(&p))
            });
        if !exists {
            if !ledger.admit(
                &state,
                config["authoring_concurrency"].as_u64().unwrap_or(1),
            )? {
                return print(
                    &json!({"state":"waiting_for_existing_capacity","request":r["request"],"provider_calls":0,"inventory_publication":publication}),
                );
            }
            hosted::reconcile_provider(
                &mut cma,
                &mut state,
                &mut |s| ledger.save(s),
                &config,
                &workspaces,
            )?;
        }
    }
    let mut result = curation::reconcile(
        &records,
        &mut ledger,
        &mut cma,
        &workspace,
        config["authoring_concurrency"].as_u64().unwrap_or(1),
        &commit,
        config["api_base"].as_str(),
        &http,
        Some((&config, &workspaces)),
    )?;
    let mut files = BTreeMap::new();
    for state in ledger.jobs()? {
        if state["kind"] != curation::KIND {
            continue;
        }
        let Some(r) = records.iter_mut().find(|r| {
            r["request"] == state["identity"]["input"]["request"]
                && r["source_digest"] == state["identity"]["input"]["source_digest"]
        }) else {
            continue;
        };
        if state["phase"] == "needs_attention" && state["output"]["disposition"] == "revise" {
            let mut reasons = arr(&state["output"]["clauses"])
                .iter()
                .filter(|c| c["verdict"] == "gap")
                .map(|c| {
                    format!(
                        "{} {} {}",
                        s(&c["conclusion"]),
                        s(&c["boundary_cases"]),
                        s(&c["nonvacuity"])
                    )
                })
                .collect::<Vec<_>>();
            reasons.extend(
                arr(&state["output"]["omitted_source_clauses"])
                    .iter()
                    .map(Value::to_string),
            );
            if !reasons.is_empty() {
                r["gaps"].as_array_mut().unwrap().push(json!({"code":"review_revision","detail":format!("Source reviewer requests revision: {}",reasons.join(" ").chars().take(12000).collect::<String>())}));
            }
        }
        if state["phase"] != "awaiting_maintenance" || r["state"] != "preparing" {
            continue;
        }
        let p = &state["proposal"];
        let sources = curation::source_bytes(p, &http)?;
        let mut locks = json!({});
        for e in fs::read_dir(contribute.join("environment"))? {
            let e = e?;
            if e.file_type()?.is_file() {
                locks[e.file_name().to_string_lossy().as_ref()] = json!(sha(&fs::read(e.path())?));
            }
        }
        ensure(p["environment_files"] == locks, "dependency lock changed")?;
        // The same host source/proposal/audit fences apply with or without the
        // downstream maintenance handoff; only the PR files are optional.
        let proposed = curation::maintenance_files(r, p, &state["output"], &sources, &registry)?;
        if maintenance {
            registry = serde_json::from_slice(&proposed["targets.json"])?;
            files.extend(proposed);
        }
        curation::apply_reading(r, p)?;
        r["basis"] = json!("separately_audited_proposal_pending_admission");
    }
    curation::write_inventory(&records, &out)?;
    result["inventory_publication"] = curation::publish_inventory(ledger.api, &out)?;
    // Upstream preparation and inventory publication are Mathesis-owned.
    // Downstream contribution PRs need separately authorized pull-request
    // write and are opt-in; the default run never touches mathesis-contribute.
    result["maintenance_pr"] = if maintenance {
        curation::propose_maintenance(ledger.api, &files)?
    } else {
        json!({"state":"disabled","reason":"upstream-only preparation; downstream maintenance requires --maintenance"})
    };
    print(&result)
}
fn hosted_cli(a: &Args) -> Result<()> {
    let action = a.action()?;
    let publication_wait = publication_wait_budget(a)?;
    if action == "reconcile" {
        if let Some(key) = a.optional("key") {
            hosted::validate_material_key(key)?;
            ensure(
                a.optional("resume-only") == Some("true"),
                "hosted-materials reconcile --key requires --resume-only",
            )?;
        }
    }
    let root = a.root()?;
    let workspace = a.path("workspace")?;
    if action == "reconcile" {
        if let Some(key) = a.optional("key") {
            hosted::validate_material_workspace(&workspace, key)?;
        }
    }
    fs::create_dir_all(&workspace)?;
    if action == "prepare-runtime" {
        let run = a.path("run")?;
        let runtime = material_runtime::prepare(&root, &run).inspect_err(|e| {
            if let Err(capture) = content::record_failure(&run, "native runtime preparation", e) {
                eprintln!("could not checkpoint native runtime preparation failure: {capture}");
            }
        })?;
        return print(&runtime);
    }
    if action == "plan" {
        return print(
            &json!({"schema":"mathesis.hosted-material-plan.v1","candidates":hosted::candidate_works(&root)?.iter().map(|w|json!({"work":w["work"],"version":w["current_version"]})).collect::<Vec<_>>(),"provider_calls":0}),
        );
    }
    if action == "evidence" && a.optional("visual-review").is_some() {
        let path = a.path("visual-review")?;
        ensure(
            fs::symlink_metadata(&path)?.is_file(),
            "visual review must be a regular file",
        )?;
        let review: Value = serde_json::from_slice(&read_cap(&path, 8 * 1024 * 1024)?)?;
        let config = read(&root.join("production.json"))?;
        let mut api = Github::environment()?;
        let mut ledger = Ledger::new(&mut api, s(&config["state_repository"]))?;
        let mut state = ledger
            .get(a.get("key")?)?
            .ok_or_else(|| Error::Invalid("missing job".into()))?;
        material_evidence::record_review(&mut ledger, &mut state, a.get("record")?, &review)?;
        return print(&state["latest_checks"]);
    }
    let result = if matches!(action, "build" | "evidence") {
        let run = a.path("run")?;
        let env = read(&run.join("envelope.json"))?;
        let runtime = if action == "build" {
            material_runtime::verify(&run).map(|_| ()).inspect_err(|e| {
                if let Err(capture) = content::record_failure(&run, "native runtime preflight", e) {
                    eprintln!("could not checkpoint native runtime failure: {capture}");
                }
            })
        } else {
            Ok(())
        };
        let result = runtime.and_then(|()| {
            content::validate_run(
                Path::new(s(&env["repository_path"])),
                &run,
                action == "build",
            )
        });
        if let Err(e) = &result {
            if action == "build"
                && !read(&run.join("checkpoint.json")).unwrap_or(Value::Null)["last_failure"]
                    .is_object()
            {
                if let Err(capture) = content::record_failure(&run, "host_build", e) {
                    eprintln!("could not checkpoint host build failure: {capture}");
                }
            }
        }
        // The existing container caller runs from the paper and supplies its
        // read-only publisher controls through MATERIAL_CONTROLS.
        let evidence_root = if a
            .optional("root")
            .or_else(|| a.optional("source"))
            .is_some()
        {
            root.clone()
        } else {
            std::env::var_os("MATERIAL_CONTROLS")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
        };
        let export = material_evidence::capture(&evidence_root, &run, None, result.is_ok())
            .and_then(|evidence| evidence.export(&run).map(|()| evidence.receipt));
        match (result, export) {
            (Err(original), capture) => {
                if let Err(e) = capture {
                    eprintln!("could not export material QA evidence: {e}");
                }
                return Err(original);
            }
            (Ok(result), capture) => {
                let receipt = capture?;
                if action == "evidence" {
                    return print(&receipt);
                }
                result
            }
        }
    } else {
        let config = read(&root.join("production.json"))?;
        ensure(
            action == "probe" || config["enabled"] == true,
            "hosted producer disabled",
        )?;
        if action == "probe" {
            let mut cma = Cma::environment()?;
            let origin = cma.new_operation_origin().to_owned();
            let workspaces = hosted::workspaces()?;
            for lane in arr(&config["lanes"]) {
                let sandbox = cma.facts(&origin, &workspaces[s(lane)])?;
                if config["execution_mode"] == "isolated" {
                    let other = if lane == "collection" {
                        "external"
                    } else {
                        "collection"
                    };
                    ensure(
                        sandbox != cma.facts(&origin, &workspaces[other])?,
                        "lanes resolve to same sandbox",
                    )?;
                }
            }
            return print(&json!({"state":"setup_ready","cma_origin":origin}));
        }
        let mut api = Github::environment()?;
        let mut ledger = Ledger::new(&mut api, s(&config["state_repository"]))?;
        match action {
            "attention" => {
                let ready = read(&workspace.join("ready.json"))?;
                let mut state = ledger
                    .get(s(&ready["key"]))?
                    .ok_or_else(|| Error::Invalid("missing job".into()))?;
                hosted::record_build_failure(
                    &root,
                    &mut ledger,
                    &mut state,
                    Path::new(s(&ready["run"])),
                )?;
                state
            }
            "publish" => {
                let mut published = match hosted::publish_checked(&root, &workspace, &mut ledger) {
                    Ok(result) => result,
                    Err(error) => {
                        let ready = read(&workspace.join("ready.json"))?;
                        content::record_failure(
                            Path::new(s(&ready["run"])),
                            "publication",
                            &error,
                        )?;
                        return Err(error);
                    }
                };
                if let Some(budget) = publication_wait {
                    full_sha(s(&published["published_commit"]))?;
                    // Only this acknowledged source commit suppresses the
                    // existing host-build attention path during a Pages wait.
                    append_env("GITHUB_OUTPUT", "source_committed=true\n")?;
                    let report = hosted::wait_for_publication(
                        &workspace,
                        &mut ledger,
                        &mut published,
                        budget,
                    )?;
                    published["publication_readback"] = report;
                }
                published
            }
            "reconcile" => {
                let mut cma = Cma::environment()?;
                let stage = a.optional("factory-stage").map(PathBuf::from);
                let mut r = if let Some(key) = a.optional("key") {
                    hosted::reconcile_saved_key(
                        &root,
                        &workspace,
                        &config,
                        &mut ledger,
                        &mut cma,
                        &hosted::workspaces()?,
                        stage.as_deref(),
                        key,
                    )?
                } else {
                    let reconcile = if a.optional("resume-only") == Some("true") {
                        hosted::reconcile_saved
                    } else {
                        hosted::reconcile
                    };
                    reconcile(
                        &root,
                        &workspace,
                        &config,
                        &mut ledger,
                        &mut cma,
                        &hosted::workspaces()?,
                        stage.as_deref(),
                    )?
                };
                if let Some(key) = a.optional("key") {
                    let original = ledger.get(key)?.ok_or_else(|| {
                        Error::Conflict("selected original material job disappeared".into())
                    })?;
                    let outcome = material_outcome::project(key, &r, &original, &config)?;
                    r["state"] = outcome["outcome"].clone();
                    r["selected_outcome"] = outcome;
                }
                if r["state"] == "ready_for_host_qa" {
                    append_env(
                        "GITHUB_OUTPUT",
                        &format!(
                            "ready=true\nrun={}\nrepository={}\n",
                            s(&r["run"]),
                            s(&r["repository"])
                        ),
                    )?;
                }
                r
            }
            _ => return Err(Error::Invalid("unknown hosted-materials action".into())),
        }
    };
    let mut status: Value = [
        "state",
        "phases",
        "needs_attention",
        "waiting",
        "admitted",
        "admission_mode",
        "lane_capacity",
        "source_restores",
        "selected_key",
        "selected_outcome",
        "selected_publication_readback",
        "publication_readback",
    ]
    .iter()
    .filter_map(|k| result.get(*k).map(|v| ((*k).to_owned(), v.clone())))
    .collect();
    if status["state"].is_null() {
        status["state"] = result["phase"].clone();
    }
    write(&workspace.join("status.json"), &status)?;
    if action == "reconcile" {
        append_env(
            "GITHUB_STEP_SUMMARY",
            &format!(
                "\n### Paper material processing\n\n```json\n{}\n```\n",
                serde_json::to_string_pretty(&status)?
            ),
        )?;
    }
    print(&status)?;
    if let Some(outcome) = status.get("selected_outcome") {
        material_outcome::finish(&workspace, outcome)?;
    }
    if let Some(report) = status.get("publication_readback") {
        hosted::require_publication_readback(report)?;
    }
    Ok(())
}

fn publication_wait_budget(a: &Args) -> Result<Option<hosted::PublicationWaitBudget>> {
    let enabled = a.flag("wait-for-readback");
    let attempts = a.optional("readback-attempts");
    let interval = a.optional("readback-interval-seconds");
    if !enabled && attempts.is_none() && interval.is_none() {
        return Ok(None);
    }
    ensure(
        a.action()? == "publish" && enabled,
        "publication readback options require hosted-materials publish --wait-for-readback",
    )?;
    let parse = |value: Option<&str>, default, option| {
        value.map_or(Ok(default), |value| {
            value
                .parse::<u64>()
                .map_err(|_| Error::Invalid(format!("{option} must be a bounded positive integer")))
        })
    };
    Ok(Some(hosted::PublicationWaitBudget::new(
        parse(attempts, 40, "--readback-attempts")?,
        parse(interval, 15, "--readback-interval-seconds")?,
    )?))
}
#[cfg(test)]
#[path = "cli/hosted_selection_tests.rs"]
mod hosted_selection_tests;

fn serial_cli(a: &Args) -> Result<()> {
    use fs2::FileExt;
    let workspace = a.path("workspace")?;
    let cohort = read(&workspace.join("cohort.json"))?;
    content::validate_cohort(&cohort)?;
    let action = a.action()?;
    if action == "preview" {
        return print(&json!({"preview":content::preview(&workspace,&cohort)?}));
    }
    if action == "check" {
        let run = a.path("run")?;
        let env = read(&run.join("envelope.json"))?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(workspace.join("serial.lock"))?;
        lock.try_lock_exclusive()
            .map_err(|_| Error::Conflict("another serial worker owns workspace".into()))?;
        if run.join("checkpoint.json").exists() {
            let mut history = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(run.join("check-history.jsonl"))?;
            writeln!(
                history,
                "{}",
                json!({"at":now(),"checkpoint":read(&run.join("checkpoint.json"))?})
            )?;
        }
        let r = content::validate_run(
            Path::new(s(&env["repository_path"])),
            &run,
            a.flag("rebuild"),
        );
        content::preview(&workspace, &cohort)?;
        return print(&r?);
    }
    let selected: Vec<_> = arr(&cohort["papers"])
        .iter()
        .filter(|p| a.optional("paper").map(|id| p["id"] == id).unwrap_or(true))
        .collect();
    ensure(!selected.is_empty(), "paper absent from cohort")?;
    if action == "status" {
        let rows=selected.iter().map(|p|{let run=content::previous_attempt(&workspace,p)?;Ok(json!({"work":p["id"],"checkpoint":run.map(|r|read(&r.join("checkpoint.json"))).transpose()?}))}).collect::<Result<Vec<_>>>()?;
        return print(&json!(rows));
    }
    ensure(
        !a.flag("source-only") || (action == "run" && a.optional("paper").is_some()),
        "source-only requires run --paper",
    )?;
    let template = a.path("template")?;
    let toolchain = a.optional("toolchain").map(PathBuf::from);
    let lock = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(workspace.join("serial.lock"))?;
    lock.try_lock_exclusive()
        .map_err(|_| Error::Conflict("another serial worker owns workspace".into()))?;
    for p in selected {
        let result = match action {
            "prepare" => {
                let (_, run, env) = content::prepare(
                    &workspace,
                    p,
                    &template,
                    a.flag("allow-request-registration"),
                    toolchain.as_deref(),
                    None,
                    None,
                )?;
                json!({"run":run,"identity":env["identity"]})
            }
            "run" => content::run_paper(
                &workspace,
                p,
                &template,
                a.flag("allow-request-registration"),
                a.optional("model"),
                toolchain.as_deref(),
                a.flag("source-only"),
            )?,
            "video" => content::video(
                &workspace,
                p,
                &template,
                toolchain.as_deref(),
                a.optional("model"),
            )?,
            _ => return Err(Error::Invalid("unknown serial-content action".into())),
        };
        print(&result)?;
    }
    content::preview(&workspace, &cohort)?;
    Ok(())
}
fn bootstrap(spec: &Value) -> Result<()> {
    let key = s(&spec["key"]);
    ensure(matches(r"^[a-f0-9]{64}$", key), "invalid bootstrap key")?;
    let identity = &spec["identity"];
    let root = std::env::current_dir()?.join("mathesis-content").join(key);
    fs::create_dir_all(&root)?;
    let template = root.join("template");
    content::checkout(
        "mathesis-papers/paper-template",
        &template,
        Some(s(&identity["template_commit"])),
    )?;
    let workspace = root.join("workspace");
    fs::create_dir_all(&workspace)?;
    let p = &identity["paper"];
    content::checkout(
        s(&p["repository"]),
        &workspace.join("papers").join(s(&p["id"])),
        Some(s(&spec["paper_commit"])),
    )?;
    let projection = if spec["projection"].is_object() {
        let path = root.join("frozen-input");
        provider::restore_projection(&spec["projection"], &path)?;
        Some(path)
    } else {
        None
    };
    let (repo, run, env) = content::prepare(
        &workspace,
        p,
        &template,
        identity["allow_request_registration"] == true,
        None,
        projection.as_deref(),
        None,
    )?;
    ensure(
        env["identity"] == *identity,
        "frozen source/template/skill differs",
    )?;
    print(
        &json!({"repository":repo,"run":run,"prompt":run.join("prompt.txt"),"export_command":[std::env::current_exe()?.to_string_lossy(),"cma-content","export","--run",run.to_string_lossy(),"--output",root.to_string_lossy()]}),
    )
}
