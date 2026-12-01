//! Consume the owning harness's authenticated location adapter. This module
//! checks caller bindings, not the Core continuity/owner-admission policy.
use super::*;
pub(crate) const CONTINUITY_PATH: &str = "lean/repository-continuity.json";

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(super) use tests::authenticated_fixture;

#[derive(Debug, Clone)]
pub(crate) struct RepositoryOrigin {
    current: String,
    origin: String,
    // Only resolve_with's authenticated adapter can supply this packet. Never
    // construct it from a feed, registry, alias map or contributor JSON.
    location: Option<Value>,
}

impl RepositoryOrigin {
    pub(super) fn strict(repo: &str) -> Self {
        Self {
            current: repo.into(),
            origin: repo.into(),
            location: None,
        }
    }

    fn resolve_with(
        requested: &str,
        manifest: &Value,
        provider: &Value,
        revision: &str,
        installed: Option<&[u8]>,
        authenticate: impl FnOnce(&str, &str) -> Result<Value>,
    ) -> Result<Self> {
        let current = s(&provider["full_name"]);
        ensure(repository(current), "invalid current paper repository")?;
        if manifest["repository"] == current && installed.is_none() {
            validate_repository_origin(requested, manifest)?;
            return Ok(Self::strict(current));
        }
        // paper-location owns same-provider ID, exact protected owner PR,
        // immutable continuity bytes, anchor and compare ancestry validation.
        // A missing command, credential or admission is a closed gate.
        let packet = authenticate(current, revision)?;
        let continuity = &packet["continuity"];
        let origin = s(&continuity["origin_repository"]);
        ensure(
            manifest["schema"] == "mathesis.paper-targets.v1"
                && repository(origin)
                && manifest["repository"] == origin
                && (requested == origin || requested == current)
                && (origin == current || continuity["current_repository"] == current)
                && installed.is_some_and(|bytes| {
                    packet["merged_continuity"]
                        .as_str()
                        .is_some_and(|value| bytes == value.as_bytes())
                })
                && packet["checked_revision"] == revision
                && packet["repository"]["full_name"] == current
                && provider["id"].as_u64().is_some_and(|id| id > 0)
                && packet["repository"]["id"] == provider["id"]
                && continuity["repository_id"] == provider["id"]
                && packet["repository"]["default_branch"] == manifest["branch"]
                && provider["default_branch"] == manifest["branch"],
            "authenticated paper location differs from this provider, registry or checked revision",
        )?;
        Ok(Self {
            current: current.into(),
            origin: origin.into(),
            location: Some(packet),
        })
    }

    pub(super) fn current(&self) -> &str {
        &self.current
    }

    pub(super) fn origin(&self) -> &str {
        &self.origin
    }

    pub(super) fn contains(&self, repo: &str) -> bool {
        repo == self.origin || repo == self.destination()
    }

    fn destination(&self) -> &str {
        self.location.as_ref().map_or(self.current(), |location| {
            s(&location["continuity"]["current_repository"])
        })
    }

    pub(super) fn provider_matches(&self, provider: &Value) -> bool {
        self.contains(s(&provider["full_name"]))
            && self
                .location
                .as_ref()
                .is_none_or(|location| provider["id"] == location["continuity"]["repository_id"])
    }

    pub(super) fn provider_url(&self, url: &Value, suffix: &str) -> bool {
        [self.origin(), self.destination()]
            .iter()
            .any(|repo| *url == format!("https://github.com/{repo}{suffix}"))
    }

    pub(super) fn release_repository(&self, release: &Value) -> Result<&str> {
        let suffix = format!("/releases/tag/{}", s(&release["tag_name"]));
        [self.origin(), self.destination()]
            .into_iter()
            .find(|repo| release["html_url"] == format!("https://github.com/{repo}{suffix}"))
            .ok_or_else(|| Error::Invalid("release belongs to another paper repository".into()))
    }

    pub(super) fn check_revision(&self, revision: &str) -> Result<()> {
        ensure(
            self.location
                .as_ref()
                .is_none_or(|location| location["checked_revision"] == revision),
            "active elaboration differs from authenticated location revision",
        )
    }

    pub(super) fn project(&self, row: &mut Value) -> Result<()> {
        if let Some(location) = &self.location {
            ensure(
                row["registry_revision"] == location["checked_revision"]
                    && row["identity"] == format!("{}/{}", self.origin, s(&row["id"])),
                "paper projection differs from authenticated origin or checked revision",
            )?;
            row["repository_url"] = json!(format!("https://github.com/{}", self.current));
            row["repository_location"] = location.clone();
        }
        Ok(())
    }

    pub(super) fn historical_event(&self, plan: &Value, event: &mut Value) -> Result<()> {
        if !plan["repository_continuity"].is_null() {
            let location = self.location.as_ref().ok_or_else(|| {
                Error::Invalid("original continuity plan needs authenticated location".into())
            })?;
            ensure(
                plan["repository_continuity"] == location["continuity"],
                "original proof plan differs from admitted repository continuity",
            )?;
            // Original v1 plans without continuity retain their original event
            // and input digest. Later plans require both actual repository IDs.
            event["repository"]["id"] = location["continuity"]["repository_id"].clone();
            event["pull_request"]["base"]["repo"]["id"] =
                location["continuity"]["repository_id"].clone();
        }
        Ok(())
    }
}

fn read_location(binary: &Path, token: &str, repo: &str, revision: &str) -> Result<Value> {
    read_location_using(binary, token, repo, revision, |_| {})
}

fn read_location_using(
    binary: &Path,
    token: &str,
    repo: &str,
    revision: &str,
    configure: impl FnOnce(&mut Command),
) -> Result<Value> {
    let temp = tempfile::tempdir()?;
    let output = temp.path().join("location.json");
    let mut command = Command::new(binary);
    command
        .args(["paper-location", repo, revision, local_path(&output)?])
        // The existing Gh adapter uses gh. Select only the scoped fact-reader
        // credential for this child; never fall back to a publisher/login token.
        .env("GH_TOKEN", token)
        .env("GH_HOST", "github.com")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_ENTERPRISE_TOKEN")
        .env_remove("GITHUB_ENTERPRISE_TOKEN")
        .env_remove("GH_DEBUG")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure(&mut command);
    let status = command.status()?;
    ensure(
        status.success(),
        "owning paper-location authentication unavailable or rejected; retain the original paper origin",
    )?;
    Ok(serde_json::from_slice(&read_cap(&output, CAP)?)?)
}

/// Shared discovery/publication pre-write boundary. Ordinary repositories never
/// invoke the location adapter; a migrated repository must authenticate afresh
/// at this exact provider revision, even when a sealed feed already has a packet.
pub(crate) fn authenticate_repository_origin(
    requested: &str,
    manifest: &Value,
    provider: &Value,
    revision: &str,
    installed: Option<&[u8]>,
) -> Result<RepositoryOrigin> {
    full_sha(revision)?;
    RepositoryOrigin::resolve_with(
        requested,
        manifest,
        provider,
        revision,
        installed,
        |repo, head| {
            let token = std::env::var(crate::github::PAPER_SOURCE_TOKEN).map_err(|_| {
                Error::Dependency(
                    "paper-location requires the scoped paper source credential".into(),
                )
            })?;
            // Reuse the existing credential validator without another transport.
            Http::new()?.with_paper_source_token(Some(token.clone()))?;
            read_location(&harness()?, &token, repo, head)
        },
    )
}
