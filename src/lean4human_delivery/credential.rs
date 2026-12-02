use crate::{common::*, github::Http};
use std::time::{Duration, Instant};

// Allow time for all three bounded HTTP read attempts and clock skew.
const REFRESH_MARGIN: Duration = Duration::from_secs(300);

pub(super) enum Credential {
    Static(String),
    Machine {
        client_id: String,
        client_secret: String,
        cached: Option<(String, Instant)>,
    },
}

impl Credential {
    pub(super) fn environment() -> Result<Self> {
        let values = [
            "MATHESIS_LEAN4HUMAN_NYXID_CLIENT_ID",
            "MATHESIS_LEAN4HUMAN_NYXID_CLIENT_SECRET",
            "MATHESIS_LEAN4HUMAN_NYXID_TOKEN",
        ]
        .map(|name| match std::env::var(name) {
            Ok(value) if value.is_empty() => Ok(None),
            Ok(value) => Ok(Some(value)),
            Err(std::env::VarError::NotPresent) => Ok(None),
            Err(_) => Err(Error::Invalid(
                "invalid Lean4Human credential encoding".into(),
            )),
        });
        let [id, secret, token] = values;
        Self::from_values(id?, secret?, token?)
    }

    fn from_values(
        id: Option<String>,
        secret: Option<String>,
        token: Option<String>,
    ) -> Result<Self> {
        match (id, secret, token) {
            (Some(client_id), Some(client_secret), _) => Ok(Self::Machine {
                client_id,
                client_secret,
                cached: None,
            }),
            (None, None, Some(token)) => Ok(Self::Static(token)),
            (None, None, None) => Err(Error::Dependency(
                "configured Lean4Human NyxID credential required".into(),
            )),
            _ => Err(Error::Invalid(
                "incomplete Lean4Human machine credentials".into(),
            )),
        }
    }

    pub(super) fn token(&mut self, http: &Http) -> Result<String> {
        self.token_with(Instant::now, |id, secret| {
            http.nyxid_machine_token(id, secret)
        })
    }

    fn token_with(
        &mut self,
        clock: impl Fn() -> Instant,
        issue: impl FnOnce(&str, &str) -> Result<Vec<u8>>,
    ) -> Result<String> {
        match self {
            Self::Static(token) => Ok(token.clone()),
            Self::Machine {
                client_id,
                client_secret,
                cached,
            } => {
                let started = clock();
                if let Some((token, expires)) = cached {
                    if expires.saturating_duration_since(started) > REFRESH_MARGIN {
                        return Ok(token.clone());
                    }
                }
                *cached = None;
                let bytes = issue(client_id, client_secret)?;
                let response: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| {
                    Error::Invalid("invalid Lean4Human machine token response".into())
                })?;
                let token = s(&response["access_token"]);
                ensure(
                    !token.is_empty()
                        && token.len() <= 16 * 1024
                        && token
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
                        && s(&response["token_type"]).eq_ignore_ascii_case("Bearer")
                        && s(&response["scope"]) == "proxy",
                    "invalid Lean4Human machine token response",
                )?;
                let expires = response["expires_in"]
                    .as_u64()
                    .and_then(|ttl| started.checked_add(Duration::from_secs(ttl)))
                    .ok_or_else(|| {
                        Error::Invalid("invalid Lean4Human machine token expiry".into())
                    })?;
                ensure(
                    expires.saturating_duration_since(clock()) > REFRESH_MARGIN,
                    "Lean4Human machine token expires too soon",
                )?;
                *cached = Some((token.into(), expires));
                Ok(token.into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn response(token: &str, ttl: u64) -> Vec<u8> {
        serde_json::to_vec(
            &json!({"access_token":token,"expires_in":ttl,"token_type":"Bearer","scope":"proxy"}),
        )
        .unwrap()
    }

    #[test]
    fn renewal_at_margin_with_no_stale_fallback() {
        let start = Instant::now();
        let mut credential = Credential::from_values(
            Some("fixture-id".into()),
            Some("fixture-secret".into()),
            Some("static".into()),
        )
        .unwrap();
        assert_eq!(
            credential
                .token_with(
                    || start,
                    |id, secret| {
                        assert_eq!(id, "fixture-id");
                        assert_eq!(secret, "fixture-secret");
                        Ok(response("old-token", 3600))
                    }
                )
                .unwrap(),
            "old-token"
        );
        assert_eq!(
            credential
                .token_with(
                    || start + Duration::from_secs(3299),
                    |_, _| panic!("unexpected mint")
                )
                .unwrap(),
            "old-token"
        );
        let refresh_time = start + Duration::from_secs(3300);
        assert!(credential
            .token_with(
                || refresh_time,
                |_, _| Err(Error::Retryable("fixture token unavailable".into()))
            )
            .is_err());
        assert_eq!(
            credential
                .token_with(|| refresh_time, |_, _| Ok(response("renewed-token", 3600)))
                .unwrap(),
            "renewed-token"
        );
    }

    #[test]
    fn credential_selection_and_invalid_expiry() {
        let start = Instant::now();
        let mut static_credential =
            Credential::from_values(None, None, Some("static".into())).unwrap();
        assert_eq!(
            static_credential
                .token_with(|| start, |_, _| panic!("unexpected mint"))
                .unwrap(),
            "static"
        );
        assert!(
            Credential::from_values(Some("fixture-id".into()), None, Some("static".into()))
                .is_err()
        );
        let mut machine = Credential::from_values(
            Some("fixture-id".into()),
            Some("fixture-secret".into()),
            None,
        )
        .unwrap();
        assert!(machine
            .token_with(|| start, |_, _| Ok(response("short-lived-token", 300)))
            .is_err());
        let error = machine
            .token_with(
                || start,
                |_, _| Ok(b"invalid secret-like response".to_vec()),
            )
            .unwrap_err();
        assert!(!error.to_string().contains("secret-like"));
    }
}
