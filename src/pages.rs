use crate::{
    common::*,
    github::{Http, SITE},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::Write,
    process::{Command, Stdio},
    time::Duration,
};
pub trait PagesApi {
    fn call(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<Value>;
    fn oidc(&mut self, environment: &BTreeMap<String, String>) -> Result<String>;
    fn pause(&mut self, seconds: u64);
}
pub struct GhPages;
impl PagesApi for GhPages {
    fn call(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<Value> {
        let mut c = Command::new("gh");
        c.args(["api", "--method", method, path])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if body.is_some() {
            c.args(["--input", "-"]).stdin(Stdio::piped());
        }
        let mut child = c.spawn()?;
        if let Some(b) = body {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(&serde_json::to_vec(b)?)?
        }
        let o = child.wait_with_output()?;
        if !o.status.success() {
            return Err(if method == "GET" {
                Error::Retryable("Pages read failed".into())
            } else {
                Error::Uncertain(
                    "Pages POST failed; retain this run and artifact for reconciliation".into(),
                )
            });
        }
        Ok(serde_json::from_slice(&o.stdout)?)
    }
    fn oidc(&mut self, e: &BTreeMap<String, String>) -> Result<String> {
        let url = e
            .get("ACTIONS_ID_TOKEN_REQUEST_URL")
            .ok_or_else(|| Error::Invalid("missing OIDC endpoint".into()))?;
        ensure(url.starts_with("https://"), "OIDC requires HTTPS")?;
        let t = e
            .get("ACTIONS_ID_TOKEN_REQUEST_TOKEN")
            .ok_or_else(|| Error::Invalid("missing OIDC request token".into()))?;
        let d = Http::new()?
            .request("OIDC", "GET", url, Some(t), None, None, 1024 * 1024, false)?
            .unwrap();
        let v: Value = serde_json::from_slice(&d)?;
        ensure(!s(&v["value"]).is_empty(), "missing OIDC token")?;
        Ok(s(&v["value"]).into())
    }
    fn pause(&mut self, seconds: u64) {
        std::thread::sleep(Duration::from_secs(seconds))
    }
}
pub fn deploy(e: &BTreeMap<String, String>, api: &mut dyn PagesApi) -> Result<Value> {
    let get = |k: &str| {
        e.get(k)
            .cloned()
            .ok_or_else(|| Error::Invalid(format!("missing {k}")))
    };
    let repository = get("GITHUB_REPOSITORY")?;
    let source = get("GITHUB_SHA")?;
    let run = get("GITHUB_RUN_ID")?;
    let artifact = get("ARTIFACT_ID")?;
    let name = get("ARTIFACT_NAME")?;
    ensure(
        matches(r"^mathesis-papers/[A-Za-z0-9._-]+$", &repository)
            && matches(r"^[0-9]+$", &run)
            && matches(r"^[0-9]+$", &artifact),
        "invalid deployment identity",
    )?;
    full_sha(&source)?;
    let prefix = format!("repos/{repository}");
    let mut found = None;
    for _ in 0..18 {
        let listing = api.call(
            "GET",
            &format!("{prefix}/actions/runs/{run}/artifacts?per_page=100"),
            None,
        )?;
        let rows: Vec<_> = arr(&listing["artifacts"])
            .iter()
            .filter(|r| r["id"].as_u64().map(|n| n.to_string()).as_deref() == Some(&artifact))
            .collect();
        ensure(rows.len() <= 1, "duplicate artifact")?;
        if let Some(r) = rows.first() {
            found = Some((*r).clone());
            break;
        }
        api.pause(5)
    }
    let row = found.ok_or_else(|| {
        Error::Retryable("uploaded artifact not visible; no deployment submitted".into())
    })?;
    ensure(
        row["name"] == name
            && row["expired"] == false
            && row["workflow_run"]["id"]
                .as_u64()
                .map(|n| n.to_string())
                .as_deref()
                == Some(&run)
            && row["workflow_run"]["head_sha"] == source,
        "artifact belongs to another run or source",
    )?;
    let token = api.oidc(e)?;
    let receipt=api.call("POST",&format!("{prefix}/pages/deployments"),Some(&json!({"artifact_id":artifact.parse::<u64>().map_err(|_|Error::Invalid("artifact ID overflow".into()))?,"pages_build_version":source,"oidc_token":token})))?;
    let id = receipt["id"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| receipt["id"].as_u64().map(|n| n.to_string()))
        .unwrap_or_else(|| {
            s(&receipt["status_url"])
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(&source)
                .into()
        });
    ensure(
        matches(r"^[A-Za-z0-9_-]+$", &id),
        "invalid Pages deployment ID",
    )?;
    for _ in 0..90 {
        let status = api.call("GET", &format!("{prefix}/pages/deployments/{id}"), None)?;
        if status["status"] == "succeed" {
            let address = receipt["page_url"]
                .as_str()
                .or_else(|| receipt["pages_url"].as_str())
                .ok_or_else(|| Error::Invalid("missing Pages URL".into()))?;
            let url =
                url::Url::parse(address).map_err(|_| Error::Invalid("invalid Pages URL".into()))?;
            let slug = repository.split('/').nth(1).unwrap();
            ensure(
                matches!(url.scheme(), "https" | "http")
                    && url.host_str() == Some("papers.trureturing.org")
                    && url.path().trim_end_matches('/') == format!("/{slug}")
                    && url.query().is_none()
                    && url.fragment().is_none()
                    && url.username().is_empty(),
                "unregistered Pages URL",
            )?;
            return Ok(json!({"deployment_id":id,"page_url":format!("{SITE}/{slug}/")}));
        }
        ensure(
            !s(&status["status"]).is_empty()
                && !matches!(
                    s(&status["status"]),
                    "deployment_failed"
                        | "deployment_content_failed"
                        | "deployment_cancelled"
                        | "deployment_lost"
                ),
            format!("Pages deployment failed; inspect original {id}"),
        )?;
        api.pause(5)
    }
    Err(Error::Retryable(format!(
        "Pages deployment pending; inspect original {id}"
    )))
}
