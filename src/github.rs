use crate::common::*;
use reqwest::{blocking::Client, header::HeaderMap, redirect::Policy, Method};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::Read,
    sync::{Arc, Mutex},
    time::Duration,
};
#[cfg(test)]
mod actions_policy_tests;
mod app;
#[cfg(all(test, feature = "pipeline"))]
pub(crate) mod ledger_tests;
pub mod routing;
pub const ORG: &str = "mathesis-papers";
pub const SITE: &str = "https://papers.trureturing.org";
pub const APP: &str = "https://mathesis-omega-research.apps.chrono-ai.fun";
pub(crate) const PAPER_SOURCE: &str = "GitHub paper source";
pub const PAPER_SOURCE_TOKEN: &str = "MATHESIS_PAPER_SOURCE_TOKEN";
fn optional_token(name: &str) -> Result<Option<String>> {
    match std::env::var(name) {
        Ok(value) if value.is_empty() => Ok(None),
        Ok(value) => {
            ensure(
                value.len() <= 4096
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b)),
                format!("invalid {name} credential"),
            )?;
            Ok(Some(value))
        }
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(_) => Err(Error::Invalid(format!("invalid {name} credential"))),
    }
}

// The new repository Actions-policy resource requires this version. Keep it
// confined to that route; ordinary GitHub/source/provider requests are unchanged.
fn paper_actions_policy_api(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| {
        let parts: Vec<_> = url.path().trim_start_matches('/').split('/').collect();
        matches!(parts.as_slice(), ["repos", ORG, repo, "actions", "policies"]
            if matches(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$",repo))
            || matches!(parts.as_slice(), ["repos", ORG, repo, "actions", "policies", id]
                if matches(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$",repo)
                    && id.parse::<u64>().is_ok_and(|id| id>0))
    })
}
// GitHub messages and custom validation errors can echo submitted private data.
// Retain fixed vocabulary, numeric rate headers and content digests, never raw
// messages, arbitrary error fields, response bodies or authentication headers.
fn github_diagnostic(headers: &HeaderMap, body: &[u8], request: Option<&[u8]>) -> String {
    let parsed: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let mut context =
        json!({"response_prefix_sha256":sha(body),"response_prefix_bytes":body.len()});
    if let Some(request) = request {
        context["request_sha256"] = json!(sha(request));
        context["request_bytes"] = json!(request.len());
        if let Ok(value) = serde_json::from_slice::<Value>(request) {
            if let Some(changes) = value["tree"]
                .as_array()
                .filter(|_| value["base_tree"].is_string())
            {
                context["tree_entries"] = json!(changes.len());
            }
        }
    }
    let message = s(&parsed["message"]);
    if [
        "Server Error",
        "Sorry, your request timed out.  It's likely that your input was too large to process.  Consider building the tree incrementally, or building the commits you need in a local clone of the repository and then pushing them to GitHub.",
        "Validation Failed",
        "Invalid request.",
        "Invalid tree entry",
        "Update is not a fast forward",
        "Not Found",
        "Resource not accessible by integration",
        "Bad credentials",
        "API rate limit exceeded",
        "You have exceeded a secondary rate limit. Please wait a few minutes before you try again.",
    ]
    .contains(&message)
    {
        context["message"] = json!(message);
    } else if !message.is_empty() {
        context["message_sha256"] = json!(sha(message.as_bytes()));
    }
    if let Some(errors) = parsed["errors"].as_array() {
        context["error_count"] = json!(errors.len());
        context["errors"] = errors
            .iter()
            .take(4)
            .map(|error| {
                let mut safe = json!({"sha256":sha(error.to_string().as_bytes())});
                for (field, allowed) in [
                    (
                        "resource",
                        &[
                            "Blob",
                            "Tree",
                            "Commit",
                            "Reference",
                            "Repository",
                            "Issue",
                            "PullRequest",
                        ][..],
                    ),
                    (
                        "field",
                        &[
                            "sha",
                            "path",
                            "mode",
                            "type",
                            "base_tree",
                            "tree",
                            "content",
                            "encoding",
                            "ref",
                            "force",
                            "parents",
                            "message",
                        ][..],
                    ),
                    (
                        "code",
                        &[
                            "missing",
                            "missing_field",
                            "invalid",
                            "already_exists",
                            "unprocessable",
                            "custom",
                            "too_large",
                        ][..],
                    ),
                ] {
                    if let Some(value) = error[field].as_str().filter(|v| allowed.contains(v)) {
                        safe[field] = json!(value);
                    }
                }
                safe
            })
            .collect();
    }
    for name in [
        "x-github-request-id",
        "retry-after",
        "x-ratelimit-limit",
        "x-ratelimit-remaining",
        "x-ratelimit-reset",
    ] {
        if let Some(value) = headers.get(name).and_then(|v| v.to_str().ok()) {
            let pattern = if name == "x-github-request-id" {
                r"^[A-Fa-f0-9:]{1,100}$"
            } else {
                r"^[0-9]{1,20}$"
            };
            if matches(pattern, value) {
                context[name] = json!(value);
            }
        }
    }
    format!("; github={context}")
}

fn missing_tree_blob(status: u16, method: &str, path: &str, message: &str) -> Option<String> {
    if status != 422 || method != "POST" || !path.ends_with("/git/trees") {
        return None;
    }
    let oid = message
        .strip_prefix("tree.sha ")?
        .strip_suffix(" is not a valid blob")?;
    full_sha(oid).ok()?;
    Some(oid.into())
}
fn cma_diagnostic(headers: &HeaderMap, parsed: &Value, status: u16, code: Option<&str>) -> String {
    let mut context = json!({"response_schema":"unclassified"});
    // Wire-schema evidence only: a matching body does not establish which
    // service/layer caused the failure or that an operation was not admitted.
    // NyxID 2299fd7b: backend/src/errors/mod.rs, generic ErrorResponse pairs.
    let category = s(&parsed["error"]);
    let number = parsed["error_code"].as_u64();
    if parsed.get("code").is_none()
        && parsed["message"].is_string()
        && [
            ("bad_request", 1000),
            ("unauthorized", 1001),
            ("forbidden", 1002),
            ("not_found", 1003),
            ("conflict", 1004),
            ("rate_limited", 1005),
            ("internal_error", 1006),
            ("database_error", 1007),
            ("validation_error", 1008),
        ]
        .iter()
        .any(|&(name, value)| category == name && number == Some(value))
    {
        context["response_schema"] = json!("nyxid_error");
        context["error"] = json!(category);
        context["error_code"] = json!(number);
        // NyxID dc8a4492: assistant_cma_sandbox_service::missing_creation.
        // Retain only this exact public refusal category, never arbitrary
        // messages, parent/account identities or a non-admission assertion.
        if status == 404
            && category == "not_found"
            && number == Some(1003)
            && parsed["message"] == "Sandbox was not created through NyxID"
        {
            context["reported_reason"] = json!("sandbox_not_created_through_nyxid");
        }
    } else if parsed.get("error").is_none()
        && parsed.get("error_code").is_none()
        && parsed["status"].as_u64() == Some(u64::from(status))
        && parsed["title"].is_string()
        && parsed["detail"].is_string()
        && code.is_some_and(|code| {
            // CMA 14be8e24: layer1-public/src/rest/problems.rs and auth.rs.
            parsed["type"]
                == format!(
                    "https://spec.chrono-ai.fun/cma/1.0/problems/{}",
                    code.replace('_', "-")
                )
        })
    {
        context["response_schema"] = json!("cma_problem");
    }
    // NyxID 2299fd7b: proxy_http_response.rs explicitly forwards these headers.
    // Keep only a single UUID v4 value, not arbitrary token-shaped IDs, body
    // request_id (which denotes approval state), or an invented correlation ID.
    for name in ["x-request-id", "x-correlation-id"] {
        let mut values = headers.get_all(name).iter();
        if let Some(value) = values.next().and_then(|v| v.to_str().ok()) {
            if values.next().is_none()
                && matches(
                    r"\A[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}\z",
                    value,
                )
            {
                context[name] = json!(value);
            }
        }
    }
    format!("; cma={context}")
}
#[derive(Clone)]
pub struct Http {
    client: Client,
    paper_source_token: Option<String>,
    paper_source_app: Option<Arc<Mutex<app::Installation>>>,
    core_source_token: Option<String>,
    core_source_app: Option<Arc<Mutex<app::Installation>>>,
    #[cfg(test)]
    pub(crate) paper_source_fixture: Option<String>,
}
impl Http {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: Client::builder()
                .redirect(Policy::none())
                .timeout(Duration::from_secs(60))
                .user_agent("mathesis-catalog-control")
                .build()
                .map_err(|_| Error::Invalid("HTTP setup failed".into()))?,
            paper_source_token: None,
            paper_source_app: None,
            core_source_token: None,
            core_source_app: None,
            #[cfg(test)]
            paper_source_fixture: None,
        })
    }
    #[cfg(feature = "pipeline")]
    pub(crate) fn nyxid_machine_token(
        &self,
        client_id: &str,
        client_secret: &str,
    ) -> Result<Vec<u8>> {
        let response = self
            .client
            .post("https://api.nyxid.ai/oauth/token")
            .header("Accept", "application/json")
            .form(&[
                ("grant_type", "client_credentials"),
                ("client_id", client_id),
                ("client_secret", client_secret),
                ("scope", "proxy"),
            ])
            .send()
            .map_err(|_| Error::Retryable("Lean4Human machine token request failed".into()))?;
        if !response.status().is_success() {
            return Err(Error::Dependency(format!(
                "Lean4Human machine token request failed (HTTP {})",
                response.status().as_u16()
            )));
        }
        let mut bytes = Vec::new();
        response
            .take(64 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| {
                Error::Retryable("Lean4Human machine token response interrupted".into())
            })?;
        ensure(
            bytes.len() <= 64 * 1024,
            "machine token response exceeds limit",
        )?;
        Ok(bytes)
    }
    /// Only paper-source fact reads select this credential. Public fetches and
    /// existing authenticated callers retain their original transport policy.
    pub fn paper_source_reader(&self) -> Result<Self> {
        if self.paper_source_app.is_some()
            || self.paper_source_token.is_some()
            || self.core_source_app.is_some()
            || self.core_source_token.is_some()
        {
            return Ok(self.clone());
        }
        let token = match std::env::var(PAPER_SOURCE_TOKEN) {
            Ok(token) if token.is_empty() => None, // skipped dry-run mint
            Ok(token) => Some(token),
            Err(std::env::VarError::NotPresent) => None,
            Err(_) => return Err(Error::Invalid("invalid paper source credential".into())),
        };
        let mut reader = self.with_paper_source_token(token)?;
        reader.paper_source_app =
            app::Installation::paper_source_environment()?.map(|app| Arc::new(Mutex::new(app)));
        reader.core_source_token = optional_token("MATHESIS_CORE_SOURCE_TOKEN")?;
        reader.core_source_app =
            app::Installation::core_source_environment()?.map(|app| Arc::new(Mutex::new(app)));
        Ok(reader)
    }
    pub(crate) fn with_paper_source_token(&self, token: Option<String>) -> Result<Self> {
        if let Some(token) = &token {
            ensure(
                !token.is_empty()
                    && token.len() <= 4096
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b)),
                "invalid paper source credential",
            )?;
        }
        let mut reader = self.clone();
        reader.paper_source_token = token;
        reader.paper_source_app = None;
        Ok(reader)
    }
    /// The configured source installation always takes precedence over a seed
    /// token. A failed renewal never falls back to a publisher or login token.
    pub(crate) fn paper_source_credential(&self) -> Result<Option<String>> {
        self.paper_source_credential_at("https://api.github.com", chrono::Utc::now().timestamp())
    }
    fn paper_source_credential_at(&self, base: &str, now: i64) -> Result<Option<String>> {
        if let Some(app) = &self.paper_source_app {
            let token = app
                .lock()
                .map_err(|_| Error::Invalid("paper source App state unavailable".into()))?
                .token(self, base, now)?;
            return Ok(Some(token));
        }
        Ok(self.paper_source_token.clone())
    }
    #[cfg(any(feature = "pipeline", test))]
    pub(crate) fn required_paper_source_credential(&self) -> Result<String> {
        self.paper_source_credential()?.ok_or_else(|| {
            Error::Dependency("paper-location requires the scoped paper source credential".into())
        })
    }
    pub fn paper_source_json(&self, url: &str, cap: usize) -> Result<Value> {
        let bytes = self
            .request(PAPER_SOURCE, "GET", url, None, None, None, cap, false)?
            .ok_or_else(|| Error::Invalid("missing paper source fact".into()))?;
        Ok(serde_json::from_slice(&bytes)?)
    }
    pub fn request(
        &self,
        service: &str,
        method: &str,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        key: Option<&str>,
        cap: usize,
        missing: bool,
    ) -> Result<Option<Vec<u8>>> {
        let routed_url = if service == PAPER_SOURCE {
            routing::public_url(url)?
        } else {
            url.into()
        };
        let url = routed_url.as_str();
        let source_token;
        let token = if service == PAPER_SOURCE {
            let parsed = url::Url::parse(url)
                .map_err(|_| Error::Invalid("invalid paper source API URL".into()))?;
            ensure(
                method == "GET"
                    && body.is_none()
                    && key.is_none()
                    && token.is_none()
                    && url.starts_with("https://api.github.com/")
                    && parsed.origin().ascii_serialization() == "https://api.github.com"
                    && parsed.username().is_empty()
                    && parsed.password().is_none()
                    && parsed.fragment().is_none(),
                "paper source facts require GET at the fixed GitHub API origin",
            )?;
            let is_core = routing::api_route(
                "GET",
                &format!(
                    "{}{}",
                    parsed.path(),
                    parsed.query().map(|q| format!("?{q}")).unwrap_or_default()
                ),
                None,
            )?
            .is_some();
            source_token = if is_core {
                if let Some(app) = &self.core_source_app {
                    Some(
                        app.lock()
                            .map_err(|_| {
                                Error::Invalid("core source App state unavailable".into())
                            })?
                            .token(
                                self,
                                "https://api.github.com",
                                chrono::Utc::now().timestamp(),
                            )?,
                    )
                } else {
                    self.core_source_token.clone()
                }
            } else {
                self.paper_source_credential()?
            };
            source_token.as_deref()
        } else {
            token
        };
        let attempts = if method == "GET" { 3 } else { 1 };
        for attempt in 0..attempts {
            let mut req = self
                .client
                .request(
                    Method::from_bytes(method.as_bytes())
                        .map_err(|_| Error::Invalid("invalid HTTP method".into()))?,
                    url,
                )
                .header(
                    "Accept",
                    if service == "GitHub" || service == PAPER_SOURCE {
                        "application/vnd.github+json"
                    } else {
                        "application/json"
                    },
                );
            if service == "GitHub" && paper_actions_policy_api(url) {
                req = req.header("X-GitHub-Api-Version", "2026-03-10");
            }
            if let Some(t) = token {
                req = req.bearer_auth(t)
            }
            if let Some(k) = key {
                req = req.header("Idempotency-Key", k)
            }
            if let Some(b) = body {
                req = req
                    .header("Content-Type", "application/json")
                    .body(b.to_vec())
            }
            // Test interception happens after the production URL/method/header
            // policy, without adding an origin override to the shipped reader.
            #[cfg(test)]
            if service == PAPER_SOURCE {
                if let Some(base) = &self.paper_source_fixture {
                    let mut request = req
                        .build()
                        .map_err(|_| Error::Invalid("HTTP setup failed".into()))?;
                    let original = request.url();
                    let mut destination = url::Url::parse(base).unwrap();
                    destination.set_path(original.path());
                    destination.set_query(original.query());
                    *request.url_mut() = destination;
                    req = self
                        .client
                        .request(request.method().clone(), request.url().clone())
                        .headers(request.headers().clone());
                }
            }
            let response = req.send();
            match response {
                Ok(response) => {
                    let status = response.status().as_u16();
                    if missing && status == 404 {
                        return Ok(None);
                    }
                    if (200..300).contains(&status) {
                        let mut bytes = Vec::new();
                        response
                            .take(cap as u64 + 1)
                            .read_to_end(&mut bytes)
                            .map_err(|_| {
                                if method == "GET" {
                                    Error::Retryable(format!("{service} response interrupted"))
                                } else {
                                    Error::Uncertain(format!(
                                        "{service} {method} response interrupted"
                                    ))
                                }
                            })?;
                        ensure(bytes.len() <= cap, "HTTP response exceeds limit")?;
                        return Ok(Some(bytes));
                    }
                    if method == "GET"
                        && (matches!(status, 502 | 503 | 504)
                            || (service == "public" && status == 500))
                        && attempt + 1 < attempts
                    {
                        std::thread::sleep(Duration::from_secs(attempt + 1));
                        continue;
                    }
                    let headers = response.headers().clone();
                    let mut b = Vec::new();
                    let _ = response.take(64 * 1024).read_to_end(&mut b);
                    let p: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
                    // Preserve the legacy typed-code domain independently of
                    // the bounded wire-schema evidence in added diagnostics.
                    let code = p["code"]
                        .as_str()
                        .filter(|s| matches(r"^[A-Za-z0-9_-]{1,100}$", s))
                        .filter(|s| {
                            (service != "GitHub" && service != PAPER_SOURCE)
                                || [
                                    "missing",
                                    "missing_field",
                                    "invalid",
                                    "already_exists",
                                    "unprocessable",
                                    "custom",
                                    "too_large",
                                ]
                                .contains(s)
                        })
                        .map(str::to_owned);
                    let field =
                        if s(&p["detail"]).contains("name must contain 1-80 non-control bytes") {
                            Some("name".into())
                        } else {
                            None
                        };
                    let diagnostic = if service == "GitHub" || service == PAPER_SOURCE {
                        github_diagnostic(&headers, &b, body)
                    } else if service == "CMA" {
                        cma_diagnostic(&headers, &p, status, code.as_deref())
                    } else {
                        String::new()
                    };
                    let path = url::Url::parse(url)
                        .map(|u| u.path().to_owned())
                        .unwrap_or_default();
                    if service == "GitHub" {
                        if let Some(sha) =
                            missing_tree_blob(status, method, &path, s(&p["message"]))
                        {
                            return Err(Error::GitTreeBlobUnavailable {
                                path,
                                sha,
                                diagnostic,
                            });
                        }
                    }
                    return Err(Error::Http {
                        service: service.into(),
                        method: method.into(),
                        path,
                        status,
                        code,
                        field,
                        diagnostic,
                    });
                }
                Err(_) => {
                    if method == "GET" && attempt + 1 < attempts {
                        std::thread::sleep(Duration::from_secs(attempt + 1));
                        continue;
                    }
                    return Err(if method == "GET" {
                        Error::Retryable(format!("{service} read failed"))
                    } else {
                        Error::Uncertain(format!("{service} {method} transport failed"))
                    });
                }
            }
        }
        unreachable!()
    }
    pub fn get(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
        let url = routing::public_url(url)?;
        if let Some(path) = url.strip_prefix("https://api.github.com") {
            if routing::api_route("GET", path, None)?.is_some() {
                return self
                    .paper_source_reader()?
                    .request(PAPER_SOURCE, "GET", &url, None, None, None, cap, false)?
                    .ok_or_else(|| Error::Retryable("missing public core source response".into()));
            }
        }
        self.request("public", "GET", &url, None, None, None, cap, false)?
            .ok_or_else(|| Error::Retryable("missing public response".into()))
    }
    pub fn json(&self, url: &str, cap: usize) -> Result<Value> {
        Ok(serde_json::from_slice(&self.get(url, cap)?)?)
    }
}
pub trait Api {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        missing: bool,
    ) -> Result<Option<Value>>;
    /// Only a provider-authenticated App identity can receive a new paper
    /// ruleset bypass. A static/PAT client cannot supply an arbitrary actor ID.
    fn publisher_app_actor(&mut self) -> Result<u64> {
        Err(Error::Dependency(
            "new paper protection requires the authenticated publisher App".into(),
        ))
    }
    fn repo(&mut self, name: &str, missing: bool) -> Result<Option<Value>> {
        self.call("GET", &format!("/repos/{ORG}/{name}"), None, missing)
    }
    fn state(&mut self, name: &str) -> Result<State> {
        let info = self
            .repo(name, false)?
            .ok_or_else(|| Error::Invalid("missing repository".into()))?;
        let branch = s(&info["default_branch"]).to_owned();
        let prefix = format!("/repos/{ORG}/{name}/git");
        let r = self
            .call(
                "GET",
                &format!("{prefix}/ref/heads/{}", urlpart(&branch)),
                None,
                false,
            )?
            .unwrap();
        let parent = s(&r["object"]["sha"]).to_owned();
        let commit = self
            .call("GET", &format!("{prefix}/commits/{parent}"), None, false)?
            .unwrap();
        let tree = s(&commit["tree"]["sha"]).to_owned();
        let data = self
            .call(
                "GET",
                &format!("{prefix}/trees/{tree}?recursive=1"),
                None,
                false,
            )?
            .unwrap();
        ensure(
            data["truncated"] != true,
            "Git tree truncated; refusing partial synchronization",
        )?;
        let entries = arr(&data["tree"])
            .iter()
            .filter(|r| r["type"] != "tree")
            .map(|r| (s(&r["path"]).into(), r.clone()))
            .collect();
        Ok(State {
            branch,
            parent,
            tree,
            entries,
        })
    }
    fn blob(&mut self, name: &str, entry: &Value) -> Result<Vec<u8>> {
        let b = self
            .call(
                "GET",
                &format!("/repos/{ORG}/{name}/git/blobs/{}", s(&entry["sha"])),
                None,
                false,
            )?
            .unwrap();
        ensure(b["encoding"] == "base64", "unexpected blob encoding")?;
        let data = unb64(s(&b["content"]))?;
        ensure(
            blob_sha(&data) == s(&entry["sha"]),
            "Git blob receipt differs",
        )?;
        Ok(data)
    }
    fn sync(
        &mut self,
        name: &str,
        files: &BTreeMap<String, Vec<u8>>,
        managed: &dyn Fn(&str) -> bool,
        message: &str,
        state: Option<State>,
        modes: &BTreeMap<String, String>,
    ) -> Result<Value> {
        let state = if let Some(s) = state {
            s
        } else {
            self.state(name)?
        };
        let prefix = format!("/repos/{ORG}/{name}/git");
        let mut changes = Vec::new();
        let mut uploaded = BTreeMap::new();
        for (path, data) in files {
            safe_path(path)?;
            ensure(managed(path), format!("unmanaged destination {path}"))?;
            let old = state.entries.get(path).unwrap_or(&Value::Null);
            let mode = modes.get(path).map(String::as_str).unwrap_or("100644");
            let expected_sha = blob_sha(data);
            if old["sha"] == expected_sha && old["mode"] == mode {
                continue;
            }
            let blob = post_git_object(
                self,
                &format!("{prefix}/blobs"),
                &json!({"content":b64(data),"encoding":"base64"}),
                &mut GIT_OBJECT_RETRY_DELAYS.into_iter(),
                &std::thread::sleep,
            )?;
            ensure(
                blob["sha"] == expected_sha,
                "GitHub did not confirm the exact uploaded Git blob",
            )?;
            changes.push(json!({"path":path,"mode":mode,"type":"blob","sha":expected_sha}));
            uploaded.insert(expected_sha, (data.len(), sha(data)));
        }
        for (path, row) in &state.entries {
            if managed(path) && !files.contains_key(path) {
                ensure(path != "CNAME", "refusing to remove CNAME")?;
                changes.push(json!({"path":path,"mode":row["mode"],"type":row["type"],"sha":null}));
            }
        }
        if changes.is_empty() {
            return Ok(json!({"before":state.parent,"after":state.parent,"changed_paths":0}));
        }
        let tree = if name == "mathesis-papers.github.io" && changes.len() > PAGES_TREE_BATCH {
            create_pages_tree(self, name, &state, &changes, &uploaded)?
        } else {
            create_tree(
                self,
                name,
                &json!({"base_tree":state.tree,"tree":changes}),
                &uploaded,
                std::thread::sleep,
            )?
        };
        let commit = self
            .call(
                "POST",
                &format!("{prefix}/commits"),
                Some(&json!({"message":message,"tree":tree["sha"],"parents":[state.parent]})),
                false,
            )?
            .unwrap();
        self.call(
            "PATCH",
            &format!("{prefix}/refs/heads/{}", urlpart(&state.branch)),
            Some(&json!({"sha":commit["sha"],"force":false})),
            false,
        )?;
        Ok(json!({"before":state.parent,"after":commit["sha"],"changed_paths":changes.len()}))
    }
}

const GIT_OBJECT_RETRY_DELAYS: [u64; 3] = [1, 2, 4];
const PAGES_TREE_BATCH: usize = 128;

fn create_pages_tree<A: Api + ?Sized>(
    api: &mut A,
    repo: &str,
    state: &State,
    changes: &[Value],
    uploaded: &BTreeMap<String, (usize, String)>,
) -> Result<Value> {
    full_sha(&state.tree)?;
    // Removing old leaves first also covers a file becoming a directory or
    // a directory being replaced by a file. Intermediate trees stay unreferenced.
    let (deletions, upserts): (Vec<_>, Vec<_>) =
        changes.iter().partition(|change| change["sha"].is_null());
    let mut expected: BTreeMap<_, _> = state
        .entries
        .iter()
        .map(|(path, row)| (path.as_str(), row))
        .collect();
    let mut final_paths: std::collections::BTreeSet<_> = expected.keys().copied().collect();
    let mut changed_paths = std::collections::BTreeSet::new();
    for change in deletions.iter().chain(&upserts) {
        let path = s(&change["path"]);
        ensure(
            changed_paths.insert(path),
            "duplicate Pages Git tree change",
        )?;
        if change["sha"].is_null() {
            final_paths.remove(path);
        } else {
            final_paths.insert(path);
        }
    }
    ensure(
        final_paths.iter().all(|path| {
            path.match_indices('/')
                .all(|(separator, _)| !final_paths.contains(&path[..separator]))
        }),
        "Pages Git tree has a file and directory at the same path",
    )?;
    let mut tree = json!({"sha":state.tree});
    for batch in deletions
        .chunks(PAGES_TREE_BATCH)
        .chain(upserts.chunks(PAGES_TREE_BATCH))
    {
        tree = create_tree(
            api,
            repo,
            &json!({"base_tree":tree["sha"],"tree":batch}),
            uploaded,
            std::thread::sleep,
        )?;
        let oid = s(&tree["sha"]);
        full_sha(oid)?;
        for change in batch {
            let path = s(&change["path"]);
            if change["sha"].is_null() {
                expected.remove(path);
            } else {
                expected.insert(path, *change);
            }
        }
        let readback = api
            .call(
                "GET",
                &format!("/repos/{ORG}/{repo}/git/trees/{oid}?recursive=1"),
                None,
                false,
            )?
            .ok_or_else(|| Error::Invalid("missing Pages Git tree readback".into()))?;
        ensure(
            readback["sha"] == oid && readback["truncated"] == false,
            "Pages Git tree readback is incomplete or has a different object id",
        )?;
        let rows = readback["tree"]
            .as_array()
            .ok_or_else(|| Error::Invalid("missing Pages Git tree entries".into()))?;
        let mut seen = std::collections::BTreeSet::new();
        for row in rows.iter().filter(|row| row["type"] != "tree") {
            let path = s(&row["path"]);
            ensure(
                seen.insert(path)
                    && expected.get(path).is_some_and(|entry| {
                        ["type", "mode", "sha"]
                            .iter()
                            .all(|key| row[*key] == entry[*key])
                    }),
                "Pages Git tree readback contains unexpected or duplicate leaves",
            )?;
        }
        ensure(
            seen.len() == expected.len(),
            "Pages Git tree readback omits expected leaves",
        )?;
    }
    Ok(tree)
}

fn post_git_object<A: Api + ?Sized>(
    api: &mut A,
    path: &str,
    request: &Value,
    retries: &mut impl Iterator<Item = u64>,
    wait: &impl Fn(Duration),
) -> Result<Value> {
    loop {
        let error = match api.call("POST", path, Some(request), false) {
            Ok(object) => {
                return object
                    .ok_or_else(|| Error::Invalid("GitHub object receipt missing".into()));
            }
            Err(error) => error,
        };
        if !matches!(&error, Error::Http {
            service, method, path: endpoint, status: 500 | 502 | 503 | 504, ..
        } if service == "GitHub" && method == "POST"
            && ["/git/blobs", "/git/trees"].into_iter()
                .any(|suffix| path.ends_with(suffix) && endpoint.ends_with(suffix)))
        {
            return Err(error);
        }
        // The same request can only recreate the same content-addressed object.
        eprintln!("Git object creation: {error}");
        let Some(delay) = retries.next() else {
            return Err(error);
        };
        eprintln!("Git object retry for {path} in {delay}s");
        wait(Duration::from_secs(delay));
    }
}

fn create_tree<A: Api + ?Sized>(
    api: &mut A,
    repo: &str,
    request: &Value,
    uploaded: &BTreeMap<String, (usize, String)>,
    wait: impl Fn(Duration),
) -> Result<Value> {
    let path = format!("/repos/{ORG}/{repo}/git/trees");
    let mut retries = GIT_OBJECT_RETRY_DELAYS.into_iter();
    let mut post_tree = |api: &mut A| post_git_object(api, &path, request, &mut retries, &wait);
    let mut refusal = match post_tree(api) {
        Ok(tree) => return Ok(tree),
        Err(error) => error,
    };
    // A successful blob upload may precede visibility to Git's tree endpoint.
    // Only an exact refusal of a blob uploaded by this transaction qualifies.
    // Each retry sends the same tree body after an independent exact blob read.
    for (attempt, delay) in [1, 2, 4, 8].into_iter().enumerate() {
        let Error::GitTreeBlobUnavailable { sha: object, .. } = &refusal else {
            break;
        };
        let Some((expected_bytes, expected_digest)) = uploaded.get(object) else {
            break;
        };
        let attempt = attempt + 1;
        eprintln!("Git tree blob observation {attempt} for {repo}: {refusal}");
        wait(Duration::from_secs(delay));
        match api.blob(repo, &json!({"sha":object})) {
            Ok(bytes) => {
                ensure(
                    bytes.len() == *expected_bytes
                        && sha(&bytes) == *expected_digest
                        && blob_sha(&bytes) == *object,
                    "GitHub tree recovery blob differs from the uploaded bytes",
                )?;
                eprintln!("Git tree retry {attempt} for {repo}: exact uploaded blob verified");
            }
            Err(Error::Http { status: 404, .. }) => {
                eprintln!("Git tree blob observation {attempt} for {repo}: HTTP 404");
                continue;
            }
            Err(error) => return Err(error),
        }
        match post_tree(api) {
            Ok(tree) => {
                eprintln!("Git tree retry {attempt} for {repo}: accepted");
                return Ok(tree);
            }
            Err(error) => {
                eprintln!("Git tree retry {attempt} for {repo}: {error}");
                refusal = error;
            }
        }
    }
    Err(refusal)
}

#[cfg(test)]
mod tree_tests;

#[derive(Clone, Debug)]
pub struct State {
    pub branch: String,
    pub parent: String,
    pub tree: String,
    pub entries: BTreeMap<String, Value>,
}
pub struct Github {
    pub http: Http,
    token: String,
    base: String,
    app: Option<app::Installation>,
    core_token: Option<String>,
    core_app: Option<app::Installation>,
    core_routing: bool,
    verified_cores: std::collections::BTreeSet<u64>,
}
impl Github {
    pub fn new(token: String, base: &str) -> Result<Self> {
        let parsed = url::Url::parse(base)
            .map_err(|_| Error::Invalid("invalid GitHub API origin".into()))?;
        let loopback = parsed.scheme() == "http"
            && matches!(parsed.host_str(), Some("localhost" | "127.0.0.1"))
            && (parsed.path().is_empty() || parsed.path() == "/");
        ensure(
            (base == "https://api.github.com" || loopback)
                && parsed.username().is_empty()
                && parsed.password().is_none()
                && parsed.query().is_none()
                && parsed.fragment().is_none(),
            "API override must be loopback",
        )?;
        ensure(
            !token.is_empty() && !token.contains(['\r', '\n']),
            "missing GitHub credential",
        )?;
        Ok(Self {
            http: Http::new()?,
            token,
            base: base.trim_end_matches('/').into(),
            app: None,
            core_token: None,
            core_app: None,
            core_routing: false,
            verified_cores: Default::default(),
        })
    }
    pub fn environment() -> Result<Self> {
        let paper = optional_token("PUBLISHER_TOKEN")?;
        let core = optional_token("PUBLISHER_CORE_TOKEN")?;
        let mut github = Self::new(
            paper
                .clone()
                .or_else(|| core.clone())
                .unwrap_or_else(|| "unconfigured-transport".into()),
            "https://api.github.com",
        )?;
        github.token = paper.unwrap_or_default();
        github.app = app::Installation::environment()?;
        github.core_app = app::Installation::core_environment()?;
        github.core_token = core;
        github.core_routing = true;
        ensure(
            !github.token.is_empty()
                || github.app.is_some()
                || github.core_token.is_some()
                || github.core_app.is_some(),
            "missing publisher credential",
        )?;
        Ok(github)
    }
    pub(crate) fn engineering_environment(repository_id: u64) -> Result<Self> {
        let mut github = Self::new("unconfigured-transport".into(), "https://api.github.com")?;
        github.app = Some(app::Installation::engineering_environment(repository_id)?);
        github.token.clear();
        github.core_app = app::Installation::core_environment()?;
        github.core_token = optional_token("PUBLISHER_CORE_TOKEN")?;
        github.core_routing = true;
        Ok(github)
    }
    fn call_at(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        missing: bool,
        now: i64,
    ) -> Result<Option<Value>> {
        ensure(
            path.starts_with('/') && !path.starts_with("//"),
            "invalid API path",
        )?;
        if self.core_routing {
            if let Some(route) = routing::api_route(method, path, body)? {
                let core_token = if let Some(app) = &mut self.core_app {
                    app.token(&self.http, &self.base, now)?
                } else {
                    self.core_token.clone().ok_or_else(||Error::Dependency("transferred core repository requires its separate core publisher credential".into()))?
                };
                if !self.verified_cores.contains(&route.core.id) {
                    let info = self
                        .http
                        .request(
                            "GitHub",
                            "GET",
                            &format!("{}/repositories/{}", self.base, route.core.id),
                            Some(&core_token),
                            None,
                            None,
                            64 * 1024,
                            false,
                        )?
                        .ok_or_else(|| {
                            Error::Retryable("core provider identity unavailable".into())
                        })?;
                    let info: Value = serde_json::from_slice(&info)?;
                    ensure(
                        info["id"] == route.core.id
                            && info["full_name"] == route.core.current
                            && info["private"] == route.core.private
                            && info["archived"] == false,
                        "transferred core provider identity differs",
                    )?;
                    self.verified_cores.insert(route.core.id);
                }
                let token = if route.paper_destination {
                    if let Some(app) = &mut self.app {
                        self.token = app.token(&self.http, &self.base, now)?;
                    }
                    ensure(
                        !self.token.is_empty(),
                        "paper template generation requires its paper-owner credential",
                    )?;
                    self.token.clone()
                } else {
                    core_token
                };
                let bytes = body.map(|b| legacy_json(b, false, true).into_bytes());
                return self
                    .http
                    .request(
                        "GitHub",
                        method,
                        &format!("{}{}", self.base, route.path),
                        Some(&token),
                        bytes.as_deref(),
                        None,
                        128 * 1024 * 1024,
                        missing,
                    )?
                    .map(|d| {
                        if d.is_empty() {
                            Ok(json!({}))
                        } else {
                            Ok(serde_json::from_slice(&d)?)
                        }
                    })
                    .transpose();
            }
        }
        // Refresh before transport, including between blobs in a large paper.
        // Never replay a write after a 401 or an uncertain transport outcome.
        if let Some(app) = &mut self.app {
            self.token = app.token(&self.http, &self.base, now)?;
        }
        ensure(
            !self.token.is_empty(),
            "paper repository requires its paper publisher credential",
        )?;
        let bytes = body.map(|b| legacy_json(b, false, true).into_bytes());
        self.http
            .request(
                "GitHub",
                method,
                &format!("{}{path}", self.base),
                Some(&self.token),
                bytes.as_deref(),
                None,
                128 * 1024 * 1024,
                missing,
            )?
            .map(|d| {
                if d.is_empty() {
                    Ok(json!({}))
                } else {
                    Ok(serde_json::from_slice(&d)?)
                }
            })
            .transpose()
    }
}
impl Api for Github {
    fn publisher_app_actor(&mut self) -> Result<u64> {
        self.app
            .as_ref()
            .ok_or_else(|| {
                Error::Dependency("new paper protection requires publisher App credentials".into())
            })?
            .actor(&self.http, &self.base, chrono::Utc::now().timestamp())
    }
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        missing: bool,
    ) -> Result<Option<Value>> {
        self.call_at(method, path, body, missing, chrono::Utc::now().timestamp())
    }
}
/// Prefer an already-bound publication, and within each group prefer the
/// original whole parent, per-target parent, then any orphaned operation.
pub(crate) fn source_reservation_order(jobs: &[Value]) -> Vec<&Value> {
    let mut ordered: Vec<_> = jobs.iter().collect();
    ordered.sort_by_key(|job| {
        (
            !job["published_source"].is_object(),
            match s(&job["kind"]) {
                "mathesis.whole-paper-pipeline.v1" => 0,
                "mathesis.paper-pipeline.v1" => 1,
                "mathesis.paper-preparation.v1" => 2,
                _ => 3,
            },
        )
    });
    ordered
}
/// Exactly one optimistic Git ledger. Unknown checkpoint fields survive because
/// records remain JSON Values; sources are immutable and keyed by original IDs.
pub struct Ledger<'a> {
    pub api: &'a mut dyn Api,
    // One held-value baseline per path: first enumeration, explicit read, or
    // successful write. An incidental listing never supersedes that baseline.
    expected: BTreeMap<String, Option<String>>,
}
impl<'a> Ledger<'a> {
    pub fn new(api: &'a mut dyn Api, repository: &str) -> Result<Self> {
        ensure(
            repository == "production-state",
            "unexpected state repository",
        )?;
        ensure(
            api.repo(repository, false)?.unwrap()["private"] == true,
            "production state must remain private",
        )?;
        Ok(Self {
            api,
            expected: BTreeMap::new(),
        })
    }
    /// Explicit read/refresh: callers must replace their held value with these
    /// bytes before updating it. Unlike enumeration, this replaces its fence.
    pub fn get_bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        safe_path(path)?;
        let state = self.api.state("production-state")?;
        let row = state.entries.get(path);
        self.expected
            .insert(path.into(), row.map(|r| s(&r["sha"]).into()));
        row.map(|r| self.api.blob("production-state", r))
            .transpose()
    }
    /// Explicitly replace a held checkpoint and its baseline, retaining all
    /// opaque evidence from this read when reconciling the next transition.
    pub fn get(&mut self, key: &str) -> Result<Option<Value>> {
        safe_path(key)?;
        self.get_bytes(&format!("jobs/{key}.json"))?
            .map(|d| Ok(serde_json::from_slice(&d)?))
            .transpose()
    }
    /// Enumerate a current snapshot without refreshing previously held values'
    /// write fences. First observations remain writable; a changed, previously
    /// observed job requires an explicit get and reconciliation before saving.
    /// Nested capacity/cleanup/dedup scans must not authorize a stale overwrite.
    pub fn jobs(&mut self) -> Result<Vec<Value>> {
        let state = self.api.state("production-state")?;
        let jobs = self.jobs_at(&state)?;
        for (name, row) in &state.entries {
            if name.starts_with("jobs/") && name.ends_with(".json") {
                self.expected
                    .entry(name.clone())
                    .or_insert_with(|| Some(s(&row["sha"]).into()));
            }
        }
        Ok(jobs)
    }
    fn jobs_at(&mut self, state: &State) -> Result<Vec<Value>> {
        let mut jobs = Vec::new();
        for (name, row) in &state.entries {
            if name.starts_with("jobs/") && name.ends_with(".json") {
                jobs.push(serde_json::from_slice(
                    &self.api.blob("production-state", row)?,
                )?);
            }
        }
        Ok(jobs)
    }
    pub fn put(&mut self, state: &Value, files: BTreeMap<String, Vec<u8>>) -> Result<()> {
        safe_path(s(&state["key"]))?;
        let current = self.api.state("production-state")?;
        self.put_at(state, files, current)
    }
    fn put_at(
        &mut self,
        state: &Value,
        files: BTreeMap<String, Vec<u8>>,
        current: State,
    ) -> Result<()> {
        let key = s(&state["key"]);
        safe_path(key)?;
        let path = format!("jobs/{key}.json");
        self.put_checkpoint(
            &path,
            state,
            files,
            current,
            "Checkpoint exact-version material production",
        )
    }
    pub(crate) fn put_lean4human(
        &mut self,
        state: &Value,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<()> {
        let key = s(&state["externalKey"]);
        ensure(
            matches(r"^[a-f0-9]{64}$", key),
            "invalid external delivery key",
        )?;
        let prefix = format!("lean4human/{key}/");
        ensure(
            files
                .keys()
                .all(|path| path.starts_with(&prefix) && path != &format!("{prefix}state.json")),
            "delivery artifact outside original identity",
        )?;
        let current = self.api.state("production-state")?;
        self.put_checkpoint(
            &format!("{prefix}state.json"),
            state,
            files,
            current,
            "Checkpoint exact-source Lean4Human delivery",
        )
    }
    pub(crate) fn prepared_check(&mut self, key: &str) -> Result<Option<Value>> {
        ensure(
            matches(r"^[a-f0-9]{64}$", key),
            "invalid prepared check key",
        )?;
        self.get_bytes(&format!("prepared-checks/{key}.json"))?
            .map(|bytes| Ok(serde_json::from_slice(&bytes)?))
            .transpose()
    }
    /// Create or replace one statement check after reading it in this run.
    pub(crate) fn save_prepared_check(&mut self, key: &str, state: &Value) -> Result<()> {
        ensure(
            matches(r"^[a-f0-9]{64}$", key) && state["key"] == key,
            "prepared check identity differs",
        )?;
        let current = self.api.state("production-state")?;
        self.put_checkpoint(
            &format!("prepared-checks/{key}.json"),
            state,
            BTreeMap::new(),
            current,
            "Checkpoint prepared statement elaboration",
        )
    }
    pub(crate) fn engineering(&mut self, repository_id: u64) -> Result<Option<Value>> {
        ensure(repository_id > 0, "invalid engineering repository identity")?;
        self.get_bytes(&format!("engineering/{repository_id}.json"))?
            .map(|bytes| Ok(serde_json::from_slice(&bytes)?))
            .transpose()
    }
    pub(crate) fn save_engineering(&mut self, repository_id: u64, state: &Value) -> Result<()> {
        ensure(
            repository_id > 0 && state["intent"]["repository_id"] == repository_id,
            "engineering checkpoint repository identity differs",
        )?;
        let current = self.api.state("production-state")?;
        self.put_checkpoint(
            &format!("engineering/{repository_id}.json"),
            state,
            BTreeMap::new(),
            current,
            "Checkpoint existing paper engineering",
        )
    }
    fn put_checkpoint(
        &mut self,
        path: &str,
        state: &Value,
        mut files: BTreeMap<String, Vec<u8>>,
        current: State,
        message: &str,
    ) -> Result<()> {
        files.insert(path.to_owned(), packed(state));
        let actual = current.entries.get(path).map(|r| s(&r["sha"]).to_owned());
        ensure(
            self.expected.get(path) == Some(&actual),
            "production checkpoint advanced under another operator",
        )?;
        for (n, d) in &files {
            safe_path(n)?;
            if n != path {
                if let Some(r) = current.entries.get(n) {
                    ensure(
                        r["sha"] == blob_sha(d),
                        "refusing to replace immutable source artifact",
                    )?;
                }
            }
        }
        // Non-force ref updates accept the current commit itself. EVERY
        // competing data-changing transition must therefore produce sibling
        // commits, even with identical bytes, parent and GitHub timestamps.
        // In particular, saved local intents use save, not fresh admission,
        // to acquire launch ownership before touching their original logs.
        // Keep this discriminator ONLY in Git metadata: checkpoint, request,
        // provider/idempotency and immutable artifact identities stay intact.
        // Api::sync retains its byte-identical no-op behavior; a no-op does not
        // acquire exclusive transition ownership or authorize a fresh launch.
        let mut attempt = [0u8; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut attempt)
            .map_err(|_| Error::Dependency("ledger transition entropy unavailable".into()))?;
        let message = format!("{message}\n\nState transition: {}", sha(&attempt));
        self.api.sync(
            "production-state",
            &files,
            &|p| files.contains_key(p),
            &message,
            Some(current),
            &BTreeMap::new(),
        )?;
        self.expected
            .insert(path.to_owned(), Some(blob_sha(&files[path])));
        Ok(())
    }
    pub fn save(&mut self, state: &Value) -> Result<()> {
        self.put(state, BTreeMap::new())
    }
    /// Initialize only an absent checkpoint. Enumeration or another read must
    /// never turn a fresh intent into an authorized update of an existing job.
    pub fn create(&mut self, state: &Value) -> Result<()> {
        let key = s(&state["key"]);
        safe_path(key)?;
        self.expected.insert(format!("jobs/{key}.json"), None);
        self.save(state)
    }
    /// Reserve an edition and its first parent checkpoint from the same Git
    /// snapshot used as the conditional ref-update parent.
    pub(crate) fn reserve_source(
        &mut self,
        state: &Value,
        matches_original: &mut dyn FnMut(&Value) -> Result<bool>,
    ) -> Result<Option<Value>> {
        let key = s(&state["key"]);
        safe_path(key)?;
        let path = format!("jobs/{key}.json");
        let current = self.api.state("production-state")?;
        let jobs = self.jobs_at(&current)?;
        if let Some(existing) = jobs.iter().find(|job| job["key"] == key) {
            self.expected.insert(
                path,
                current
                    .entries
                    .get(&format!("jobs/{key}.json"))
                    .map(|row| s(&row["sha"]).to_owned()),
            );
            return Ok(Some(existing.clone()));
        }
        for original in source_reservation_order(&jobs) {
            if matches_original(original)? {
                return Ok(Some(original.clone()));
            }
        }
        self.expected.insert(path, None);
        self.put_at(state, BTreeMap::new(), current)?;
        Ok(None)
    }
    /// Adopt verified terminal local preparation evidence as a single snapshot.
    /// An existing path may hold only the identical original blob.
    #[cfg(feature = "pipeline")]
    pub(crate) fn adopt_prepared(
        &mut self,
        run: &Value,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Value> {
        let key = s(&run["key"]);
        ensure(
            matches(r"^[a-f0-9]{64}$", key)
                && run["phase"] == "prepared"
                && run["execution_backend"] == "local-codex"
                && files.contains_key(&format!("jobs/{key}.json")),
            "expected verified prepared rehearsal evidence",
        )?;
        let current = self.api.state("production-state")?;
        for original in self.jobs_at(&current)? {
            let original_key = s(&original["key"]);
            if !files.contains_key(&format!("jobs/{original_key}.json"))
                && crate::paper_targets::whole_source::reserved_by(run, &original)?
            {
                return Err(Error::Conflict(
                    "a different durable job already reserves the prepared edition".into(),
                ));
            }
        }
        for (path, bytes) in files {
            safe_path(path)?;
            ensure(
                matches(
                    r"^(jobs/[a-f0-9]{64}\.json|whole-paper/[a-f0-9]{64}/(plan|handoff)\.json|paper-sources/[a-f0-9]{64}/(proposal|audit|whole-paper-proposal|whole-paper-audit|finalized-proposal)\.json|paper-sources/[a-f0-9]{64}/(events\.jsonl|stderr\.log))$",
                    path,
                ),
                "prepared evidence path outside original ledger artifacts",
            )?;
            if let Some(entry) = current.entries.get(path) {
                ensure(
                    entry["sha"] == blob_sha(bytes),
                    "preserve differing original private ledger bytes",
                )?;
            }
        }
        self.api.sync(
            "production-state",
            files,
            &|path| files.contains_key(path),
            "Adopt exact completed paper preparation evidence",
            Some(current),
            &BTreeMap::new(),
        )
    }
    /// Reserve shared paid capacity and create the immutable first intent in
    /// one conditional ledger transition. Policy reads EVERY job from this
    /// exact Git snapshot, then selects the intent's original CMA workspace and
    /// provider origin; unclassified jobs still count conservatively. The same
    /// snapshot is the parent of the non-force ref update; never rebase this
    /// decision onto a newer head. A conflict/uncertain write authorizes no
    /// provider call: the caller must reread/recover the original checkpoint.
    pub fn admit(&mut self, state: &Value, capacity: u64) -> Result<bool> {
        let key = s(&state["key"]);
        safe_path(key)?;
        ensure(state["phase"] == "intent", "fresh paid intent required")?;
        let path = format!("jobs/{key}.json");
        let current = self.api.state("production-state")?;
        ensure(
            !current.entries.contains_key(&path),
            "production checkpoint advanced under another operator",
        )?;
        let jobs = self.jobs_at(&current)?;
        if admission_for(&jobs, capacity, state)? == 0 {
            return Ok(false);
        }
        self.expected.insert(path, None);
        self.put_at(state, BTreeMap::new(), current)?;
        Ok(true)
    }
}
