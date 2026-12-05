//! Local agent backends. Claude Code and Codex receive the same prompt bytes,
//! the same working directory and the same two tools (the pinned Lean check
//! and the mechanical self-check); their output is accepted only through the
//! orchestrator's own checks, never from the agent's report.
use super::*;
use std::process::Stdio;
use wait_timeout::ChildExt;

const DEADLINE: Duration = Duration::from_secs(2 * 3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Claude,
    Codex,
}

impl Backend {
    pub fn parse(name: &str) -> Result<Self> {
        match name {
            "claude" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            _ => Err(Error::Invalid("--agent must be claude or codex".into())),
        }
    }
}

/// One agent step: prompt file, model, cost cap and whether the agent may run
/// the Lean check and self-check tools.
pub struct Step<'a> {
    pub tag: &'a str,
    pub prompt: String,
    pub model: &'a str,
    pub budget: f64,
    pub tools: bool,
}

/// The tool command lines the prompts name, bound to this binary.
pub fn tools(exe: &Path) -> (String, String) {
    let exe = exe.display();
    (
        format!("{exe} paper-pipeline direct-leancheck --target"),
        format!("{exe} paper-pipeline direct-selfcheck"),
    )
}

pub fn prompt(template: &str, exe: &Path) -> String {
    let (lean, selfcheck) = tools(exe);
    template
        .replace("{{LEANCHECK}}", &lean)
        .replace("{{SELFCHECK}}", &selfcheck)
}

fn command(cfg: &Config, dir: &Path, step: &Step<'_>) -> Command {
    let (lean, selfcheck) = tools(&cfg.exe);
    let mut c = match cfg.backend {
        Backend::Claude => {
            let mut c = Command::new(&cfg.agent_binary);
            let mut allowed = vec!["Read", "Glob", "Grep", "Write", "Edit"]
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            if step.tools {
                allowed.push(format!("Bash({lean}:*)"));
                allowed.push(format!("Bash({selfcheck})"));
                allowed.push(format!("Bash({selfcheck}:*)"));
            }
            c.args(["-p", "--model", step.model, "--output-format", "json"])
                .args(["--max-budget-usd", &step.budget.to_string()])
                .arg("--allowedTools")
                .args(&allowed)
                .args(["--disallowedTools", "WebFetch", "WebSearch", "Agent"])
                .args(["--permission-mode", "dontAsk"]);
            c
        }
        Backend::Codex => {
            // Codex has no per-command allowlist; its workspace-write sandbox
            // confines writes to the work directory and denies network.
            let mut c = Command::new(&cfg.agent_binary);
            c.args(["exec", "-C"])
                .arg(dir)
                .args(["-s", "workspace-write", "-c", "approval_policy=\"never\""])
                .args(["--json", "--color", "never", "--model", step.model, "-"]);
            c
        }
    };
    c.current_dir(dir)
        .env("MATHESIS_DIRECT_WORKSPACE", &cfg.workspace)
        .env("MATHESIS_DIRECT_SLOTS", cfg.state.join("lean-slots"))
        .env("MATHESIS_PROOF_HARNESS_BINARY", &cfg.harness);
    c
}

/// Run one agent step to completion and append its usage record.
pub fn run(cfg: &Config, dir: &Path, step: &Step<'_>) -> Result<Value> {
    let logs = dir.join("logs");
    fs::create_dir_all(&logs)?;
    let stdout_path = logs.join(format!("{}.stdout.json", step.tag));
    let started = std::time::Instant::now();
    let mut child = command(cfg, dir, step)
        .stdin(Stdio::piped())
        .stdout(fs::File::create(&stdout_path)?)
        .stderr(fs::File::create(
            logs.join(format!("{}.stderr.txt", step.tag)),
        )?)
        .spawn()
        .map_err(|e| Error::Dependency(format!("agent {:?} did not start: {e}", cfg.backend)))?;
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(step.prompt.as_bytes())?;
    let status = match child.wait_timeout(DEADLINE)? {
        Some(status) => status,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Retryable(format!(
                "agent step {} exceeded its deadline",
                step.tag
            )));
        }
    };
    let stdout = fs::read_to_string(&stdout_path).unwrap_or_default();
    let (cost, turns, result) = match cfg.backend {
        Backend::Claude => match serde_json::from_str::<Value>(&stdout) {
            Ok(meta) => (
                meta["total_cost_usd"].clone(),
                meta["num_turns"].clone(),
                meta["result"].as_str().unwrap_or_default().to_owned(),
            ),
            Err(_) => (Value::Null, Value::Null, tail_chars(&stdout, 2000)),
        },
        // Codex reports tokens, not cost; its last agent message is the reply.
        Backend::Codex => (Value::Null, Value::Null, tail_chars(&stdout, 2000)),
    };
    let record = json!({"tag": step.tag, "seconds": started.elapsed().as_secs(),
        "cost_usd": cost, "turns": turns, "result": head_chars(&result, 300),
        "exit": status.code()});
    let usage_path = dir.join("usage.json");
    let mut usage = if usage_path.exists() {
        read(&usage_path)?
    } else {
        json!([])
    };
    usage
        .as_array_mut()
        .ok_or_else(|| Error::Invalid("usage.json is not a list".into()))?
        .push(record.clone());
    save(&usage_path, &usage)?;
    Ok(record)
}

fn head_chars(t: &str, n: usize) -> String {
    t.chars().take(n).collect()
}

fn tail_chars(t: &str, n: usize) -> String {
    let count = t.chars().count();
    t.chars().skip(count.saturating_sub(n)).collect()
}
