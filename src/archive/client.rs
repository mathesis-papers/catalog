//! Legacy Zenodo deposition API, with fixed origins and single-attempt writes.
//! Contract: https://developers.zenodo.org/ (create, new version, bucket upload,
//! publish). No secret is accepted through a CLI argument or query parameter.
use super::*;
use reqwest::{blocking::Client, redirect::Policy, Method};
use std::{io::Read, time::Duration};

const ORIGIN: &str = "https://zenodo.org";
pub struct Zenodo {
    client: Client,
    token: Option<String>,
}
impl Zenodo {
    pub fn environment() -> Result<Self> {
        let token = match std::env::var(TOKEN_ENV) {
            Ok(token) if token.is_empty() => None,
            Ok(token) => {
                ensure(
                    token.len() <= 4096
                        && token
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b)),
                    "invalid Zenodo credential",
                )?;
                Some(token)
            }
            Err(std::env::VarError::NotPresent) => None,
            Err(_) => return Err(Error::Invalid("invalid Zenodo credential".into())),
        };
        Ok(Self {
            client: Client::builder().redirect(Policy::none()).retry(reqwest::retry::never()).timeout(Duration::from_secs(120))
                .user_agent("MathesisCatalog/1.0 (+https://mathesis-omega-research.apps.chrono-ai.fun; contact@chrono-ai.fun)")
                .build().map_err(|_| Error::Dependency("Zenodo HTTP client setup failed".into()))?,
            token,
        })
    }
    fn request(
        &self,
        method: &str,
        url: &str,
        body: Option<&[u8]>,
        json: bool,
        cap: usize,
    ) -> Result<(u16, Vec<u8>)> {
        let parsed =
            url::Url::parse(url).map_err(|_| Error::Invalid("invalid Zenodo URL".into()))?;
        ensure(
            parsed.origin().ascii_serialization() == ORIGIN
                && parsed.username().is_empty()
                && parsed.password().is_none()
                && parsed.fragment().is_none()
                && !parsed.query_pairs().any(|(k, _)| k == "access_token")
                && !parsed.path().contains(".."),
            "Zenodo request left its fixed origin",
        )?;
        let token = self.token.as_deref().ok_or_else(|| {
            Error::Dependency("Zenodo archive credential is not configured".into())
        })?;
        let method = Method::from_bytes(method.as_bytes())
            .map_err(|_| Error::Invalid("invalid archive HTTP method".into()))?;
        let mutation = method != Method::GET;
        let mut request = self.client.request(method.clone(), url).bearer_auth(token);
        if let Some(body) = body {
            request = request
                .header(
                    "Content-Type",
                    if json {
                        "application/json"
                    } else {
                        "application/octet-stream"
                    },
                )
                .body(body.to_vec());
        }
        let mut response = request.send().map_err(|_| {
            if mutation {
                Error::Uncertain("Zenodo transport did not acknowledge the original request".into())
            } else {
                Error::Retryable("Zenodo read failed".into())
            }
        })?;
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        response
            .by_ref()
            .take(cap as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| {
                if mutation {
                    Error::Uncertain("Zenodo response was interrupted".into())
                } else {
                    Error::Retryable("Zenodo response read failed".into())
                }
            })?;
        if bytes.len() > cap {
            return Err(if mutation {
                Error::Uncertain("Zenodo mutation response exceeded bound".into())
            } else {
                Error::Invalid("Zenodo read response exceeded bound".into())
            });
        }
        if !(200..300).contains(&status) {
            return Err(Error::Http {
                service: "Zenodo".into(),
                method: method.to_string(),
                path: parsed.path().into(),
                status,
                code: None,
                field: None,
                diagnostic: format!(
                    "; response_sha256={}, response_bytes={}",
                    sha(&bytes),
                    bytes.len()
                ),
            });
        }
        Ok((status, bytes))
    }
}
pub(super) fn deposit_link(link: &str) -> Result<String> {
    let path = link
        .strip_prefix(ORIGIN)
        .ok_or_else(|| Error::Invalid("invalid original deposition link".into()))?;
    ensure(
        matches(r"^/api/deposit/depositions/[1-9][0-9]*/?$", path),
        "invalid original deposition link",
    )?;
    Ok(path.trim_end_matches('/').into())
}
pub(super) fn bucket_link(link: &str) -> Result<()> {
    ensure(
        matches(
            r"^https://zenodo\.org/api/files/[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$",
            link,
        ),
        "invalid original archive bucket",
    )
}
impl Registry for Zenodo {
    fn configured(&self) -> bool {
        self.token.is_some()
    }
    fn json(&mut self, method: &str, path: &str, body: Option<&Value>) -> Result<Receipt> {
        let valid_read = method == "GET"
            && (matches(r"^/api/deposit/depositions/[1-9][0-9]*$", path)
                || path.starts_with("/api/deposit/depositions?q="));
        let valid_write = match method {
            "POST" => {
                path == "/api/deposit/depositions"
                    || matches(
                        r"^/api/deposit/depositions/[1-9][0-9]*/actions/(newversion|publish)$",
                        path,
                    )
            }
            "PUT" => matches(r"^/api/deposit/depositions/[1-9][0-9]*$", path),
            _ => false,
        };
        ensure(
            valid_read || valid_write,
            "unsupported archive registry request",
        )?;
        let request = body.map(packed);
        let (status, bytes) = self.request(
            method,
            &format!("{ORIGIN}{path}"),
            request.as_deref(),
            true,
            CAP,
        )?;
        let parsed = serde_json::from_slice(&bytes).map_err(|_| {
            if method == "GET" {
                Error::Invalid("invalid bounded Zenodo JSON read".into())
            } else {
                Error::Uncertain("Zenodo mutation returned invalid JSON".into())
            }
        })?;
        Ok(Receipt {
            body: parsed,
            status,
            sha256: sha(&bytes),
            bytes: bytes.len(),
        })
    }
    fn upload(&mut self, bucket: &str, name: &str, bytes: &[u8]) -> Result<Receipt> {
        bucket_link(bucket)?;
        ensure(
            matches!(
                name,
                "paper.pdf" | "source.archive" | "mathesis-archive.json"
            ) && bytes.len() <= FILE_CAP,
            "invalid frozen archive upload",
        )?;
        let (status, response) =
            self.request("PUT", &format!("{bucket}/{name}"), Some(bytes), false, CAP)?;
        // A bounded successful response acknowledges PUT. Independent GET of
        // the same bucket key establishes bytes before publication.
        Ok(Receipt {
            body: Value::Null,
            status,
            sha256: sha(&response),
            bytes: response.len(),
        })
    }
    fn file(&mut self, url: &str, cap: usize) -> Result<Vec<u8>> {
        let (bucket, name) = url
            .rsplit_once('/')
            .ok_or_else(|| Error::Invalid("invalid archive file URL".into()))?;
        bucket_link(bucket)?;
        ensure(
            matches!(
                name,
                "paper.pdf" | "source.archive" | "mathesis-archive.json"
            ) && cap <= FILE_CAP,
            "invalid original archive file",
        )?;
        self.request("GET", url, None, false, cap)
            .map(|(_, bytes)| bytes)
    }
}
