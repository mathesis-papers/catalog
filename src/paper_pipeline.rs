//! Executable paper intake. Mathematical policy stays in the native proof
//! harness; provider lifecycle, protected maintenance and publication reuse the
//! existing catalog interfaces. No proof, claim or credit is minted here.
use crate::{
    common::*,
    github::{Api, Ledger},
    provider::{self, Provider},
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

mod maintenance;
pub(crate) use maintenance::engineering;
mod source_owner;
pub use source_owner::OwnerBase;
pub mod direct;
pub mod reconcile;
pub mod revision;
#[cfg(test)]
mod tests;
pub mod whole;

pub const KIND: &str = "mathesis.paper-pipeline.v1";
pub const OPERATION: &str = "mathesis.paper-preparation.v1";
const POLICY: &str = include_str!("../resources/paper-pipeline.md");
const INTAKE_SCHEMA: &str = include_str!("../contracts/paper-intake-v1.schema.json");
const CAP: usize = 512 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intake {
    pub schema: String,
    pub repository: String,
    pub branch: String,
    pub base_revision: String,
    pub target_id: String,
    pub kind: String,
    pub source: Source,
    pub brief: Brief,
    #[serde(default)]
    pub primary: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub revision: String,
    pub path: String,
    pub sha256: String,
    pub locator: String,
    pub authors: Vec<String>,
    pub prior_credit: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    pub definitions: String,
    pub domains: String,
    pub quantifiers: String,
    pub assumptions: String,
    pub conclusions: String,
    pub boundaries: String,
    pub nonvacuity: String,
    pub why_useful: String,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    AwaitingPreparation,
    AwaitingAudit,
    AwaitingCandidateIntake,
    CandidateIntakeComplete,
    Prepared,
    RequiresSourceRevision,
    AwaitingOwnerAdmission,
    AwaitingElaboration,
    AwaitingDiscovery,
    Published,
    ProviderUncertain,
    StaleSource,
    NeedsRepair,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Outcome {
    pub schema: String,
    pub key: String,
    pub state: Phase,
    pub repair: String,
    pub evidence: Value,
    pub proof_credit: bool,
}

/// Real instruction bytes travel with each operation, including CMA. A saved
/// run retains this exact contract even after a later catalog deployment.
pub fn resources() -> Value {
    json!({"schema":"mathesis.paper-execution-policy.v1", "model":"gpt-6.2-sol",
        "reasoning_effort":"high", "deadline_seconds":900, "output_bytes":CAP,
        "policy":POLICY, "policy_sha256":sha(POLICY.as_bytes()),
        "intake_schema":INTAKE_SCHEMA, "intake_schema_sha256":sha(INTAKE_SCHEMA.as_bytes())})
}

fn text(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 60000
}
fn validate_intake(intake: &Intake) -> Result<()> {
    ensure(
        intake.schema == "mathesis.paper-intake.v1"
            && matches(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$", &intake.repository)
            && matches(r"^[A-Za-z0-9_-]{1,100}$", &intake.target_id)
            && matches!(intake.kind.as_str(), "written-result" | "open-question")
            && text(&intake.branch),
        "invalid paper intake identity",
    )?;
    full_sha(&intake.base_revision)?;
    full_sha(&intake.source.revision)?;
    safe_path(&intake.source.path)?;
    ensure(
        !intake.source.path.starts_with("lean/")
            && !intake.source.path.starts_with(".github/")
            && matches(r"^[a-f0-9]{64}$", &intake.source.sha256)
            && text(&intake.source.locator)
            && text(&intake.source.prior_credit)
            && !intake.source.authors.is_empty()
            && intake.source.authors.iter().all(|s| text(s)),
        "incomplete immutable paper source/credit",
    )?;
    let brief = serde_json::to_value(&intake.brief)?;
    ensure(
        object(&brief)?.values().all(|v| text(s(v))),
        "complete mathematical brief required",
    )
}

/// Git object reads only: no checkout, index, filters, hooks or candidate code.
fn blob(repo: &Path, revision: &str, path: &str, cap: usize) -> Result<Vec<u8>> {
    full_sha(revision)?;
    safe_path(path)?;
    let tree = cmd(&["git", "ls-tree", revision, "--", path], Some(repo))?;
    ensure(
        tree.starts_with("100644 blob ")
            && tree.ends_with(&format!("\t{path}"))
            && tree.lines().count() == 1,
        "source/registry must be one ordinary Git blob",
    )?;
    let mut child = Command::new("git")
        .args(["cat-file", "blob", &format!("{revision}:{path}")])
        .current_dir(repo)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut data = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(cap as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > cap {
        child.kill()?;
        child.wait()?;
        return Err(Error::Invalid("Git source exceeds bound".into()));
    }
    ensure(child.wait()?.success(), "Git blob unavailable")?;
    Ok(data)
}

pub(crate) fn installed_continuity(repo: &Path, revision: &str) -> Result<Option<Vec<u8>>> {
    full_sha(revision)?;
    let path = crate::paper_targets::CONTINUITY_PATH;
    if cmd(&["git", "ls-tree", revision, "--", path], Some(repo))?.is_empty() {
        return Ok(None);
    }
    blob(repo, revision, path, CAP).map(Some)
}

pub fn plan(repo: &Path, intake: &Intake) -> Result<Value> {
    validate_intake(intake)?;
    cmd(
        &[
            "git",
            "merge-base",
            "--is-ancestor",
            &intake.source.revision,
            &intake.base_revision,
        ],
        Some(repo),
    )?;
    let source = blob(
        repo,
        &intake.source.revision,
        &intake.source.path,
        2 * 1024 * 1024,
    )?;
    ensure(
        sha(&source) == intake.source.sha256,
        "source drift: immutable manuscript hash differs",
    )?;
    let source = String::from_utf8(source)
        .map_err(|_| Error::Invalid("UTF-8 manuscript member required".into()))?;
    let registry_bytes = blob(
        repo,
        &intake.base_revision,
        "lean/targets.json",
        32 * 1024 * 1024,
    )?;
    let registry: Value = serde_json::from_slice(&registry_bytes)?;
    let installed = installed_continuity(repo, &intake.base_revision)?;
    let origin = crate::paper_targets::location::intake_origin(
        &intake.repository,
        &registry,
        &intake.base_revision,
        installed.as_deref(),
    )?;
    preparation("paper-registry", json!({"registry":registry}))?;
    ensure(
        registry["targets"].get(&intake.target_id).is_none(),
        "target ID already exists; preserve its original statement and evidence",
    )?;
    loaded_plan_at_origin(intake, source, registry, &registry_bytes, &origin)
}

fn loaded_plan_at_origin(
    intake: &Intake,
    source: String,
    registry: Value,
    registry_bytes: &[u8],
    origin: &crate::paper_targets::location::RepositoryOrigin,
) -> Result<Value> {
    ensure(
        origin.contains(&intake.repository),
        "intake is outside authenticated paper location",
    )?;
    // Canonicalize only a newly loaded intake, before its first durable identity
    // or provider request exists. Saved operations/handoffs are never rewritten.
    let mut intake = intake.clone();
    intake.repository = origin.origin().into();
    loaded_plan(&intake, source, registry, registry_bytes)
}

fn loaded_plan(
    intake: &Intake,
    source: String,
    registry: Value,
    registry_bytes: &[u8],
) -> Result<Value> {
    ensure(
        registry["repository"] == intake.repository && registry["branch"] == intake.branch,
        "intake differs from owner-installed paper registry origin",
    )?;
    let input = serde_json::to_value(intake)?;
    let identity = json!({"intake":input,"registry_sha256":sha(registry_bytes)});
    let key = sha(&packed(&identity));
    let resource = resources();
    Ok(
        json!({"schema":KIND,"kind":KIND,"key":key,"identity":identity,
        "phase":"awaiting_preparation","registry":registry,"source_bytes":source,
        "resources_sha256":sha(&packed(&resource)),"resources":resource,
        "proof_credit":false}),
    )
}

fn independent_plan(
    intake: &Intake,
    source: String,
    plan: &crate::whole_paper::Plan,
    context: Value,
) -> Result<Value> {
    validate_intake(intake)?;
    let source_preparation = plan
        .source_preparation
        .as_ref()
        .ok_or_else(|| Error::Invalid("source-first context required".into()))?;
    ensure(
        sha(source.as_bytes()) == intake.source.sha256,
        "candidate original source differs",
    )?;
    let identity = json!({"intake":intake,"source_preparation":{"plan_key":plan.key,"profile_sha256":sha(&packed(&source_preparation.profile)),"source_context_sha256":sha(&packed(&serde_json::to_value(source_preparation)?)),"handoff_sha256":context["handoff_sha256"]}});
    let key = sha(&packed(&identity));
    let resource = &plan.resources["execution_policy"];
    Ok(
        json!({"schema":KIND,"kind":KIND,"key":key,"identity":identity,"phase":"awaiting_preparation","registry":null,"preparation_profile":source_preparation.profile,"source_bytes":source,"whole_paper":context,"resources_sha256":sha(&packed(resource)),"resources":resource,"proof_credit":false}),
    )
}

fn independent(run: &Value) -> bool {
    run["identity"]["source_preparation"].is_object()
}

fn environment(run: &Value) -> &Value {
    if independent(run) {
        &run["preparation_profile"]["environment"]
    } else {
        &run["registry"]["environment"]
    }
}

pub trait Checkpoints {
    fn get(&mut self, key: &str) -> Result<Option<Value>>;
    fn jobs(&mut self) -> Result<Vec<Value>>;
    /// Persist a fresh intent only while its checkpoint is still absent.
    fn create(&mut self, state: &Value) -> Result<()>;
    fn reserve_source(
        &mut self,
        _state: &Value,
        _matches_original: &mut dyn FnMut(&Value) -> Result<bool>,
    ) -> Result<Option<Value>> {
        Err(Error::Dependency(
            "checkpoint store lacks atomic edition reservation".into(),
        ))
    }
    /// Atomically check shared capacity and create an absent paid intent.
    /// Stores without a serialized or conditional resource snapshot fail closed.
    fn admit(&mut self, _state: &Value, _capacity: u64) -> Result<bool> {
        Err(Error::Dependency(
            "checkpoint store lacks atomic shared paid admission".into(),
        ))
    }
    fn save(&mut self, state: &Value) -> Result<()>;
    fn bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>>;
    fn preserve(&mut self, state: &Value, path: &str, bytes: &[u8]) -> Result<()>;
    /// Saved statement-only Lean check of a prepared target, outside `jobs/`.
    /// Stores without this record report none, so rows stay `pending`.
    fn prepared_check(&mut self, _key: &str) -> Result<Option<Value>> {
        Ok(None)
    }
    fn save_prepared_check(&mut self, _key: &str, _state: &Value) -> Result<()> {
        Err(Error::Dependency(
            "checkpoint store lacks prepared statement checks".into(),
        ))
    }
}
impl Checkpoints for Ledger<'_> {
    fn get(&mut self, key: &str) -> Result<Option<Value>> {
        Ledger::get(self, key)
    }
    fn jobs(&mut self) -> Result<Vec<Value>> {
        Ledger::jobs(self)
    }
    fn create(&mut self, state: &Value) -> Result<()> {
        Ledger::create(self, state)
    }
    fn reserve_source(
        &mut self,
        state: &Value,
        matches_original: &mut dyn FnMut(&Value) -> Result<bool>,
    ) -> Result<Option<Value>> {
        Ledger::reserve_source(self, state, matches_original)
    }
    fn admit(&mut self, state: &Value, capacity: u64) -> Result<bool> {
        Ledger::admit(self, state, capacity)
    }
    fn save(&mut self, state: &Value) -> Result<()> {
        Ledger::save(self, state)
    }
    fn bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        self.get_bytes(path)
    }
    fn preserve(&mut self, state: &Value, path: &str, bytes: &[u8]) -> Result<()> {
        self.put(state, BTreeMap::from([(path.into(), bytes.to_vec())]))
    }
    fn prepared_check(&mut self, key: &str) -> Result<Option<Value>> {
        Ledger::prepared_check(self, key)
    }
    fn save_prepared_check(&mut self, key: &str, state: &Value) -> Result<()> {
        Ledger::save_prepared_check(self, key, state)
    }
}

/// Explicit isolated rehearsal storage; production uses the existing private
/// ledger above. This changes storage only, not preparation/admission policy.
pub struct Rehearsal {
    root: PathBuf,
    _lock: fs::File,
}
impl Rehearsal {
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root.join("jobs"))?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("run.lock"))?;
        lock.try_lock_exclusive()
            .map_err(|_| Error::Conflict("paper rehearsal already active".into()))?;
        Ok(Self {
            root: root.to_path_buf(),
            _lock: lock,
        })
    }
}
impl Drop for Rehearsal {
    fn drop(&mut self) {
        // The store owns this lock's lifetime. A child can temporarily retain
        // the open file description across spawn, so closing our File alone
        // need not release it. Unlock before close; File drop remains the
        // fallback if the OS reports an unlock error that Drop cannot return.
        let _ = FileExt::unlock(&self._lock);
    }
}
impl Checkpoints for Rehearsal {
    fn get(&mut self, key: &str) -> Result<Option<Value>> {
        self.bytes(&format!("jobs/{key}.json"))?
            .map(|b| Ok(serde_json::from_slice(&b)?))
            .transpose()
    }
    fn jobs(&mut self) -> Result<Vec<Value>> {
        let mut jobs = Vec::new();
        for entry in fs::read_dir(self.root.join("jobs"))? {
            let entry = entry?;
            if entry.path().extension().is_some_and(|e| e == "json") {
                jobs.push(read(&entry.path())?);
            }
        }
        Ok(jobs)
    }
    fn save(&mut self, state: &Value) -> Result<()> {
        let key = s(&state["key"]);
        ensure(matches(r"^[a-f0-9]{64}$", key), "invalid checkpoint key")?;
        write(&self.root.join(format!("jobs/{key}.json")), state)
    }
    fn create(&mut self, state: &Value) -> Result<()> {
        ensure(
            self.get(s(&state["key"]))?.is_none(),
            "paper checkpoint already exists; retain the original operation",
        )?;
        // open() holds the exclusive rehearsal lock across the check and save.
        self.save(state)
    }
    fn reserve_source(
        &mut self,
        state: &Value,
        matches_original: &mut dyn FnMut(&Value) -> Result<bool>,
    ) -> Result<Option<Value>> {
        if let Some(existing) = self.get(s(&state["key"]))? {
            return Ok(Some(existing));
        }
        for original in crate::github::source_reservation_order(&self.jobs()?) {
            if matches_original(original)? {
                return Ok(Some(original.clone()));
            }
        }
        self.create(state)?;
        Ok(None)
    }
    fn admit(&mut self, state: &Value, capacity: u64) -> Result<bool> {
        // The existing exclusive lock covers the entire rehearsal lifetime.
        ensure(state["phase"] == "intent", "fresh paid intent required")?;
        if admission_for(&self.jobs()?, capacity, state)? == 0 {
            return Ok(false);
        }
        self.create(state)?;
        Ok(true)
    }
    fn bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        safe_path(path)?;
        let path = self.root.join(path);
        match fs::symlink_metadata(&path) {
            Ok(meta) => {
                ensure(
                    meta.is_file() && !meta.file_type().is_symlink(),
                    "checkpoint must be a regular file",
                )?;
                Ok(Some(fs::read(path)?))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn preserve(&mut self, state: &Value, path: &str, bytes: &[u8]) -> Result<()> {
        if let Some(original) = self.bytes(path)? {
            ensure(original == bytes, "original provider output is immutable")?;
        } else {
            atomic(&self.root.join(path), bytes)?;
        }
        self.save(state)
    }
}

pub fn operation_key(run: &Value, stage: &str) -> String {
    sha(&packed(&json!({"run":run["key"],"stage":stage})))
}
pub fn operation(
    run: &Value,
    stage: &str,
    backend: &str,
    workspace: &str,
    origin: &str,
) -> Result<Value> {
    ensure(
        matches!(stage, "proposal" | "audit") && matches!(backend, "local-codex" | "cma"),
        "invalid preparation backend/stage",
    )?;
    ensure(
        run["resources_sha256"] == sha(&packed(&run["resources"])),
        "saved instruction bytes differ",
    )?;
    if independent(run) {
        ensure(
            run["registry"].is_null()
                && run["identity"]["source_preparation"]["profile_sha256"]
                    == sha(&packed(&run["preparation_profile"]))
                && run["identity"]["source_preparation"]["handoff_sha256"]
                    == run["whole_paper"]["handoff_sha256"],
            "source-first candidate context differs",
        )?;
    }
    let input = &run["identity"]["intake"];
    let key = operation_key(run, stage);
    let mut packet = json!({"stage":stage,"intake":input,"source_bytes":run["source_bytes"],
        "environment":environment(run),"producer_operation":operation_key(run,"proposal"),
        "auditor_operation":operation_key(run,"audit"),"proposal":run["proposal"],
        "proposal_digest":run.get("proposal").map(|p|sha(&packed(p))),"resources":run["resources"]});
    // Add discovery provenance only for the new route. Existing single-target
    // request bytes and operation handles remain unchanged.
    if let Some(context) = run.get("whole_paper") {
        packet["whole_paper"] = context.clone();
    }
    if let Some(revision) = run.get("revision") {
        packet["preparation_revision"] = revision.clone();
    }
    if independent(run) {
        packet["source_preparation"] = run["identity"]["source_preparation"].clone();
        packet["preparation_profile"] = run["preparation_profile"].clone();
    }
    let destination = format!("mathesis-content/{key}/{stage}.json");
    let prompt = format!("{}\n\nThis is the {stage} operation. Return exactly the JSON packet described by policy. For CMA file handoff also save those SAME JSON bytes to {destination} under the worktree; this is the only permitted file write. All other tool use remains prohibited. Local Codex returns the JSON as its final answer; the host saves it.\n\nComplete host packet:\n{}", s(&run["resources"]["policy"]), serde_json::to_string(&packet)?);
    let prompt = if run["revision"].is_object() {
        format!("{prompt}\n\nThis is the explicitly selected single correction. The retained rejected raw packets and operator correction are evidence. Use the exact immutable intake, target ID, source and environment supplied above. Repair the rejection and scope without adding hypotheses or unrelated conclusions. The producer must return the new operation identities and exact source metadata. The independent auditor must check the new proposal against the full source and selected scope; the old audit is correction context only.")
    } else {
        prompt
    };
    ensure(
        prompt.len() <= 3 * 1024 * 1024,
        "paper provider packet exceeds bound",
    )?;
    let request = json!({"name":format!("Paper {stage} {}",&key[..16]),"workspace_id":workspace,
        "profile":{"model":run["resources"]["model"],"reasoning_effort":run["resources"]["reasoning_effort"],"permission_mode":"autonomous"},
        "initial_message":prompt});
    Ok(
        json!({"schema":"mathesis.cma-content.v1","kind":OPERATION,"key":key,
        "execution_backend":backend,"identity":{"run":run["key"],"stage":stage,"input":input,
        "proposal_digest":packet["proposal_digest"]},"phase":"intent","cma_origin":origin,
        "idempotency_key":format!("mathesis:paper-preparation:{key}"),"request":request,
        "request_serialized":legacy_json(&request,false,true)}),
    )
}

fn local_codex_environment(command: &mut Command) {
    // The host also owns publication/ledger credentials. The source reader may
    // inherit only its runtime and model-client identity, never host authority.
    command.env_clear();
    for name in [
        "HOME",
        "CODEX_HOME",
        "PATH",
        "USER",
        "LOGNAME",
        "LANG",
        "LANGUAGE",
        "LC_ALL",
        "LC_CTYPE",
        "TMPDIR",
        "TMP",
        "TEMP",
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "OPENAI_BASE_URL",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
}

/// Blocking one-process adapter. Its started checkpoint precedes spawn. A crash
/// never justifies another paid producer: completed bytes recover; absence is
/// an explicit uncertain state. Both adapters consume the same saved request.
fn local_codex(
    state: &mut Value,
    store: &mut dyn Checkpoints,
    work: &Path,
    deadline: u64,
) -> Result<()> {
    let directory = work.join(s(&state["key"]));
    fs::create_dir_all(&directory)?;
    let output = directory.join("response.json");
    if state["local_started"] == true {
        let events = directory.join("events.jsonl");
        let completed = fs::read_to_string(events).ok().is_some_and(|log| {
            log.lines().any(|line| {
                serde_json::from_str::<Value>(line)
                    .ok()
                    .is_some_and(|v| v["type"] == "turn.completed")
            })
        });
        let pid = state["local_pid"]
            .as_u64()
            .filter(|pid| *pid > 0 && *pid < i32::MAX as u64);
        let alive = pid.is_some_and(|pid| unsafe { libc::kill(pid as i32, 0) == 0 });
        if output.is_file()
            && (state["local_exit_success"] == true
                || (completed && !alive && state["local_exit_code"].is_null()))
        {
            state["phase"] = json!("sources_ready");
            return store.save(state);
        }
        return Err(Error::Uncertain("local Codex started without a completed response; retain logs and original operation; no automatic replay".into()));
    }
    ensure(
        state["phase"] == "intent",
        "local operation is not a fresh intent",
    )?;
    let request = &state["request"];
    let prompt = s(&request["initial_message"]).to_owned();
    let model = s(&request["profile"]["model"]).to_owned();
    let effort = s(&request["profile"]["reasoning_effort"]).to_owned();
    state["local_started"] = json!(true);
    state["phase"] = json!("authoring");
    state["local_output"] = json!(output);
    store.save(state)?;
    let log = fs::File::create(directory.join("events.jsonl"))?;
    let errors = fs::File::create(directory.join("stderr.log"))?;
    let mut command = Command::new("codex");
    local_codex_environment(&mut command);
    command
        .args([
            "exec",
            "--ignore-rules",
            "--ephemeral",
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "--model",
            &model,
            "-c",
            &format!("model_reasoning_effort=\"{effort}\""),
            "--json",
            "--output-last-message",
        ])
        .arg(&output)
        .arg("-")
        .current_dir(&directory)
        .stdin(Stdio::piped())
        .stdout(log)
        .stderr(errors);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    let completed = (|| -> Result<()> {
        state["local_pid"] = json!(child.id());
        store.save(state)?;
        child.stdin.take().unwrap().write_all(prompt.as_bytes())?;
        let status = child.wait_timeout(Duration::from_secs(deadline))?;
        let Some(status) = status else {
            return Err(Error::Uncertain(
                "bounded Codex deadline; retain original operation and logs".into(),
            ));
        };
        state["local_exit_code"] = json!(status.code());
        if !status.success() {
            store.save(state)?;
            return Err(Error::Uncertain(
                "local Codex failed; inspect original stderr/events before repair".into(),
            ));
        }
        Ok(())
    })();
    if completed.is_err() && child.try_wait()?.is_none() {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.kill();
        child.wait()?;
    }
    completed?;
    state["local_exit_success"] = json!(true);
    state["phase"] = json!("sources_ready");
    store.save(state)
}

fn output_path(op: &Value, stage: &str) -> String {
    format!("paper-sources/{}/{stage}.json", s(&op["key"]))
}
fn local_receipt(op: &mut Value, store: &mut dyn Checkpoints, work: &Path) -> Result<()> {
    if !op["local_receipt"].is_null() {
        return Ok(());
    }
    let key = s(&op["key"]).to_owned();
    let directory = work.join(&key);
    let events_path = format!("paper-sources/{key}/events.jsonl");
    let errors_path = format!("paper-sources/{key}/stderr.log");
    let events = match store.bytes(&events_path)? {
        Some(bytes) => bytes,
        None => read_cap(&directory.join("events.jsonl"), 8 * 1024 * 1024)?,
    };
    let errors = match store.bytes(&errors_path)? {
        Some(bytes) => bytes,
        None => read_cap(&directory.join("stderr.log"), 256 * 1024)?,
    };
    let mut thread = None;
    let mut completed = false;
    for line in events
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
    {
        let row: Value = serde_json::from_slice(line)?;
        if row["type"] == "thread.started" {
            thread = row["thread_id"].as_str().map(str::to_owned);
        }
        if row["type"] == "turn.completed" {
            completed = true;
        }
    }
    ensure(
        completed && thread.is_some(),
        "local producer lacks an original completed thread receipt",
    )?;
    let receipt = json!({"thread_id":thread,"events_sha256":sha(&events),"stderr_sha256":sha(&errors),
        "model_requested":op["request"]["profile"]["model"],"reasoning_effort_requested":op["request"]["profile"]["reasoning_effort"],
        "scope":"original provider output; not Lean validation, owner admission or credit"});
    store.preserve(op, &events_path, &events)?;
    store.preserve(op, &errors_path, &errors)?;
    op["local_receipt"] = receipt;
    store.save(op)
}
fn terminal_receipt(op: &Value, store: &mut dyn Checkpoints) -> Result<()> {
    if op["execution_backend"] == "cma" {
        provider::identifier(s(&op["lifecycle_id"]))?;
        provider::identifier(s(&op["agent_id"]))?;
        provider::artifact_prefix(op)?;
        return Ok(());
    }
    let key = s(&op["key"]);
    let events = store
        .bytes(&format!("paper-sources/{key}/events.jsonl"))?
        .ok_or_else(|| Error::Dependency("original completed local events missing".into()))?;
    let errors = store
        .bytes(&format!("paper-sources/{key}/stderr.log"))?
        .ok_or_else(|| Error::Dependency("original local stderr missing".into()))?;
    let mut thread = None;
    let mut completed = false;
    for line in events
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let row: Value = serde_json::from_slice(line)?;
        if row["type"] == "thread.started" {
            thread = row["thread_id"].as_str().map(str::to_owned);
        }
        completed |= row["type"] == "turn.completed";
    }
    let receipt = &op["local_receipt"];
    ensure(
        events.len() <= 8 * 1024 * 1024
            && errors.len() <= 256 * 1024
            && op["local_started"] == true
            && (op["local_exit_code"].is_null() || op["local_exit_code"] == 0)
            && completed
            && thread.is_some()
            && receipt["thread_id"].as_str() == thread.as_deref()
            && receipt["events_sha256"] == sha(&events)
            && receipt["stderr_sha256"] == sha(&errors)
            && receipt["model_requested"] == op["request"]["profile"]["model"]
            && receipt["reasoning_effort_requested"]
                == op["request"]["profile"]["reasoning_effort"],
        "original local completion receipt differs or is uncertain; retain its original operation",
    )
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
fn stage_output(
    run: &Value,
    stage: &str,
    backend: &str,
    workspace: &str,
    provider: &mut Option<&mut dyn Provider>,
    store: &mut dyn Checkpoints,
    work: &Path,
    capacity: Option<u64>,
) -> Result<Option<Vec<u8>>> {
    let key = operation_key(run, stage);
    let execution = Execution {
        backend,
        workspace,
        work,
        capacity,
        lanes: None,
    };
    stage_output_with(
        &key,
        stage,
        &run["resources"],
        provider,
        store,
        &execution,
        |origin| operation(run, stage, backend, workspace, origin),
    )
}

/// Compare the frozen request inputs without mistaking checkpoint object order
/// for a new prompt. The saved request remains the sole provider wire source.
fn same_paper_request(saved: &Value, expected: &Value) -> Result<bool> {
    if saved == expected {
        return Ok(true);
    }
    let (Some(saved_prompt), Some(expected_prompt)) = (
        saved["initial_message"].as_str(),
        expected["initial_message"].as_str(),
    ) else {
        return Ok(false);
    };
    let mut fields = saved.clone();
    fields["initial_message"] = expected["initial_message"].clone();
    if fields != *expected {
        return Ok(false);
    }

    // Checkpoints sort Value objects, while typed structs regain declaration
    // order. Only the host-generated JSON packet may differ in object order;
    // instructions, JSON strings (including original output bytes), arrays and
    // every other request field must still match. Never rewrite the admitted
    // request or its original wire representation to perform this comparison.
    fn packet(prompt: &str) -> Result<(&str, Value, &str)> {
        let (prefix, tail) = prompt
            .rsplit_once("\n\nComplete host packet:\n")
            .ok_or_else(|| Error::Invalid("missing paper host packet".into()))?;
        let mut stream = serde_json::Deserializer::from_str(tail).into_iter::<Value>();
        let value = stream
            .next()
            .transpose()?
            .ok_or_else(|| Error::Invalid("missing paper host packet JSON".into()))?;
        let end = stream.byte_offset();
        // Both owned builders emit compact JSON. Requiring its exact generated
        // spelling rejects duplicate keys and other ambiguous/non-generated
        // packets before comparing values; outer request wire formatting stays
        // governed by provider::request_bytes and is retained verbatim.
        ensure(
            value.is_object() && serde_json::to_string(&value)? == tail[..end],
            "paper host packet differs from unambiguous generated JSON",
        )?;
        Ok((prefix, value, &tail[end..]))
    }
    Ok(packet(saved_prompt)? == packet(expected_prompt)?)
}

/// One provider lifecycle for per-target and whole-paper intents. Intent
/// construction is the only varying part; recovery, capacity, original bytes,
/// receipts and cleanup stay here.
fn stage_output_with(
    key: &str,
    stage: &str,
    resources: &Value,
    provider: &mut Option<&mut dyn Provider>,
    store: &mut dyn Checkpoints,
    execution: &Execution<'_>,
    intent: impl FnOnce(&str) -> Result<Value>,
) -> Result<Option<Vec<u8>>> {
    let Execution {
        backend,
        work,
        capacity,
        ..
    } = *execution;
    let saved = store.get(key)?;
    let origin = saved.as_ref().map(provider::origin).unwrap_or_else(|| {
        provider
            .as_ref()
            .map(|p| p.new_operation_origin())
            .unwrap_or(provider::ORIGIN)
    });
    let expected = intent(origin)?;
    let mut op = if let Some(saved) = saved {
        saved
    } else {
        if let Some(capacity) = capacity {
            if !store.admit(&expected, capacity)? {
                return Ok(None);
            }
        } else {
            store.create(&expected)?;
        }
        expected.clone()
    };
    ensure(
        op["schema"] == expected["schema"]
            && op["kind"] == OPERATION
            && op["key"] == key
            && op["key"] == expected["key"]
            && op["execution_backend"] == expected["execution_backend"]
            && op["identity"] == expected["identity"]
            && same_paper_request(&op["request"], &expected["request"])?
            && op["idempotency_key"] == expected["idempotency_key"],
        "saved paper operation request/identity/backend differs; do not replace it",
    )?;
    provider::request_bytes(&op)?;
    let path = output_path(&op, stage);
    if let Some(bytes) = store.bytes(&path)? {
        ensure(
            op["output_sha256"] == sha(&bytes),
            "saved provider output digest differs",
        )?;
        if backend == "local-codex" && op["local_started"] == true {
            local_receipt(&mut op, store, work)?;
        }
        if let Some(provider) = provider.as_mut() {
            let _ = provider::cleanup(&mut **provider, &mut op, &mut |s| store.save(s));
        }
        return Ok(Some(bytes));
    }
    if op["output_saved"] == true || op["output_sha256"].is_string() {
        return Err(Error::Retryable(
            "original provider output missing from checkpoint storage; recover its exact bytes and receipt, do not reauthor".into(),
        ));
    }
    if matches!(s(&op["phase"]), "intent" | "provisioning" | "authoring") {
        if backend == "local-codex" {
            local_codex(
                &mut op,
                store,
                work,
                resources["deadline_seconds"].as_u64().unwrap_or(900),
            )?;
        } else {
            let provider = &mut **provider
                .as_mut()
                .ok_or_else(|| Error::Dependency("CMA adapter unavailable".into()))?;
            if let Some((config, workspaces)) = execution.lanes {
                crate::hosted::reconcile_provider(
                    provider,
                    &mut op,
                    &mut |s| store.save(s),
                    config,
                    workspaces,
                )?;
            } else {
                provider::reconcile(provider, &mut op, &mut |s| store.save(s), None)?;
            }
        }
    }
    if op["phase"] == "needs_attention" {
        return Err(Error::Uncertain(
            "original provider operation needs attention; do not replay".into(),
        ));
    }
    if op["phase"] != "sources_ready" {
        return Ok(None);
    }
    let bytes = if backend == "local-codex" {
        let path = work.join(s(&op["key"])).join("response.json");
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(resources["output_bytes"].as_u64().unwrap_or(CAP as u64) + 1)
            .read_to_end(&mut bytes)?;
        bytes
    } else {
        provider.as_mut().unwrap().file(
            &op,
            &format!("{}{stage}.json", provider::artifact_prefix(&op)?),
        )?
    };
    ensure(
        bytes.len() as u64 <= resources["output_bytes"].as_u64().unwrap_or(CAP as u64),
        "provider paper output exceeds bound",
    )?;
    // Save original bytes BEFORE parsing/validation, including malformed output.
    op["output_sha256"] = json!(sha(&bytes));
    op["output_digest"] = op["output_sha256"].clone();
    op["output_saved"] = json!(true);
    op["phase"] = json!("awaiting_review");
    if backend == "local-codex" {
        op["cleanup_complete"] = json!(true);
    }
    store.preserve(&op, &path, &bytes)?;
    if backend == "local-codex" {
        local_receipt(&mut op, store, work)?;
    }
    if let Some(provider) = provider {
        let _ = provider::cleanup(&mut **provider, &mut op, &mut |s| store.save(s));
    }
    Ok(Some(bytes))
}

fn finalize_proposal(run: &Value, bytes: &[u8]) -> Result<Value> {
    let mut proposal: Value = serde_json::from_slice(bytes)?;
    let input = &run["identity"]["intake"];
    ensure(
        proposal["producer_operation"] == operation_key(run, "proposal")
            && proposal["source"] == input["source"]
            && proposal["source_digest"] == input["source"]["sha256"]
            && proposal["repository"] == input["repository"]
            && proposal["target_id"] == input["target_id"]
            && proposal["kind"] == input["kind"]
            && proposal["environment"] == *environment(run),
        "producer changed exact source/input/environment identity",
    )?;
    let lean = proposal["target"]["lean"]
        .as_str()
        .ok_or_else(|| Error::Invalid("missing Lean bytes".into()))?;
    let digest = sha(lean.as_bytes());
    for pointer in ["/target/target_digest", "/review_scope/target_digest"] {
        let value = proposal
            .pointer_mut(pointer)
            .ok_or_else(|| Error::Invalid("missing target identity".into()))?;
        if value.as_str() == Some("HOST_SHA256") {
            *value = json!(digest);
        }
        ensure(
            value.as_str() == Some(digest.as_str()),
            "producer target digest differs",
        )?;
    }
    whole::selected_conclusion(run, &proposal)?;
    Ok(proposal)
}

pub fn outcome(run: &Value) -> Result<Outcome> {
    let mut evidence = json!({"producer_operation":operation_key(run,"proposal"),"auditor_operation":operation_key(run,"audit"),
        "validation":run["validation"],"maintenance":run["maintenance"],"publication":run["publication"],
        "operations":run["operations"],"publication_receipts":run["publication_receipts"],"readback":run["readback"],"last_error":run["last_error"]});
    if run["revision"].is_object() {
        evidence["revision_parent"] = run["revision"]["parent_key"].clone();
        evidence["revision_activated"] = run["revision_activated"].clone();
    }
    if run["preparation_revision"].is_object() {
        evidence["preparation_revision"] = run["preparation_revision"].clone();
    }
    Ok(Outcome {
        schema: KIND.into(),
        key: s(&run["key"]).into(),
        state: serde_json::from_value(run["phase"].clone())?,
        repair: s(&run["repair"]).into(),
        evidence,
        proof_credit: false,
    })
}

fn phase(run: &mut Value, phase: Phase, repair: &str) -> Result<()> {
    run["phase"] = serde_json::to_value(phase)?;
    run["repair"] = json!(repair);
    Ok(())
}

pub struct Execution<'a> {
    pub backend: &'a str,
    pub workspace: &'a str,
    pub work: &'a Path,
    pub capacity: Option<u64>,
    pub lanes: Option<(&'a Value, &'a BTreeMap<String, String>)>,
}

/// Retry only the original saved CMA cleanup. A successful asynchronous stop
/// or delete may still be pending; retain its handles and shared capacity until
/// the existing provider lifecycle actually observes completion.
fn recover_saved_cleanup(
    op: &mut Value,
    store: &mut dyn Checkpoints,
    provider: &mut Option<&mut dyn Provider>,
) -> Result<bool> {
    if op["kind"] != OPERATION
        || op["execution_backend"] != "cma"
        || op["output_saved"] != true
        || op["cleanup_complete"] == true
    {
        return Ok(false);
    }
    if let Some(provider) = provider.as_mut() {
        if let Err(error) = provider::cleanup(&mut **provider, op, &mut |state| store.save(state)) {
            op["cleanup_error"] = json!({"message":error.to_string(),"at":now()});
            store.save(op)?;
        }
    }
    Ok(op["cleanup_complete"] != true)
}

fn validate_preparation(run: &Value) -> Result<Value> {
    if independent(run) {
        ensure(
            run["identity"]["source_preparation"]["profile_sha256"]
                == sha(&packed(&run["preparation_profile"]))
                && run["registry"].is_null(),
            "source-first candidate profile differs",
        )?;
        return preparation(
            "paper-validate-independent",
            json!({"repository":run["identity"]["intake"]["repository"],"profile":run["preparation_profile"],"target_id":run["identity"]["intake"]["target_id"],"proposal":run["proposal"],"audit":run["audit"],"source":run["source_bytes"]}),
        );
    }
    let mut validation = preparation(
        "paper-validate",
        json!({"registry":run["registry"], "target_id":run["identity"]["intake"]["target_id"],
            "proposal":run["proposal"],"audit":run["audit"],"source":run["source_bytes"]}),
    )?;
    if run["identity"]["intake"]["primary"] == true {
        ensure(run["registry"]["primary"].is_null(), "paper already designates a primary theorem; changing it requires separate owner maintenance")?;
        validation["registry"]["primary"] = run["identity"]["intake"]["target_id"].clone();
    }
    Ok(validation)
}

pub fn advance(
    run: &mut Value,
    store: &mut dyn Checkpoints,
    mut provider: Option<&mut dyn Provider>,
    execution: &Execution<'_>,
) -> Result<Outcome> {
    revision::gate(run, store)?;
    if run["revision"].is_object() {
        ensure(
            run["execution_backend"] == execution.backend
                && run["execution_workspace"] == execution.workspace,
            "resume target correction with the original backend/workspace",
        )?;
    }
    if run["preparation_revision"].is_object() {
        return outcome(run);
    }
    let mut operations = Vec::new();
    for stage in ["proposal", "audit"] {
        if let Some(mut op) = store.get(&operation_key(run, stage))? {
            recover_saved_cleanup(&mut op, store, &mut provider)?;
            operations.push(json!({"stage":stage,"key":op["key"],"phase":op["phase"],"output_sha256":op["output_sha256"],
                "local_receipt":op["local_receipt"],"cleanup_complete":op["cleanup_complete"],"cleanup_error":op["cleanup_error"]}));
        }
    }
    if !operations.is_empty() {
        run["operations"] = json!(operations);
        store.save(run)?;
    }
    if matches!(
        s(&run["phase"]),
        "prepared"
            | "awaiting_owner_admission"
            | "awaiting_elaboration"
            | "awaiting_discovery"
            | "published"
            | "requires_source_revision"
    ) {
        return outcome(run);
    }
    let result = (|| -> Result<()> {
        if !run["proposal"].is_null() {
            // A retained V2 proposal may predate this deployment. Check its
            // selected source bytes before scheduling the separate auditor.
            whole::selected_conclusion(run, &run["proposal"])?;
        }
        if run["proposal"].is_null() {
            let bytes = stage_output_with(
                &operation_key(run, "proposal"),
                "proposal",
                &run["resources"],
                &mut provider,
                store,
                execution,
                |origin| {
                    operation(
                        run,
                        "proposal",
                        execution.backend,
                        execution.workspace,
                        origin,
                    )
                },
            )?;
            let Some(bytes) = bytes else {
                return Ok(());
            };
            run["proposal"] = finalize_proposal(run, &bytes)?;
            run["producer_raw_sha256"] = json!(sha(&bytes));
            run["proposal_sha256"] = json!(sha(&packed(&run["proposal"])));
            phase(
                run,
                Phase::AwaitingAudit,
                "Run the separate original source auditor; no elaboration/admission has occurred.",
            )?;
            store.preserve(
                run,
                &format!(
                    "paper-sources/{}/finalized-proposal.json",
                    operation_key(run, "proposal")
                ),
                &packed(&run["proposal"]),
            )?;
        }
        if run["audit"].is_null() {
            let bytes = stage_output_with(
                &operation_key(run, "audit"),
                "audit",
                &run["resources"],
                &mut provider,
                store,
                execution,
                |origin| operation(run, "audit", execution.backend, execution.workspace, origin),
            )?;
            let Some(bytes) = bytes else {
                return Ok(());
            };
            let audit: Value = serde_json::from_slice(&bytes)?;
            ensure(
                audit["reviewer_operation"] == operation_key(run, "audit"),
                "audit operation identity differs",
            )?;
            run["audit_sha256"] = json!(sha(&bytes));
            run["audit"] = audit;
            store.save(run)?;
        }
        let validation = validate_preparation(run)?;
        run["validation"] = validation["validation"].clone();
        run["candidate_registry"] = validation["registry"].clone();
        if run["audit"]["disposition"] == "revise" {
            phase(run,Phase::RequiresSourceRevision,"Inspect the original independent clause audit and omitted_source_clauses. Prepare an explicitly revised intake/target; do not retry the original operation or open proof intake.")?;
        } else if independent(run) {
            ensure(
                validation["state"] == "prepared"
                    && validation["admitted"] == false
                    && validation["proof_credit"] == false
                    && validation["registry"].is_null(),
                "independent validation cannot carry admission or proof credit",
            )?;
            phase(run,Phase::Prepared,"Candidate proposition and original independent source audit are prepared; later owner admission and pinned elaboration are separate operations.")?;
        } else {
            phase(run,Phase::AwaitingOwnerAdmission,"Review the complete source/proposal/audit in the protected paper maintenance PR. Its existing pinned closed-Prop CI and authenticated owner merge are required; no public readiness or proof credit yet.")?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let uncertain = matches!(
            error,
            Error::Uncertain(_)
                | Error::Retryable(_)
                | Error::Http {
                    status: 404 | 408 | 429 | 500 | 502 | 503 | 504,
                    ..
                }
        );
        phase(run,if uncertain {Phase::ProviderUncertain} else {Phase::NeedsRepair},
            "Inspect the retained original request/output/logs. Resume original handles after repair; never replace unknown jobs or infer source admission from a model/compile result.")?;
        run["last_error"] = json!({"message":error.to_string(),"at":now(),"uncertain":uncertain});
    }
    let mut operations = Vec::new();
    for stage in ["proposal", "audit"] {
        if let Some(op) = store.get(&operation_key(run, stage))? {
            operations.push(json!({"stage":stage,"key":op["key"],"phase":op["phase"],"output_sha256":op["output_sha256"],
                "local_receipt":op["local_receipt"],"cleanup_complete":op["cleanup_complete"],"cleanup_error":op["cleanup_error"]}));
        }
    }
    run["operations"] = json!(operations);
    store.save(run)?;
    outcome(run)
}

/// Emit a concrete reviewable owner-maintenance bundle, preserving exact audit
/// bytes from the provider. Ready exists only in the protected PR candidate.
pub fn bundle(
    run: &Value,
    owner_pr: Option<u64>,
    audit_bytes: &[u8],
) -> Result<BTreeMap<String, Vec<u8>>> {
    ensure(
        !independent(run),
        "source-first preparation has no owner registry candidate",
    )?;
    ensure(
        run["revision"].is_null() || run["revision_activated"] == true,
        "target correction awaits explicit activation",
    )?;
    ensure(
        run["audit"]["disposition"] == "supported"
            && run["validation"]["state"] == "awaiting_pinned_elaboration_and_owner_review",
        "unsupported or unaudited candidate cannot enter owner maintenance",
    )?;
    ensure(
        sha(audit_bytes) == run["audit_sha256"],
        "original audit bytes differ",
    )?;
    let id = s(&run["identity"]["intake"]["target_id"]);
    let mut registry = run["candidate_registry"].clone();
    let proposal = packed(&run["proposal"]);
    ensure(
        run["proposal_sha256"] == sha(&proposal),
        "finalized original proposal bytes differ",
    )?;
    if let Some(number) = owner_pr.filter(|n| *n > 0) {
        registry["targets"][id]["review"]["evidence"] = json!({"proposal_sha256":sha(&proposal),"audit_sha256":sha(audit_bytes),"owner_pull_request":number});
    } else {
        registry["targets"][id]["state"] = json!("preparing");
    }
    Ok(BTreeMap::from([
        ("lean/targets.json".into(), packed(&registry)),
        (
            format!("lean/targets/{id}/Target.lean"),
            s(&run["proposal"]["target"]["lean"]).as_bytes().to_vec(),
        ),
        (format!("lean/preparation/{id}/proposal.json"), proposal),
        (
            format!("lean/preparation/{id}/audit.json"),
            audit_bytes.to_vec(),
        ),
    ]))
}

pub fn stage_bundle(run: &Value, store: &mut dyn Checkpoints, destination: &Path) -> Result<()> {
    revision::gate(run, store)?;
    let op = json!({"key":operation_key(run,"audit")});
    let audit = store
        .bytes(&output_path(&op, "audit"))?
        .ok_or_else(|| Error::Retryable("original audit not available".into()))?;
    for (name, bytes) in bundle(run, None, &audit)? {
        atomic(&destination.join(name), &bytes)?;
    }
    Ok(())
}

pub fn propose(run: &mut Value, api: &mut dyn Api, audit: &[u8]) -> Result<Outcome> {
    match maintenance::propose(api, run, audit) {
        Ok(maintenance) => run["maintenance"] = maintenance,
        Err(error) => {
            phase(run,Phase::NeedsRepair,"Inspect/recover the original content-addressed owner branch and PR. Retain all original packets; rerunning this entry resumes that same maintenance operation and does not reauthor.")?;
            run["last_error"] =
                json!({"message":error.to_string(),"stage":"owner_maintenance","at":now()});
            return outcome(run);
        }
    }
    if run["maintenance"]["state"] == "closed_unmerged" {
        phase(run,Phase::NeedsRepair,"The original owner PR was closed without merging. Read its review; do not silently reopen or replay authoring.")?;
    }
    outcome(run)
}

pub fn original_audit(run: &Value, store: &mut dyn Checkpoints) -> Result<Vec<u8>> {
    revision::gate(run, store)?;
    let op = json!({"key":operation_key(run,"audit")});
    store
        .bytes(&output_path(&op, "audit"))?
        .ok_or_else(|| Error::Retryable("original audit not readable".into()))
}

/// This consumes the existing catalog publisher's authenticated discovery,
/// source archive check, owner merge and actual elaboration-release validation.
/// It cannot manufacture a display row from a model or local elaboration file.
pub fn observe_feed(run: &mut Value, feed: &Value) -> Result<()> {
    ensure(
        !independent(run),
        "source-first preparation is independent of discovery and owner admission",
    )?;
    let feed = crate::paper_targets::feed::Feed::new(feed)?;
    let input = &run["identity"]["intake"];
    let identity = format!("{}/{}", s(&input["repository"]), s(&input["target_id"]));
    let Some(row) = feed.target(&identity)? else {
        run["publication"] = Value::Null;
        phase(run,Phase::AwaitingDiscovery,"Enroll/publish this exact paper archive edition through the existing catalog mapping/API. Inspect paper-targets-index pending diagnostics; no new API or queue is required.")?;
        return Ok(());
    };
    if !(row["source_blob_sha256"] == input["source"]["sha256"]
        && row["target_sha256"] == run["proposal"]["target"]["target_digest"]
        && row["environment"] == run["registry"]["environment"])
    {
        phase(run,Phase::StaleSource,"Published source/target/environment differs from this immutable preparation. Preserve the original packets and receipts; repair the owning source/admission binding before publishing this run.")?;
        return Ok(());
    }
    run["publication"] = row.clone();
    if row["admission"]["owner_admission"].is_null() {
        phase(
            run,
            Phase::AwaitingOwnerAdmission,
            "Recover authenticated protected owner admission of the exact original packets.",
        )?;
    } else if row["elaboration"].is_null() && matches!(s(&row["state"]), "preparing" | "ready") {
        phase(run,Phase::AwaitingElaboration,"Run/recover the existing pinned paper-proof maintenance CI and its original paper-elaboration release; compilation/model output alone cannot open the target.")?;
    } else {
        ensure(
            matches!(
                s(&row["state"]),
                "ready" | "verified" | "disproved" | "source_conflict"
            ),
            "unsupported paper readiness",
        )?;
        phase(run,Phase::AwaitingDiscovery,"Publish through the existing sealed catalog publisher, then require exact public feed and API readback.")?;
    }
    Ok(())
}

pub fn readback(run: &mut Value, http: &dyn crate::doi::Fetch) -> Result<()> {
    let feed: Value = serde_json::from_slice(&http.fetch(
        &format!("{}/{}", crate::github::SITE, crate::paper_targets::FEED),
        crate::paper_targets::feed::MAX_BYTES,
    )?)?;
    observe_feed(run, &feed)?;
    if run["phase"] != "awaiting_discovery"
        || run["publication"].is_null()
        || run["publication"]["state"] == "preparing"
    {
        return Ok(());
    }
    run["readback"] = public_target_api_readback(&run["publication"], http)?;
    phase(run,Phase::Published,"The target is discoverable. Contributors use paper-prepare or their own editor/AI and submit proof-only PRs; existing trusted proof CI, receipt, auto-merge and eligible-credit policy remain authoritative.")
}

fn public_target_readback(row: &Value, http: &dyn crate::doi::Fetch) -> Result<Value> {
    let feed: Value = serde_json::from_slice(&http.fetch(
        &format!("{}/{}", crate::github::SITE, crate::paper_targets::FEED),
        crate::paper_targets::feed::MAX_BYTES,
    )?)?;
    let live = crate::paper_targets::feed::Feed::new(&feed)?
        .target(s(&row["identity"]))?
        .ok_or_else(|| Error::Retryable("target awaits ordinary public feed readback".into()))?;
    ensure(
        live == *row,
        "public target feed differs from sealed discovery",
    )?;
    public_target_api_readback(row, http)
}

const PAPER_POOL_READBACK_LIMIT: usize = 64 * 1024 * 1024;

// The public pool also serves shared-request histories and proof artifacts.
// Read only the fields that bind the imported paper target to its sealed row.
#[derive(Default, Deserialize)]
#[serde(default)]
struct PaperPoolReadback {
    revision: Value,
    paper_targets: Vec<PaperPoolTarget>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PaperPoolTarget {
    identity: Value,
    source_blob_sha256: Value,
    source_sha256: Value,
    target_sha256: Value,
    registry_revision: Value,
    registry_sha256: Value,
    harness_revision: Value,
    environment: Value,
    state: Value,
}

fn public_target_api_readback(row: &Value, http: &dyn crate::doi::Fetch) -> Result<Value> {
    let bytes = http.fetch(
        &format!("{}/api/v1/formalization-requests", crate::github::APP),
        PAPER_POOL_READBACK_LIMIT,
    )?;
    ensure(
        bytes.len() <= PAPER_POOL_READBACK_LIMIT,
        "public API paper pool exceeds readback limit",
    )?;
    let snapshot: PaperPoolReadback = serde_json::from_slice(&bytes)?;
    let mut rows = snapshot
        .paper_targets
        .iter()
        .filter(|r| r.identity == row["identity"]);
    let absent = || {
        Error::Invalid("public API target absent/duplicated; await existing feed importer".into())
    };
    let live = rows.next().ok_or_else(absent)?;
    ensure(
        rows.next().is_none(),
        "public API target absent/duplicated; await existing feed importer",
    )?;
    for (field, value) in [
        ("source_blob_sha256", &live.source_blob_sha256),
        ("source_sha256", &live.source_sha256),
        ("target_sha256", &live.target_sha256),
        ("registry_revision", &live.registry_revision),
        ("registry_sha256", &live.registry_sha256),
        ("harness_revision", &live.harness_revision),
        ("environment", &live.environment),
        ("state", &live.state),
    ] {
        ensure(
            *value == row[field],
            format!("public API {field} differs from validated publication"),
        )?;
    }
    Ok(
        json!({"observed_at":now(),"snapshot_revision":snapshot.revision,"identity":row["identity"],"registry_revision":row["registry_revision"]}),
    )
}

/// Observe already published evidence through the existing fixed public feed
/// and API. No provider, publisher, owner mutation or new proof/credit authority.
pub fn observe_publication(
    run: &mut Value,
    store: &mut dyn Checkpoints,
    public: &dyn crate::doi::Fetch,
) -> Result<Outcome> {
    revision::gate(run, store)?;
    ensure(
        run["kind"] == KIND
            && run["schema"] == KIND
            && matches!(
                s(&run["phase"]),
                "awaiting_owner_admission"
                    | "awaiting_elaboration"
                    | "awaiting_discovery"
                    | "published"
                    | "stale_source"
            )
            && run["audit"]["disposition"] == "supported"
            && run["validation"]["state"] == "awaiting_pinned_elaboration_and_owner_review",
        "public observation requires an original supported per-target preparation",
    )?;
    ensure(
        store.get(s(&run["key"]))?.as_ref() == Some(run),
        "original target checkpoint changed; reread it before observation",
    )?;
    // Reuse exact retained audit/proposal validation at the existing boundary.
    let audit = original_audit(run, store)?;
    bundle(run, None, &audit)?;
    let mut observed = run.clone();
    observed["readback"] = Value::Null;
    phase(
        &mut observed,
        Phase::AwaitingDiscovery,
        "Read the existing public catalog feed and API before advancing this original target.",
    )?;
    match readback(&mut observed, public) {
        Ok(()) => {
            observed.as_object_mut().unwrap().remove("last_error");
        }
        Err(error) => {
            observed["last_error"] =
                json!({"stage":"public_observation","message":error.to_string(),"at":now()});
        }
    }
    // Ledger's original-value fence and Rehearsal's exclusive lock preserve a
    // concurrent update. Failed/mismatched reads cannot retain Published.
    store.save(&observed)?;
    *run = observed;
    outcome(run)
}
