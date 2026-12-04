//! Short-lived installation credentials with explicit caller permissions.
use super::Http;
use crate::common::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::{
    rand::SystemRandom,
    signature::{RsaKeyPair, RSA_PKCS1_SHA256},
};
use serde_json::{json, Value};

// Covers the worst-case read: three 60-second attempts plus backoff. Writes
// still get one attempt; renewal never turns a write into an opaque retry.
const REFRESH_MARGIN: i64 = 300;

pub(super) struct Installation {
    app_id: String,
    installation_id: String,
    key: RsaKeyPair,
    permissions: Value,
    cached: Option<(String, i64)>,
    repository_ids: Option<Vec<u64>>,
}
impl Installation {
    pub(super) fn engineering_environment(repository_id: u64) -> Result<Self> {
        let [app, installation, key] = [
            "PUBLISHER_APP_ID",
            "PUBLISHER_APP_INSTALLATION_ID",
            "PUBLISHER_APP_PRIVATE_KEY",
        ]
        .map(|name| {
            std::env::var(name).map_err(|_| {
                Error::Invalid("missing selected paper engineering App credential".into())
            })
        });
        ensure(repository_id > 0, "invalid engineering provider identity")?;
        let mut scoped = Self::with_permissions(
            &app?,
            &installation?,
            &key?,
            json!({"administration":"write","contents":"write","pull_requests":"write","workflows":"write","actions":"read"}),
        )?;
        scoped.repository_ids = Some(vec![repository_id]);
        Ok(scoped)
    }
    pub(super) fn environment() -> Result<Option<Self>> {
        let names = [
            "PUBLISHER_APP_ID",
            "PUBLISHER_APP_INSTALLATION_ID",
            "PUBLISHER_APP_PRIVATE_KEY",
        ];
        let values: Vec<_> = names.iter().map(std::env::var).collect();
        if values
            .iter()
            .all(|v| matches!(v, Err(std::env::VarError::NotPresent)))
        {
            return Ok(None); // existing static-token callers keep their contract
        }
        let values: Vec<_> = values
            .into_iter()
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| Error::Invalid("incomplete publisher App credentials".into()))?;
        let issues = match std::env::var("PUBLISHER_ISSUES").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => {
                return Err(Error::Invalid(
                    "missing publisher App permission selection".into(),
                ))
            }
        };
        Self::new(&values[0], &values[1], &values[2], issues).map(Some)
    }
    pub(super) fn paper_source_environment() -> Result<Option<Self>> {
        let values = [
            "MATHESIS_PAPER_SOURCE_APP_ID",
            "MATHESIS_PAPER_SOURCE_APP_INSTALLATION_ID",
            "MATHESIS_PAPER_SOURCE_APP_PRIVATE_KEY",
        ]
        .map(std::env::var);
        Self::source_values(values)
    }
    pub(super) fn core_environment() -> Result<Option<Self>> {
        let values = [
            "PUBLISHER_CORE_APP_ID",
            "PUBLISHER_CORE_APP_INSTALLATION_ID",
            "PUBLISHER_CORE_APP_PRIVATE_KEY",
        ]
        .map(std::env::var);
        if values.iter().all(|v| {
            matches!(v, Err(std::env::VarError::NotPresent)) || matches!(v,Ok(s)if s.is_empty())
        }) {
            return Ok(None);
        }
        let values: Vec<_> = values
            .into_iter()
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| Error::Invalid("incomplete core publisher App credentials".into()))?;
        let profile = std::env::var("PUBLISHER_CORE_PROFILE")
            .map_err(|_| Error::Invalid("missing core publisher App permission profile".into()))?;
        Self::core(&values[0], &values[1], &values[2], &profile).map(Some)
    }
    fn core(app_id: &str, installation_id: &str, pem: &str, profile: &str) -> Result<Self> {
        let (permissions, ids) = match profile {
            "state" => (json!({"contents":"write"}), vec![1464303124]),
            "material" => (json!({"contents":"write"}), vec![1455219990, 1464303124]),
            // Upstream request curation: its private ledger and the public
            // `curation/` inventory only. No pull-request or contribute access.
            "curation" => (json!({"contents":"write"}), vec![1456642364, 1464303124]),
            "publisher" => (
                json!({"contents":"write","pull_requests":"read"}),
                super::routing::CORES.iter().map(|r| r.id).collect(),
            ),
            _ => return Err(Error::Invalid(
                "core publisher App requires the state, material, curation or publisher permission profile"
                    .into(),
            )),
        };
        let mut installation = Self::with_permissions(app_id, installation_id, pem, permissions)?;
        installation.repository_ids = Some(ids);
        Ok(installation)
    }
    pub(super) fn core_source_environment() -> Result<Option<Self>> {
        let values = [
            "MATHESIS_CORE_SOURCE_APP_ID",
            "MATHESIS_CORE_SOURCE_APP_INSTALLATION_ID",
            "MATHESIS_CORE_SOURCE_APP_PRIVATE_KEY",
        ]
        .map(std::env::var);
        if values.iter().all(|v| {
            matches!(v, Err(std::env::VarError::NotPresent)) || matches!(v,Ok(s)if s.is_empty())
        }) {
            return Ok(None);
        }
        let values: Vec<_> = values
            .into_iter()
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| Error::Invalid("incomplete core source App credentials".into()))?;
        Self::core_source(&values[0], &values[1], &values[2]).map(Some)
    }
    fn core_source(app_id: &str, installation_id: &str, pem: &str) -> Result<Self> {
        let mut installation = Self::source(app_id, installation_id, pem)?;
        installation.repository_ids = Some(
            super::routing::CORES
                .iter()
                .filter(|r| !r.private)
                .map(|r| r.id)
                .collect(),
        );
        Ok(installation)
    }
    fn source_values(
        values: [std::result::Result<String, std::env::VarError>; 3],
    ) -> Result<Option<Self>> {
        if values.iter().all(|v| {
            matches!(v, Err(std::env::VarError::NotPresent))
                || matches!(v, Ok(value) if value.is_empty())
        }) {
            return Ok(None);
        }
        let values: Vec<_> = values
            .into_iter()
            .collect::<std::result::Result<_, _>>()
            .map_err(|_| Error::Invalid("incomplete paper source App credentials".into()))?;
        Self::source(&values[0], &values[1], &values[2]).map(Some)
    }
    fn source(app_id: &str, installation_id: &str, pem: &str) -> Result<Self> {
        Self::with_permissions(app_id, installation_id, pem, json!({"contents":"read"}))
    }
    fn new(app_id: &str, installation_id: &str, pem: &str, issues: bool) -> Result<Self> {
        let mut permissions = json!({"administration":"write","contents":"write","pull_requests":"write","pages":"write","workflows":"write"});
        if issues {
            permissions["issues"] = json!("write");
        }
        Self::with_permissions(app_id, installation_id, pem, permissions)
    }
    fn with_permissions(
        app_id: &str,
        installation_id: &str,
        pem: &str,
        permissions: Value,
    ) -> Result<Self> {
        for id in [app_id, installation_id] {
            ensure(
                id.parse::<u64>().is_ok_and(|n| n > 0),
                "invalid publisher App identity",
            )?;
        }
        // GitHub supplies PKCS#1 PEM; also accept standard unencrypted PKCS#8.
        let pem = pem.trim();
        let (begin, end, pkcs8) = if pem.starts_with("-----BEGIN RSA PRIVATE KEY-----") {
            (
                "-----BEGIN RSA PRIVATE KEY-----",
                "-----END RSA PRIVATE KEY-----",
                false,
            )
        } else {
            (
                "-----BEGIN PRIVATE KEY-----",
                "-----END PRIVATE KEY-----",
                true,
            )
        };
        let encoded = pem
            .strip_prefix(begin)
            .and_then(|v| v.strip_suffix(end))
            .ok_or_else(|| Error::Invalid("invalid publisher App private key".into()))?;
        let encoded: String = encoded
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let der = unb64(&encoded)
            .map_err(|_| Error::Invalid("invalid publisher App private key".into()))?;
        let key = if pkcs8 {
            RsaKeyPair::from_pkcs8(&der)
        } else {
            RsaKeyPair::from_der(&der)
        }
        .map_err(|_| Error::Invalid("invalid publisher App private key".into()))?;
        Ok(Self {
            app_id: app_id.into(),
            installation_id: installation_id.into(),
            key,
            permissions,
            cached: None,
            repository_ids: None,
        })
    }
    fn jwt(&self, now: i64) -> Result<String> {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let claims = URL_SAFE_NO_PAD.encode(packed(
            &json!({"iat":now-60,"exp":now+540,"iss":self.app_id}),
        ));
        let message = format!("{header}.{claims}");
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                message.as_bytes(),
                &mut signature,
            )
            .map_err(|_| Error::Invalid("publisher App signing failed".into()))?;
        Ok(format!("{message}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
    pub(super) fn actor(&self, http: &Http, base: &str, now: i64) -> Result<u64> {
        let response = http
            .request(
                "GitHub",
                "GET",
                &format!("{base}/app"),
                Some(&self.jwt(now)?),
                None,
                None,
                64 * 1024,
                false,
            )?
            .ok_or_else(|| Error::Invalid("missing authenticated publisher App response".into()))?;
        let app: Value = serde_json::from_slice(&response)
            .map_err(|_| Error::Invalid("invalid authenticated publisher App response".into()))?;
        let actor = app["id"].as_u64().filter(|id| *id > 0).ok_or_else(|| {
            Error::Invalid("authenticated publisher App has no actor identity".into())
        })?;
        ensure(
            actor.to_string() == self.app_id,
            "authenticated publisher App identity differs from the signed issuer",
        )?;
        Ok(actor)
    }
    pub(super) fn token(&mut self, http: &Http, base: &str, now: i64) -> Result<String> {
        if let Some((token, expires)) = &self.cached {
            if *expires > now + REFRESH_MARGIN {
                return Ok(token.clone());
            }
        }
        let mut request = json!({"permissions":self.permissions});
        if let Some(ids) = &self.repository_ids {
            request["repository_ids"] = json!(ids);
        }
        let body = packed(&request);
        // Paper profiles retain their existing organization scope, including new
        // paper repositories. Core profiles restrict the mint to original IDs.
        let response = http
            .request(
                "GitHub",
                "POST",
                &format!(
                    "{base}/app/installations/{}/access_tokens",
                    self.installation_id
                ),
                Some(&self.jwt(now)?),
                Some(&body),
                None,
                64 * 1024,
                false,
            )?
            .ok_or_else(|| Error::Invalid("missing publisher App token response".into()))?;
        let response: Value = serde_json::from_slice(&response)
            .map_err(|_| Error::Invalid("invalid publisher App token response".into()))?;
        let token = s(&response["token"]);
        ensure(
            !token.is_empty()
                && token.len() <= 4096
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b)),
            "invalid publisher App token response",
        )?;
        let expires = chrono::DateTime::parse_from_rfc3339(s(&response["expires_at"]))
            .map_err(|_| Error::Invalid("invalid publisher App token expiry".into()))?
            .timestamp();
        ensure(
            expires > now + REFRESH_MARGIN,
            "publisher App token expires too soon",
        )?;
        self.cached = Some((token.into(), expires));
        Ok(token.into())
    }
}

#[cfg(test)]
mod tests;
