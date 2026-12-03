use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

pub type Result<T> = std::result::Result<T, Error>;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Conflict(String),
    #[error("retryable read: {0}")]
    Retryable(String),
    #[error("required native capability: {0}")]
    Dependency(String),
    #[error("uncertain mutation: {0}; retain original operation identity")]
    Uncertain(String),
    #[error("{service} {method} {path}: HTTP {status}{code:?}{diagnostic}")]
    Http {
        service: String,
        method: String,
        path: String,
        status: u16,
        code: Option<String>,
        field: Option<String>,
        diagnostic: String,
    },
    #[error("GitHub POST {path}: HTTP 422, Git tree blob {sha} is unavailable{diagnostic}")]
    GitTreeBlobUnavailable {
        path: String,
        sha: String,
        diagnostic: String,
    },
    #[error("external command failed: {0}")]
    Command(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}
pub fn ensure(ok: bool, reason: impl Into<String>) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(reason.into()))
    }
}
pub fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
/// The public collected-paper API transports revisions as decimal strings;
/// frozen catalog records store the same positive version as an integer.
pub fn same_version(left: &Value, right: &Value) -> bool {
    let number = |v: &Value| {
        v.as_u64().filter(|n| *n > 0).or_else(|| {
            let text = v.as_str()?;
            let n = text.parse::<u64>().ok()?;
            (n > 0 && n.to_string() == text).then_some(n)
        })
    };
    number(left).is_some_and(|n| number(right) == Some(n))
}
pub fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
pub fn object(v: &Value) -> Result<&serde_json::Map<String, Value>> {
    v.as_object()
        .ok_or_else(|| Error::Invalid("expected JSON object".into()))
}
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}
pub fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
pub fn blob_sha(data: &[u8]) -> String {
    let mut h = sha1::Sha1::new();
    h.update(format!("blob {}\0", data.len()));
    h.update(data);
    format!("{:x}", h.finalize())
}
pub fn matches(pattern: &str, text: &str) -> bool {
    regex::Regex::new(pattern)
        .expect("static regex")
        .is_match(text)
}
pub fn full_sha(text: &str) -> Result<()> {
    ensure(
        matches(r"^[a-f0-9]{40}$", text),
        "exact 40-character source revision required",
    )
}
pub fn b64(data: &[u8]) -> String {
    STANDARD.encode(data)
}
pub fn unb64(text: &str) -> Result<Vec<u8>> {
    STANDARD
        .decode(
            text.chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>(),
        )
        .map_err(|_| Error::Invalid("invalid base64".into()))
}
pub fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| (k.clone(), sorted(v)))
                .collect::<BTreeMap<_, _>>()
                .into_iter()
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        _ => v.clone(),
    }
}
pub fn packed(v: &Value) -> Vec<u8> {
    let mut d = serde_json::to_vec_pretty(&sorted(v)).expect("JSON Value");
    d.push(b'\n');
    d
}
/// Python's ensure_ascii=False, sort_keys=True, default separators. This is the
/// historical serial digest, distinct from compact content and pretty contracts.
pub fn legacy_json(v: &Value, sort: bool, ascii: bool) -> String {
    fn string(t: &str, ascii: bool) -> String {
        let encoded = serde_json::to_string(t).unwrap();
        if !ascii {
            return encoded;
        }
        let mut out = String::new();
        for c in encoded.chars() {
            if c.is_ascii() {
                out.push(c)
            } else {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{u:04x}"))
                }
            }
        }
        out
    }
    match v {
        Value::Object(m) => {
            let mut kv: Vec<_> = m.iter().collect();
            if sort {
                kv.sort_by(|a, b| a.0.cmp(b.0))
            }
            format!(
                "{{{}}}",
                kv.into_iter()
                    .map(|(k, v)| format!("{}: {}", string(k, ascii), legacy_json(v, sort, ascii)))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        Value::Array(a) => format!(
            "[{}]",
            a.iter()
                .map(|v| legacy_json(v, sort, ascii))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::String(t) => string(t, ascii),
        _ => v.to_string(),
    }
}
pub fn digest(v: &Value) -> String {
    sha(legacy_json(v, true, false).as_bytes())
}
pub fn compact_digest(v: &Value) -> String {
    sha(serde_json::to_string(&sorted(v)).unwrap().as_bytes())
}
pub fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&read_cap(path, 64 * 1024 * 1024)?)?)
}
pub fn read_cap(path: &Path, cap: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    fs::File::open(path)?
        .take(cap as u64 + 1)
        .read_to_end(&mut out)?;
    ensure(out.len() <= cap, "input exceeds bound")?;
    Ok(out)
}
pub fn tail(path: &Path, cap: usize) -> Result<Vec<u8>> {
    let mut file = fs::File::open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(cap as u64)))?;
    let mut bytes = Vec::new();
    file.take(cap as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}
pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?
    }
    let tmp = path.with_file_name(format!(
        "{}.tmp",
        path.file_name().unwrap().to_string_lossy()
    ));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(tmp, path)?;
    Ok(())
}
pub fn write(path: &Path, v: &Value) -> Result<()> {
    atomic(path, &packed(v))
}
pub fn append_env(name: &str, text: &str) -> Result<()> {
    if let Ok(path) = std::env::var(name) {
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?
            .write_all(text.as_bytes())?;
    }
    Ok(())
}
pub fn safe_path(name: &str) -> Result<()> {
    ensure(
        !name.is_empty()
            && !name.contains('\\')
            && !name.contains('\0')
            && !name.starts_with('/')
            && !name.ends_with('/')
            && !name.contains("//")
            && name
                .split('/')
                .all(|p| !matches!(p, "." | ".." | ".git") && !p.is_empty()),
        "unsafe relative source path",
    )
}
pub fn confined(root: &Path, name: &str) -> Result<PathBuf> {
    safe_path(name)?;
    let mut p = root.to_path_buf();
    for c in Path::new(name).components() {
        ensure(matches!(c, Component::Normal(_)), "unsafe path component")?;
        p.push(c);
        if let Ok(m) = fs::symlink_metadata(&p) {
            ensure(
                !m.file_type().is_symlink(),
                "source path traverses a symlink",
            )?;
        }
    }
    Ok(p)
}
pub fn html(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}
pub fn urlpart(t: &str) -> String {
    url::form_urlencoded::byte_serialize(t.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}
pub fn files(root: &Path, exclude: &[&str]) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut out = BTreeMap::new();
    if !root.exists() {
        return Ok(out);
    }
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() != 1 || !exclude.iter().any(|n| e.file_name() == *n))
    {
        let entry = entry.map_err(|e| Error::Invalid(e.to_string()))?;
        if entry.depth() == 0 || entry.file_type().is_dir() {
            continue;
        }
        let name = entry
            .path()
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        safe_path(&name)?;
        let data = if entry.file_type().is_symlink() {
            let target = fs::read_link(entry.path())?;
            ensure(
                !target.is_absolute()
                    && entry
                        .path()
                        .canonicalize()?
                        .starts_with(root.canonicalize()?),
                "symlink escapes staged output",
            )?;
            target.to_string_lossy().as_bytes().to_vec()
        } else {
            fs::read(entry.path())?
        };
        out.insert(name, data);
    }
    Ok(out)
}
pub fn mode(path: &Path) -> Result<String> {
    use std::os::unix::fs::PermissionsExt;
    let m = fs::symlink_metadata(path)?;
    Ok(if m.file_type().is_symlink() {
        "120000"
    } else if m.permissions().mode() & 0o111 != 0 {
        "100755"
    } else {
        "100644"
    }
    .into())
}
pub fn put_file(path: &Path, data: &[u8], mode: &str) -> Result<()> {
    use std::os::unix::fs::{symlink, PermissionsExt};
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?
    }
    if let Ok(m) = fs::symlink_metadata(path) {
        if m.is_file() || m.file_type().is_symlink() {
            fs::remove_file(path)?;
        }
    }
    if mode == "120000" {
        symlink(
            std::str::from_utf8(data).map_err(|_| Error::Invalid("invalid symlink".into()))?,
            path,
        )?
    } else {
        fs::write(path, data)?;
        fs::set_permissions(
            path,
            fs::Permissions::from_mode(if mode == "100755" { 0o755 } else { 0o644 }),
        )?;
    }
    Ok(())
}
pub fn run(args: &[String], cwd: Option<&Path>) -> Result<()> {
    ensure(!args.is_empty(), "empty command")?;
    let mut c = Command::new(&args[0]);
    c.args(&args[1..]);
    if let Some(d) = cwd {
        c.current_dir(d);
    }
    let status = c.status()?;
    ensure(
        status.success(),
        format!("external {} exited {:?}", args[0], status.code()),
    )
}
pub fn cmd(args: &[&str], cwd: Option<&Path>) -> Result<String> {
    let mut c = Command::new(args[0]);
    c.args(&args[1..]);
    if let Some(d) = cwd {
        c.current_dir(d);
    }
    let o = c.output()?;
    ensure(
        o.status.success(),
        format!("external {} exited {:?}", args[0], o.status.code()),
    )?;
    Ok(String::from_utf8_lossy(&o.stdout).trim().into())
}
pub fn sdk(binary_env: &str, default: &str, command: &str, input: &Value) -> Result<Value> {
    let bin = std::env::var(binary_env).unwrap_or(default.into());
    let mut child = Command::new(&bin)
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(input)?)?; // Drain concurrently so refusal diagnostics cannot deadlock on a full pipe.
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let a = std::thread::spawn(move || {
        let mut b = Vec::new();
        let r = stdout;
        r.take(40 * 1024 * 1024 + 1).read_to_end(&mut b).map(|_| b)
    });
    let b = std::thread::spawn(move || {
        let mut v = Vec::new();
        let r = stderr;
        r.take(256 * 1024).read_to_end(&mut v).map(|_| v)
    });
    let status = match child.wait_timeout(Duration::from_secs(30))? {
        Some(s) => s,
        None => {
            child.kill()?;
            child.wait()?;
            return Err(Error::Command(format!("{command} timed out")));
        }
    };
    let output = a
        .join()
        .map_err(|_| Error::Command("SDK output reader failed".into()))??;
    let errors = b
        .join()
        .map_err(|_| Error::Command("SDK error reader failed".into()))??;
    ensure(
        output.len() <= 40 * 1024 * 1024,
        "SDK response exceeds bound",
    )?;
    ensure(
        status.success(),
        format!(
            "SDK {command} refused: {}",
            String::from_utf8_lossy(&errors)
                .chars()
                .take(2000)
                .collect::<String>()
        ),
    )?;
    Ok(serde_json::from_slice(&output)?)
}
pub fn preparation(action: &str, fields: Value) -> Result<Value> {
    let mut v = fields;
    v["schema"] = json!("mathesis.preparation-check.v1");
    v["action"] = json!(action);
    sdk(
        "MATHESIS_PROOF_HARNESS_BINARY",
        "mathesis-proof-harness",
        "preparation-check",
        &v,
    )
}
pub fn material(action: &str, fields: Value) -> Result<Value> {
    let mut v = fields;
    v["schema"] = json!("mathesis.material-policy.v1");
    v["action"] = json!(action);
    sdk(
        "MATHESIS_CATALOG_BINARY",
        "mathesis-catalog",
        "material-plan",
        &v,
    )
}
pub fn capacity_phase(job: &Value) -> &str {
    // The paper run coordinates stages; only its original provider operations
    // consume capacity. Keep their phases under the existing resource policy.
    #[cfg(feature = "pipeline")]
    if matches!(
        s(&job["kind"]),
        "mathesis.paper-pipeline.v1" | "mathesis.whole-paper-pipeline.v1"
    ) {
        return if serde_json::from_value::<crate::paper_pipeline::Phase>(job["phase"].clone())
            .is_ok()
        {
            "published"
        } else {
            s(&job["phase"])
        };
    }
    if matches!(
        s(&job["kind"]),
        "mathesis.target-preparation.v1" | "mathesis.paper-preparation.v1"
    ) && matches!(
        s(&job["phase"]),
        "awaiting_review" | "awaiting_maintenance" | "stale" | "needs_attention"
    ) {
        if !s(&job["agent_id"]).is_empty() && job["cleanup_complete"] != true {
            "authoring"
        } else {
            "published"
        }
    } else {
        s(&job["phase"])
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmissionScope {
    pub origin: String,
    pub workspace: String,
}

impl AdmissionScope {
    pub fn new(origin: impl Into<String>, workspace: impl Into<String>) -> Result<Self> {
        let scope = Self {
            origin: origin.into(),
            workspace: workspace.into(),
        };
        ensure(
            !scope.origin.is_empty() && !scope.workspace.is_empty(),
            "scoped admission requires a provider origin and workspace",
        )?;
        Ok(scope)
    }
}

pub fn admission_scope(job: &Value) -> Option<AdmissionScope> {
    if job["execution_backend"] == "local-codex"
        || (!job["execution_backend"].is_null() && job["execution_backend"] != "cma")
    {
        return None;
    }
    #[cfg(feature = "pipeline")]
    let origin = match job.get("cma_origin") {
        None | Some(Value::Null) if job["schema"] == "mathesis.cma-content.v1" => {
            // This is the owning provider's established pre-migration default,
            // not a retrofit of the saved request or transport authority.
            crate::provider::LEGACY
        }
        Some(Value::String(origin)) if crate::provider::validate_origin(origin).is_ok() => origin,
        _ => return None,
    };
    #[cfg(not(feature = "pipeline"))]
    let origin = job["cma_origin"]
        .as_str()
        .filter(|value| !value.is_empty())?;
    let workspace = job["request"]["workspace_id"]
        .as_str()
        .filter(|value| !value.is_empty())?;
    if job["execution_workspace"]
        .as_str()
        .is_some_and(|value| value != workspace)
    {
        return None;
    }
    Some(AdmissionScope {
        origin: origin.into(),
        workspace: workspace.into(),
    })
}

/// Whether a durable job can consume this provider scope. A job with an
/// explicit different workspace is isolated; an incomplete legacy job
/// remains conservatively counted in every scope, including mixed/unknown
/// backends whose physical allocation cannot be established from these bytes.
fn in_admission_scope(job: &Value, scope: &AdmissionScope) -> bool {
    match admission_scope(job) {
        // Official CMA and its legacy proxy can address the same physical
        // workspace. An origin migration does not create another resource pool.
        Some(original) => original.workspace == scope.workspace,
        None => true,
    }
}

pub fn admission_for(jobs: &[Value], capacity: u64, intent: &Value) -> Result<u64> {
    if let Some(scope) = admission_scope(intent) {
        admission_scoped(jobs, capacity, &scope)
    } else {
        admission(jobs, capacity)
    }
}

pub fn admission_scoped(jobs: &[Value], capacity: u64, scope: &AdmissionScope) -> Result<u64> {
    admission_status(jobs, capacity, scope)?["slots"]
        .as_u64()
        .ok_or_else(|| Error::Invalid("SDK admission response lacks scoped slots".into()))
}

pub fn admission_status(jobs: &[Value], capacity: u64, scope: &AdmissionScope) -> Result<Value> {
    let selected: Vec<Value> = jobs
        .iter()
        .filter(|job| in_admission_scope(job, scope))
        .map(|job| json!({"phase":capacity_phase(job)}))
        .collect();
    let mut result = material("admission", json!({"jobs":selected,"capacity":capacity}))?;
    result["workspace"] = json!(scope.workspace);
    result["provider_origin"] = json!(scope.origin);
    result["capacity"] = json!(capacity);
    result["unscoped_reservations"] = json!(jobs
        .iter()
        .filter(|job| admission_scope(job).is_none()
            && matches!(
                capacity_phase(job),
                "intent" | "provisioning" | "authoring" | "sources_ready" | "sources_saved"
            ))
        .count());
    Ok(result)
}

pub fn admission(jobs: &[Value], capacity: u64) -> Result<u64> {
    let result = material(
        "admission",
        json!({"jobs":jobs.iter().map(|j|json!({"phase":capacity_phase(j)})).collect::<Vec<_>>(),"capacity":capacity}),
    )?;
    result["slots"]
        .as_u64()
        .ok_or_else(|| Error::Invalid("SDK admission response lacks slots".into()))
}
pub fn transition(action: &str, state: &mut Value, mut fields: Value) -> Result<bool> {
    fields["state"] = state.clone();
    let r = material(action, fields)?;
    let changed = r["changed"] == true;
    if changed {
        *state = r["state"].clone()
    }
    Ok(changed)
}
