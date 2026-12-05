//! Statement-only Lean elaboration of prepared targets with the pinned proof
//! harness. A passed check means the exact `Target.lean` elaborates as a closed
//! `Prop` in the pinned environment. It is never a proof, owner admission,
//! receipt or credit. Results live in the private ledger under
//! `prepared-checks/`, outside `jobs/`, so they never occupy provider capacity.
use super::*;
use std::process::{Command, Stdio};
use std::time::Duration;
use wait_timeout::ChildExt;

pub const SCHEMA: &str = "mathesis.prepared-lean-check.v1";
pub const CHECKER: &str = "mathesis.target-elaboration.v1";
const ENVIRONMENT_FILES: [&str; 3] = ["lean-toolchain", "lakefile.toml", "lake-manifest.json"];
const LOG_BYTES: usize = 16 * 1024;
/// The harness bounds each Lean process at 300 seconds; it runs two.
const DEADLINE: Duration = Duration::from_secs(900);

/// One record per exact target text and pinned environment.
pub fn key(target_sha256: &str, environment: &Value) -> String {
    sha(&packed(
        &json!({"schema":SCHEMA,"target_sha256":target_sha256,"environment":environment}),
    ))
}

#[derive(Debug, Clone)]
pub struct Statement {
    pub key: String,
    pub target_sha256: String,
    pub lean: String,
    pub environment: Value,
}

/// Prepared children read from the ledger only: no archive, network or model.
/// A child whose saved evidence no longer validates is reported and skipped.
pub fn statements(store: &mut dyn Checkpoints) -> Result<Vec<Statement>> {
    let mut found = BTreeMap::new();
    let runs: Vec<_> = store
        .jobs()?
        .into_iter()
        .filter(|run| run["kind"] == KIND && run["plan"]["source_preparation"].is_object())
        .collect();
    for run in runs {
        for link in arr(&run["children"]) {
            let statement = (|| -> Result<Option<Statement>> {
                let Some(original) = store.get(s(&link["key"]))? else {
                    return Ok(None);
                };
                let child = super::super::super::revision::effective(original, store)?;
                if child["phase"] != "prepared" {
                    return Ok(None);
                }
                let proposal = child_output(
                    &child,
                    store,
                    s(&run["execution_backend"]),
                    s(&run["execution_workspace"]),
                )?;
                let lean = s(&proposal["target"]["lean"]).to_owned();
                let digest = s(&proposal["target"]["target_digest"]).to_owned();
                ensure(
                    !lean.is_empty() && sha(lean.as_bytes()) == digest,
                    "prepared Lean differs from its target digest",
                )?;
                let environment = environment(&child).clone();
                Ok(Some(Statement {
                    key: key(&digest, &environment),
                    target_sha256: digest,
                    lean,
                    environment,
                }))
            })();
            match statement {
                Ok(Some(statement)) => {
                    found.entry(statement.key.clone()).or_insert(statement);
                }
                Ok(None) => {}
                Err(error) => eprintln!(
                    "prepared statement {} skipped by the Lean check: {error}",
                    s(&link["key"])
                ),
            }
        }
    }
    Ok(found.into_values().collect())
}

/// Public template projection of a saved record. `None` withholds the row:
/// a statement that failed elaboration is not a usable target.
pub fn projection(record: Option<&Value>, target_sha256: &str) -> Option<Value> {
    match record {
        None => Some(json!({"state":"pending"})),
        Some(r)
            if r["state"] == "passed"
                && r["schema"] == SCHEMA
                && r["checker"] == CHECKER
                && r["closed_prop_guard"] == true
                && r["target_sha256"] == target_sha256 =>
        {
            Some(
                json!({"state":"passed","checker":CHECKER,"target_sha256":target_sha256,
                "closed_prop_guard":true,"checked_at":r["checked_at"]}),
            )
        }
        Some(_) => None,
    }
}

pub struct Workspace {
    pub root: PathBuf,
    pub environment: Value,
    pub files: BTreeMap<String, String>,
}

/// The prepared Lean workspace: pinned toolchain, Mathlib manifest and its
/// fetched build. The harness independently rechecks all three files.
pub fn workspace(root: &Path) -> Result<Workspace> {
    let mut files = BTreeMap::new();
    for name in ENVIRONMENT_FILES {
        let bytes = fs::read(root.join(name))
            .map_err(|e| Error::Dependency(format!("prepared Lean workspace lacks {name}: {e}")))?;
        files.insert(name.to_owned(), sha(&bytes));
    }
    let toolchain = fs::read_to_string(root.join("lean-toolchain"))?;
    let manifest: Value = serde_json::from_slice(&fs::read(root.join("lake-manifest.json"))?)?;
    let mathlib = arr(&manifest["packages"])
        .iter()
        .find(|p| p["name"] == "mathlib")
        .map(|p| s(&p["rev"]).to_owned())
        .unwrap_or_default();
    ensure(
        matches(r"^[a-f0-9]{40}$", &mathlib) && !toolchain.trim().is_empty(),
        "prepared Lean workspace must pin a toolchain and a full Mathlib revision",
    )?;
    Ok(Workspace {
        root: root.canonicalize()?,
        environment: json!({"lean_toolchain":toolchain.trim(),"mathlib_revision":mathlib}),
        files,
    })
}

#[derive(Debug)]
pub enum Checked {
    Passed(Value),
    /// The statement itself was refused: format, closed-Prop guard, Lean error
    /// or the per-process deadline.
    Failed(String),
}

fn bounded(mut text: String) -> String {
    if text.len() > LOG_BYTES {
        let mut end = LOG_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// Errors are infrastructure (missing Lean, environment drift, I/O); they are
/// never recorded, so the next run retries the same statement.
pub fn elaborate(statement: &Statement, workspace: &Workspace, harness: &Path) -> Result<Checked> {
    let package = tempfile::tempdir()?;
    let scratch = tempfile::tempdir()?;
    fs::write(package.path().join("target.lean"), &statement.lean)?;
    fs::write(
        package.path().join("environment.json"),
        packed(&statement.environment),
    )?;
    fs::write(
        package.path().join("environment-files.json"),
        packed(&json!(workspace.files)),
    )?;
    let receipt_path = scratch.path().join("receipt.json");
    let log_path = scratch.path().join("harness.log");
    let log = fs::File::create(&log_path)?;
    let mut command = Command::new(harness);
    command
        .arg("elaborate")
        .arg(package.path())
        .arg(&workspace.root)
        .arg(&receipt_path)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    for name in ["HOME", "PATH", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let mut child = command.spawn()?;
    let status = match child.wait_timeout(DEADLINE)? {
        Some(status) => status,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(Checked::Failed(
                "statement elaboration exceeded its deadline".into(),
            ));
        }
    };
    let output = fs::read_to_string(&log_path).unwrap_or_default();
    if !status.success() {
        let infrastructure = [
            "environment mismatch",
            "differs from the admitted environment",
            "missing dependency lock identity",
            "missing Lean installation",
            "No such file or directory",
            "os error",
        ];
        if output.contains("failed elaboration:")
            || output.contains("deadline exceeded")
            || !infrastructure.iter().any(|marker| output.contains(marker))
        {
            return Ok(Checked::Failed(bounded(output)));
        }
        return Err(Error::Dependency(format!(
            "prepared Lean check infrastructure failed: {}",
            bounded(output)
        )));
    }
    let receipt: Value = serde_json::from_slice(&fs::read(&receipt_path)?)?;
    ensure(
        receipt["schema"] == CHECKER
            && receipt["closed_prop_guard"] == true
            && receipt["targets"]["target"] == statement.target_sha256
            && receipt["targets"].as_object().is_some_and(|t| t.len() == 1)
            && receipt["environment"] == statement.environment
            && receipt["environment_files"] == json!(workspace.files),
        "harness elaboration receipt differs from the checked statement",
    )?;
    Ok(Checked::Passed(receipt))
}

pub struct Lane<'a> {
    pub workspace: &'a Path,
    pub harness: &'a Path,
    pub limit: usize,
    pub parallel: usize,
    pub apply: bool,
    /// Statements from outside the ledger (prepared bank files).
    pub extra: Vec<Statement>,
}

fn record(statement: &Statement, workspace: &Workspace, checked: &Checked) -> Value {
    let mut record = json!({"schema":SCHEMA,"key":statement.key,"checker":CHECKER,
        "target_sha256":statement.target_sha256,"environment":statement.environment,
        "environment_files":workspace.files,
        "scope":"statement elaboration only; no proof, owner admission, receipt or credit"});
    match checked {
        Checked::Passed(receipt) => {
            record["state"] = json!("passed");
            record["closed_prop_guard"] = json!(true);
            record["checked_at"] = receipt["checked_at"].clone();
        }
        Checked::Failed(log) => {
            record["state"] = json!("failed");
            record["checked_at"] = json!(now());
            record["log"] = json!(log);
        }
    }
    record
}

/// Elaborate prepared statements that have no saved record yet. Each record is
/// saved as soon as its batch completes; an interrupted run loses only work in
/// flight and the next run repeats it. `apply=false` saves nothing.
/// A known-good statement elaborated before any saved one. It loads Mathlib
/// into the page cache, so a cold workspace cannot exceed a real statement's
/// deadline and record it as refused; a canary refusal is infrastructure.
pub fn canary(workspace: &Workspace, harness: &Path) -> Result<()> {
    let lean =
        "import Mathlib\ndef wishpool_target_prop : Prop := \u{2200} n : \u{2115}, n + 0 = n\n";
    let target_sha256 = sha(lean.as_bytes());
    let statement = Statement {
        key: key(&target_sha256, &workspace.environment),
        target_sha256,
        lean: lean.into(),
        environment: workspace.environment.clone(),
    };
    match elaborate(&statement, workspace, harness)? {
        Checked::Passed(_) => Ok(()),
        Checked::Failed(log) => Err(Error::Dependency(format!(
            "prepared Lean workspace canary was refused: {log}"
        ))),
    }
}

pub fn run(store: &mut dyn Checkpoints, lane: &Lane<'_>) -> Result<Value> {
    ensure(
        (1..=16).contains(&lane.parallel) && lane.limit <= 500,
        "prepared Lean check parallelism or limit out of bounds",
    )?;
    let workspace = workspace(lane.workspace)?;
    let mut all = statements(store)?;
    for statement in &lane.extra {
        if all.iter().all(|known| known.key != statement.key) {
            all.push(statement.clone());
        }
    }
    let mut recorded = 0;
    let mut unsupported = Vec::new();
    let mut deferred = 0;
    let mut todo = Vec::new();
    for statement in &all {
        if store.prepared_check(&statement.key)?.is_some() {
            recorded += 1;
        } else if statement.environment != workspace.environment {
            unsupported.push(json!({"key":statement.key,"environment":statement.environment}));
        } else if todo.len() >= lane.limit {
            deferred += 1;
        } else {
            todo.push(statement.clone());
        }
    }
    if !todo.is_empty() {
        canary(&workspace, lane.harness)?;
    }
    let mut checked = Vec::new();
    let mut infrastructure = Vec::new();
    for batch in todo.chunks(lane.parallel) {
        let results: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = batch
                .iter()
                .map(|statement| {
                    let workspace = &workspace;
                    scope.spawn(move || elaborate(statement, workspace, lane.harness))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| {
                    handle.join().unwrap_or_else(|_| {
                        Err(Error::Dependency("Lean check worker panicked".into()))
                    })
                })
                .collect()
        });
        for (statement, result) in batch.iter().zip(results) {
            match result {
                Ok(outcome) => {
                    let saved = record(statement, &workspace, &outcome);
                    if lane.apply {
                        store.save_prepared_check(&statement.key, &saved)?;
                    }
                    checked.push(json!({"key":statement.key,"target_sha256":statement.target_sha256,"state":saved["state"]}));
                }
                Err(error) => infrastructure
                    .push(json!({"key":statement.key,"error":bounded(error.to_string())})),
            }
        }
    }
    Ok(
        json!({"schema":"mathesis.prepared-lean-check-run.v1","statements":all.len(),
        "already_recorded":recorded,"checked":checked,"infrastructure_errors":infrastructure,
        "unsupported_environment":unsupported,"deferred":deferred,"applied":lane.apply,
        "scope":"statement elaboration only; no proof, owner admission, receipt or credit"}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_publishes_passed_or_pending_and_withholds_failed() {
        let digest = "a".repeat(64);
        assert_eq!(projection(None, &digest).unwrap()["state"], "pending");
        let passed = json!({"schema":SCHEMA,"state":"passed","checker":CHECKER,
            "closed_prop_guard":true,"target_sha256":digest,"checked_at":"2026-12-04T00:00:00Z"});
        let public = projection(Some(&passed), &digest).unwrap();
        assert_eq!(public.as_object().unwrap().len(), 5);
        assert_eq!(public["checked_at"], "2026-12-04T00:00:00Z");
        assert!(projection(Some(&passed), &"b".repeat(64)).is_none());
        let failed = json!({"schema":SCHEMA,"state":"failed","target_sha256":digest});
        assert!(projection(Some(&failed), &digest).is_none());
    }

    #[test]
    fn key_binds_target_text_and_environment() {
        let env =
            json!({"lean_toolchain":"leanprover/lean4:v4.35.0","mathlib_revision":"0".repeat(40)});
        let other =
            json!({"lean_toolchain":"leanprover/lean4:v4.36.0","mathlib_revision":"0".repeat(40)});
        assert_ne!(key(&"a".repeat(64), &env), key(&"b".repeat(64), &env));
        assert_ne!(key(&"a".repeat(64), &env), key(&"a".repeat(64), &other));
        assert!(matches(r"^[a-f0-9]{64}$", &key(&"a".repeat(64), &env)));
    }

    fn fixture_workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("lean-toolchain"),
            "leanprover/lean4:v4.35.0\n",
        )
        .unwrap();
        fs::write(dir.path().join("lakefile.toml"), "name = \"w\"\n").unwrap();
        fs::write(
            dir.path().join("lake-manifest.json"),
            json!({"packages":[{"name":"mathlib","rev":"1".repeat(40)}]}).to_string(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn workspace_reads_the_pinned_environment() {
        let dir = fixture_workspace();
        let ws = workspace(dir.path()).unwrap();
        assert_eq!(ws.environment["lean_toolchain"], "leanprover/lean4:v4.35.0");
        assert_eq!(ws.environment["mathlib_revision"], "1".repeat(40));
        assert_eq!(ws.files.len(), 3);
        fs::write(dir.path().join("lake-manifest.json"), "{\"packages\":[]}").unwrap();
        assert!(workspace(dir.path()).is_err());
    }

    #[cfg(unix)]
    fn script(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("harness");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn harness_outcomes_are_classified_without_recording_infrastructure() {
        let dir = fixture_workspace();
        let ws = workspace(dir.path()).unwrap();
        let lean = "import Mathlib\ndef wishpool_target_prop : Prop := True\n";
        let statement = Statement {
            key: key(&sha(lean.as_bytes()), &ws.environment),
            target_sha256: sha(lean.as_bytes()),
            lean: lean.into(),
            environment: ws.environment.clone(),
        };
        let bin = tempfile::tempdir().unwrap();
        // A statement-level refusal is a recorded failure.
        let refuse = script(bin.path(), "echo 'mathesis-proof-harness: target.lean failed elaboration: unknown identifier' >&2; exit 1");
        assert!(
            matches!(elaborate(&statement, &ws, &refuse).unwrap(), Checked::Failed(log) if log.contains("unknown identifier"))
        );
        // Environment drift is infrastructure and returns an error.
        let drift = script(
            bin.path(),
            "echo 'mathesis-proof-harness: target elaboration environment mismatch' >&2; exit 1",
        );
        assert!(elaborate(&statement, &ws, &drift).is_err());
        // A passing receipt must bind the exact statement and workspace.
        let receipt = json!({"schema":CHECKER,"closed_prop_guard":true,"targets":{"target":statement.target_sha256},
            "environment":ws.environment,"environment_files":ws.files,"checked_at":"2026-12-04T00:00:00Z"});
        let pass = script(bin.path(), &format!("printf '%s' '{}' > \"$4\"", receipt));
        let Checked::Passed(saved) = elaborate(&statement, &ws, &pass).unwrap() else {
            panic!("expected a passing receipt");
        };
        assert_eq!(saved["checked_at"], "2026-12-04T00:00:00Z");
        let wrong = json!({"schema":CHECKER,"closed_prop_guard":true,"targets":{"target":"c".repeat(64)},
            "environment":ws.environment,"environment_files":ws.files});
        let mismatched = script(bin.path(), &format!("printf '%s' '{}' > \"$4\"", wrong));
        assert!(elaborate(&statement, &ws, &mismatched).is_err());
        // A refused canary (cold cache past the deadline) is infrastructure,
        // so no saved statement is checked or recorded in that run.
        let cold = script(
            bin.path(),
            "echo 'mathesis-proof-harness: target elaboration deadline exceeded' >&2; exit 1",
        );
        let Err(Error::Dependency(message)) = canary(&ws, &cold) else {
            panic!("a refused canary must be an infrastructure error");
        };
        assert!(message.contains("canary"));
    }

    /// Real pinned elaboration. Run with `--ignored` and
    /// MATHESIS_PREPARED_LEAN_WORKSPACE plus MATHESIS_PROOF_HARNESS_BINARY.
    #[test]
    #[ignore]
    fn real_harness_elaborates_closed_and_refuses_open_statements() {
        let ws = workspace(Path::new(
            &std::env::var("MATHESIS_PREPARED_LEAN_WORKSPACE").unwrap(),
        ))
        .unwrap();
        let harness = PathBuf::from(std::env::var("MATHESIS_PROOF_HARNESS_BINARY").unwrap());
        let make = |lean: &str| Statement {
            key: key(&sha(lean.as_bytes()), &ws.environment),
            target_sha256: sha(lean.as_bytes()),
            lean: lean.into(),
            environment: ws.environment.clone(),
        };
        let closed =
            make("import Mathlib\ndef wishpool_target_prop : Prop :=\n  ∀ n : ℕ, n + 0 = n\n");
        assert!(matches!(
            elaborate(&closed, &ws, &harness).unwrap(),
            Checked::Passed(_)
        ));
        let open =
            make("import Mathlib\nvariable (n : ℕ)\ndef wishpool_target_prop : Prop := n = n\n");
        assert!(matches!(
            elaborate(&open, &ws, &harness).unwrap(),
            Checked::Failed(_)
        ));
        let broken =
            make("import Mathlib\ndef wishpool_target_prop : Prop := ∀ x : ℕ, undefinedThing x\n");
        assert!(matches!(
            elaborate(&broken, &ws, &harness).unwrap(),
            Checked::Failed(_)
        ));
    }
}
