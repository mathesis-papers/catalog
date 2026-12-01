//! Current intake and owner-operation navigation through the existing authority.
use super::*;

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
    authenticate_repository_origin_using(
        &Http::new()?,
        requested,
        manifest,
        provider,
        revision,
        installed,
    )
}

pub(crate) fn authenticate_repository_origin_using(
    http: &Http,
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
            let token = http
                .paper_source_reader()?
                .required_paper_source_credential()?;
            read_location(&harness()?, &token, repo, head)
        },
    )
}

/// Only navigation metadata uses gh's existing GitHub redirect handling. Its
/// returned name is a hint until paper-location checks the immutable provider
/// ID and protected continuity. No authenticated write uses this hint alone.
pub(crate) fn source_repository(http: &Http, requested: &str) -> Result<Value> {
    source_repository_using(http, requested, |_| {})
}

fn source_repository_using(
    http: &Http,
    requested: &str,
    configure: impl FnOnce(&mut Command),
) -> Result<Value> {
    ensure(repository(requested), "invalid paper repository lookup")?;
    let token = http.required_paper_source_credential()?;
    let mut command = Command::new("gh");
    command
        .args(["api", &format!("repos/{requested}")])
        .env("GH_TOKEN", token)
        .env("GH_HOST", "github.com")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_ENTERPRISE_TOKEN")
        .env_remove("GITHUB_ENTERPRISE_TOKEN")
        .env_remove("GH_DEBUG")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure(&mut command);
    let mut child = command.spawn()?;
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(CAP as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > CAP {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Error::Invalid(
            "paper repository metadata exceeds bound".into(),
        ));
    }
    ensure(
        child.wait()?.success(),
        "authenticated paper repository lookup failed",
    )?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// New local intakes use the immutable registry origin. Installed continuity is
/// only a navigation hint; the existing owning adapter must authenticate it.
pub(crate) fn intake_origin(
    requested: &str,
    manifest: &Value,
    revision: &str,
    installed: Option<&[u8]>,
) -> Result<RepositoryOrigin> {
    if installed.is_none() {
        validate_repository_origin(requested, manifest)?;
        return Ok(RepositoryOrigin::strict(requested));
    }
    let http = Http::new()?.paper_source_reader()?;
    // Enrollment precedes physical rename. Resolve an actual address rather
    // than assuming that the admitted destination already exists. The registry
    // origin is the only fallback; neither address grants authority by itself.
    let provider = source_repository(&http, requested).or_else(|error| {
        let original = s(&manifest["repository"]);
        if requested == original {
            Err(error)
        } else {
            source_repository(&http, original)
        }
    })?;
    authenticate_repository_origin_using(&http, requested, manifest, &provider, revision, installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn original_name_lookup_uses_only_source_credential_and_rejects_expired_or_missing_authentication(
    ) {
        let temp = tempfile::tempdir().unwrap();
        let gh = temp.path().join("gh");
        atomic(
            &gh,
            br#"#!/bin/sh
set -eu
[ "$*" = 'api repos/fixture/original' ]
[ "$GH_HOST" = github.com ]
[ -z "${GITHUB_TOKEN+x}" ]
[ -z "${GH_ENTERPRISE_TOKEN+x}" ]
[ -z "${GITHUB_ENTERPRISE_TOKEN+x}" ]
case "$GH_TOKEN" in
fixture-source) printf '%s' '{"id":123,"full_name":"fixture/current","default_branch":"main"}' ;;
fixture-expired) exit 71 ;;
*) exit 91 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
        let path = temp.path();
        let configure = |command: &mut Command| {
            command
                .env("PATH", path)
                .env("PUBLISHER_TOKEN", "fixture-unused-publisher");
        };
        let http = Http::new().unwrap();
        let reader = http
            .with_paper_source_token(Some("fixture-source".into()))
            .unwrap();
        for _ in 0..2 {
            assert_eq!(
                source_repository_using(&reader, "fixture/original", configure).unwrap()["id"],
                123
            );
        }
        let expired = http
            .with_paper_source_token(Some("fixture-expired".into()))
            .unwrap();
        assert!(source_repository_using(&expired, "fixture/original", configure).is_err());
        assert!(
            source_repository_using(&http, "fixture/original", |_| panic!(
                "missing source credential must fail before spawning gh"
            ))
            .is_err()
        );
        // Provider navigation alone never admits this new name for an intake.
        let registry =
            json!({"schema":"mathesis.paper-targets.v1","repository":"fixture/original"});
        assert!(intake_origin("fixture/current", &registry, &"a".repeat(40), None).is_err());
    }
}
