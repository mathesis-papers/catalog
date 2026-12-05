//! Read-only projection of opted-in paper repositories into the catalog.
use crate::{
    common::*,
    github::{Http, ORG},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

pub const FEED: &str = "paper-targets-index.json";
pub(crate) const REGISTRY: &str = "lean/targets.json";
const WORKFLOW: &str = ".github/workflows/paper-proof.yml";
const CAP: usize = 32 * 1024 * 1024;

#[cfg(test)]
mod auth_tests;
mod elaboration_retention;
pub(crate) mod feed;
#[cfg(test)]
mod history_tests;
pub(crate) mod location;
pub(crate) mod prepared_lifecycle;
mod proof_lineage;
mod source_admission;
pub(crate) mod whole_source;
use location::RepositoryOrigin;
pub(crate) use location::CONTINUITY_PATH;

/// Address aliases do not authorize reassignment of authenticated paper proof
/// origins. Also used by publication before changing an enrolled paper's tree.
pub(crate) fn validate_repository_origin(repo: &str, manifest: &Value) -> Result<()> {
    ensure(
        manifest["schema"] == "mathesis.paper-targets.v1" && manifest["repository"] == repo,
        "paper registry origin differs; repository aliases cannot migrate paper-owned admission, CI or receipts",
    )
}

fn repository(value: &str) -> bool {
    matches(
        r"^[A-Za-z0-9][A-Za-z0-9-]{0,99}/[A-Za-z0-9_][A-Za-z0-9._-]{0,99}$",
        value,
    )
}
fn hash(value: &Value) -> bool {
    matches(r"^[0-9a-f]{64}$", s(value))
}

fn exact_statement(original: &Value, current: &Value) -> bool {
    original.is_object()
        && current.is_object()
        && ["kind", "source", "target_digest", "request_alias"]
            .iter()
            .all(|field| original[*field] == current[*field])
}
fn revision(value: &Value) -> bool {
    full_sha(s(value)).is_ok()
}

/// Only identifies a negative hold group. The release still has to pass every
/// authentication and original-plan check before it can supply proof evidence.
fn proof_release_pr(release: &Value) -> Option<u64> {
    let tag = release["tag_name"].as_str()?;
    let (number, head) = tag.strip_prefix("paper-proof-pr-")?.split_once('-')?;
    let number = number.parse::<u64>().ok().filter(|n| *n > 0)?;
    (full_sha(head).is_ok() && tag == format!("paper-proof-pr-{number}-{head}")).then_some(number)
}
fn text(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|v| !v.trim().is_empty() && v.len() <= 30_000)
}
pub(crate) fn path_url(path: &str) -> String {
    path.split('/').map(urlpart).collect::<Vec<_>>().join("/")
}

/// An explicit association supplied by the paper's published archive wins over
/// the generated repository name. External owners keep their own repositories.
fn discovered_repository(work: &Value, mapping: &Value) -> Option<String> {
    if let Some(url) = work["repository_url"].as_str() {
        let name = url
            .strip_prefix("https://github.com/")?
            .trim_end_matches('/');
        return repository(name).then(|| name.to_owned());
    }
    let name = format!("{ORG}/{}", s(&mapping[s(&work["work"])]));
    repository(&name).then_some(name)
}

fn discovery_candidates(work: &Value, mapping: &Value) -> Vec<String> {
    let Some(associated) = discovered_repository(work, mapping) else {
        return vec![];
    };
    let mut candidates = vec![associated.clone()];
    // The durable mapping is a location hint only. The archive association
    // must still match the authenticated immutable origin. No redirect grants
    // identity, and an external author's explicit repository stays primary.
    let mapped = format!("{ORG}/{}", s(&mapping[s(&work["work"])]));
    if associated.split_once('/').map(|v| v.0) == Some(ORG)
        && mapped != associated
        && repository(&mapped)
    {
        candidates.push(mapped);
    }
    candidates
}

fn public_get(http: &Http, url: &str, cap: usize) -> Result<Option<Vec<u8>>> {
    #[cfg(test)]
    let url = &caller_tests::public_url(url);
    http.request("public", "GET", url, None, None, None, cap, true)
}
fn api(http: &Http, repo: &str, path: &str) -> Result<Value> {
    let root = format!("https://api.github.com/repos/{repo}");
    let url = if path.is_empty() {
        root
    } else {
        format!("{root}/{path}")
    };
    http.paper_source_json(&url, CAP)
}
pub(crate) fn raw(http: &Http, repo: &str, commit: &str, path: &str) -> Result<Option<Vec<u8>>> {
    public_get(
        http,
        &format!(
            "https://raw.githubusercontent.com/{repo}/{}/{path}",
            urlpart(commit)
        ),
        CAP,
    )
}
/// Form one exportable source packet from the independently checked catalog row.
/// The exact current registry, source member, target and original native packets
/// must remain available and retain their admitted content digests.
pub(crate) fn delivery_packet(root: &Path, catalog: &Path, identity: &str) -> Result<Value> {
    let document = feed::read(&catalog.join(FEED))?;
    let row = feed::Feed::new(&document)?
        .target(identity)?
        .ok_or_else(|| Error::Invalid("source target missing".into()))?;
    let row = &row;
    ensure(
        row["state"] == "ready" && arr(&row["proofs"]).is_empty(),
        "source target must currently await proof",
    )?;
    let works = read(&catalog.join("works.json"))?;
    let matching: Vec<_> = arr(&works["works"])
        .iter()
        .filter(|work| work["work"] == row["work"])
        .collect();
    ensure(matching.len() == 1, "source work missing or duplicated")?;
    let work = matching[0];
    ensure(
        same_version(&work["current_version"], &row["version"])
            && work["source"]["sha256"] == row["source_sha256"]
            && work["license"] == "CC-BY-4.0",
        "current source edition or explicit export license differs",
    )?;
    let requested = s(&row["repository_url"])
        .strip_prefix("https://github.com/")
        .filter(|repo| repository(repo))
        .ok_or_else(|| Error::Invalid("invalid source repository".into()))?;
    let revision = s(&row["registry_revision"]);
    full_sha(revision)?;
    let id = s(&row["id"]);
    ensure(matches(r"^[A-Za-z0-9_-]{1,100}$", id), "invalid target id")?;
    let http = Http::new()?.paper_source_reader()?;
    // Only metadata lookup follows the provider's former address. Read exact
    // artifacts at the returned current address, and authenticate continuity
    // before treating it as the original paper's source.
    let info = match api(&http, requested, "") {
        Err(Error::Http {
            status: 301 | 302 | 307 | 308,
            ..
        }) => location::source_repository(&http, requested)?,
        result => result?,
    };
    let repo = s(&info["full_name"]);
    ensure(repository(repo), "invalid current source repository")?;
    let repository_url = format!("https://github.com/{repo}");
    let pinned = |revision: &str, path: &str| -> Result<Vec<u8>> {
        full_sha(revision)?;
        safe_path(path)?;
        raw(&http, repo, revision, &path_url(path))?
            .ok_or_else(|| Error::Dependency("source delivery artifact missing".into()))
    };
    let registry_bytes = pinned(revision, REGISTRY)?;
    ensure(
        sha(&registry_bytes) == row["registry_sha256"],
        "registry digest differs",
    )?;
    let manifest: Value = serde_json::from_slice(&registry_bytes)?;
    let original_repo = s(&manifest["repository"]);
    ensure(
        repository(original_repo)
            && identity == format!("{original_repo}/{id}")
            && manifest["harness_revision"] == row["harness_revision"]
            && manifest["environment"] == row["environment"],
        "original target identity differs",
    )?;
    ensure(
        info["private"] == false
            && info["archived"] == false
            && info["default_branch"] == manifest["branch"],
        "source repository is no longer publicly eligible",
    )?;
    let branch = s(&manifest["branch"]);
    let current = api(&http, repo, &format!("branches/{}", urlpart(branch)))?;
    let current_head = s(&current["commit"]["sha"]);
    full_sha(current_head)?;
    let installed = raw(&http, repo, revision, CONTINUITY_PATH)?;
    let origin = location::authenticate_repository_origin_using(
        &http,
        requested,
        &manifest,
        &info,
        revision,
        installed.as_deref(),
    )?;
    ensure(
        origin.origin() == original_repo && origin.current() == repo,
        "delivery repository location differs",
    )?;
    let target = &manifest["targets"][id];
    let source = &target["source"];
    let navigation = delivery_navigation(&origin, row, source, id, revision)?;
    ensure(
        target["state"] == "ready"
            && target["target_digest"] == row["target_sha256"]
            && source["sha256"] == row["source_blob_sha256"]
            && source["locator"] == row["source_location"]
            && source["authors"] == row["source_authors"]
            && target["request_alias"] == row["request_alias"],
        "source/target binding differs",
    )?;
    let source_revision = s(&source["revision"]);
    let source_path = s(&source["path"]);
    let source_bytes = pinned(source_revision, source_path)?;
    ensure(
        sha(&source_bytes) == source["sha256"],
        "source member bytes differ",
    )?;
    let config = read(&root.join("publisher.json"))?;
    let base = url::Url::parse(s(&config["api_base"]))
        .map_err(|_| Error::Invalid("invalid public Mathesis origin".into()))?;
    ensure(
        base.scheme() == "https"
            && base.username().is_empty()
            && base.password().is_none()
            && base.path() == "/"
            && base.query().is_none(),
        "invalid public Mathesis origin",
    )?;
    let work_url = format!(
        "{}/api/v1/collected-papers/{}",
        base.origin().ascii_serialization(),
        urlpart(s(&work["work"]))
    );
    let current_work = http.json(&work_url, CAP)?;
    ensure(
        same_version(&current_work["revision"], &row["version"])
            && current_work["id"] == work["work"]
            && current_work["license"] == work["license"]
            && current_work["source"]["sha256"] == row["source_sha256"],
        "published source edition advanced",
    )?;
    let version_number = row["version"]
        .as_u64()
        .ok_or_else(|| Error::Invalid("invalid source version".into()))?;
    let archive_url = format!("{work_url}/files/source?version={version_number}");
    let archive_bytes = http.get(&archive_url, CAP)?;
    let archive = tempfile::NamedTempFile::new()?;
    fs::write(archive.path(), archive_bytes)?;
    ensure(
        source_in_archive(
            archive.path(),
            &row["source_sha256"],
            version_number,
            source,
        )?,
        "source member absent from the exact published edition",
    )?;
    if current_head != revision {
        // Retained rows stay pinned to the actual checked ancestor. Reuse the
        // complete discovery path to establish that the current protected head
        // still admits exactly this ready row, including owner authority,
        // scientific inputs and the full proof inventory. An ancestry shortcut
        // would bypass current proof closures or changed source admission.
        let current_registry = pinned(current_head, REGISTRY)?;
        revalidate_retained_delivery(
            &http,
            requested,
            &info,
            work,
            archive.path(),
            &config,
            &current_registry,
            row,
        )?;
    }
    let lean_path = format!("lean/targets/{id}/Target.lean");
    let lean = pinned(revision, &lean_path)?;
    ensure(
        sha(&lean) == target["target_digest"],
        "exact Lean bytes differ",
    )?;
    let owner = &row["admission"]["owner_admission"];
    let evidence = &owner["evidence"];
    let owner_pr = evidence["owner_pull_request"]
        .as_u64()
        .filter(|number| *number > 0)
        .ok_or_else(|| Error::Invalid("missing original owner admission".into()))?;
    ensure(
        owner["pull_url"] == format!("https://github.com/{original_repo}/pull/{owner_pr}"),
        "original owner admission navigation differs",
    )?;
    let proposal = pinned(
        s(&owner["head"]),
        &format!("lean/preparation/{id}/proposal.json"),
    )?;
    let audit = pinned(
        s(&owner["head"]),
        &format!("lean/preparation/{id}/audit.json"),
    )?;
    ensure(
        sha(&proposal) == evidence["proposal_sha256"]
            && sha(&audit) == evidence["audit_sha256"]
            && evidence == &target["review"]["evidence"],
        "original proposal or audit digest differs",
    )?;
    let elaboration = &row["elaboration"]["original_elaboration"];
    let environment_files = &elaboration["environment_files"];
    ensure(
        elaboration["closed_prop_guard"] == true
            && elaboration["environment"] == manifest["environment"]
            && elaboration["targets"][id] == target["target_digest"]
            && row["elaboration"]["record"]["revision"] == revision,
        "original elaboration does not bind current target",
    )?;
    for name in ["lean-toolchain", "lakefile.toml", "lake-manifest.json"] {
        let bytes = pinned(revision, &format!("lean/environment/{name}"))?;
        ensure(
            sha(&bytes) == environment_files[name],
            "original environment file digest differs",
        )?;
    }
    let reading = &target["reading"]["en"];
    let review = &target["review"];
    let assumptions = ["domains", "boundary_cases", "nonvacuity", "dependencies"]
        .into_iter()
        .map(|field| format!("{field}: {}", s(&review[field])))
        .collect::<Vec<_>>()
        .join("\n\n");
    let lean =
        String::from_utf8(lean).map_err(|_| Error::Invalid("Lean target is not UTF-8".into()))?;
    let source_url = s(&row["source_url"]);
    let version = row["version"]
        .as_u64()
        .ok_or_else(|| Error::Invalid("invalid source version".into()))?
        .to_string();
    let kind = s(&target["kind"]);
    ensure(
        matches!(kind, "written-result" | "open-question"),
        "invalid target kind",
    )?;
    let mut packet = json!({
        "schema":"mathesis.source-delivery.v1",
        "identity":{"producer":"mathesis","workId":work["work"],"sourceVersion":version,"claimsRevision":null,"claimId":identity,"deliveryRevision":1},
        "content":{"title":reading["title"],"statement":reading["statement"],"source":format!("{} — {} ({source_url})", s(&work["title"]), s(&source["locator"])),"assumptions":assumptions,
            "leanStatement":lean,"leanInputKind":"file","subjects":[],"references":[{"citation":work["title"],"url":source_url,"locator":source["locator"]}]},
        "sourceEvidence":{"sourceUrl":source_url,"archiveSha256":row["source_sha256"],"memberPath":source_path,"memberSha256":source["sha256"],"sourceRevision":source_revision,"locator":source["locator"],"licence":work["license"],"authors":source["authors"],"proposalSha256":evidence["proposal_sha256"],"auditSha256":evidence["audit_sha256"],"targetId":id,"targetKind":kind,"targetDigest":target["target_digest"],"checkerRevision":manifest["harness_revision"],"environment":manifest["environment"],"environmentFiles":environment_files,
            "provenance":{"originalRepository":original_repo,"providerRepositoryId":info["id"],"currentRepositoryUrl":repository_url,"registryRevision":revision,"registrySha256":row["registry_sha256"],"targetUrl":row["target_url"],"ownerAdmission":{"pullUrl":owner["pull_url"],"head":owner["head"],"mergeCommit":owner["merge_commit"],"actorId":owner["actor"]["id"]},"proposalUrl":format!("{repository_url}/blob/{}/lean/preparation/{id}/proposal.json",s(&owner["head"])),"auditUrl":format!("{repository_url}/blob/{}/lean/preparation/{id}/audit.json",s(&owner["head"])),"elaboration":row["elaboration"],"requestAlias":row["request_alias"],"priorCredit":source["prior_credit"],"translations":target["reading"]}}
    });
    if let Some(navigation) = navigation {
        packet["sourceEvidence"]["provenance"]["currentSourceUrl"] =
            navigation["sourceUrl"].clone();
        packet["sourceEvidence"]["provenance"]["currentTargetUrl"] =
            navigation["targetUrl"].clone();
        packet["sourceEvidence"]["provenance"]["ownerAdmission"]["currentPullUrl"] =
            json!(format!("{repository_url}/pull/{owner_pr}"));
        packet["content"]["references"][0]["url"] = navigation["sourceUrl"].clone();
        packet["content"]["source"] = json!(format!(
            "{} — {} ({})",
            s(&work["title"]),
            s(&source["locator"]),
            s(&navigation["sourceUrl"])
        ));
    }
    Ok(packet)
}

#[allow(clippy::too_many_arguments)]
fn revalidate_retained_delivery(
    http: &Http,
    requested: &str,
    info: &Value,
    work: &Value,
    archive: &Path,
    config: &Value,
    current_registry: &[u8],
    row: &Value,
) -> Result<()> {
    let mut pending = Vec::new();
    let refreshed = inspect(
        http,
        requested,
        info,
        work,
        archive,
        config,
        current_registry,
        &mut pending,
    )?;
    ensure(
        refreshed
            .iter()
            .any(|fresh| fresh == row && fresh["state"] == "ready"),
        "current paper no longer admits this retained target; refresh catalog evidence",
    )
}

fn delivery_navigation(
    origin: &RepositoryOrigin,
    row: &Value,
    source: &Value,
    id: &str,
    revision: &str,
) -> Result<Option<Value>> {
    let source_suffix = format!(
        "/blob/{}/{}",
        s(&source["revision"]),
        path_url(s(&source["path"]))
    );
    let target_suffix = format!("/blob/{revision}/lean/targets/{id}/Target.lean");
    ensure(
        row["source_url"] == format!("https://github.com/{}{source_suffix}", origin.origin())
            && row["target_url"]
                == format!("https://github.com/{}{target_suffix}", origin.origin()),
        "original delivery source or target navigation differs",
    )?;
    Ok((origin.current() != origin.origin()).then(|| {
        json!({
            "sourceUrl":format!("https://github.com/{}{source_suffix}", origin.current()),
            "targetUrl":format!("https://github.com/{}{target_suffix}", origin.current()),
        })
    }))
}

fn admitted_checker(http: &Http, config: &Value, checker: &Value) -> Result<bool> {
    let repo = s(&config["mathesis_repository"]);
    let current = &config["mathesis_commit"];
    ensure(
        repository(repo) && revision(current) && revision(checker),
        "invalid checker identity",
    )?;
    if checker == current {
        return Ok(true);
    }
    let comparison = api(
        http,
        repo,
        &format!("compare/{}...{}", s(checker), s(current)),
    )?;
    Ok(comparison["merge_base_commit"]["sha"] == *checker && comparison["status"] == "ahead")
}
fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let mut command = vec![
        "git",
        "-c",
        "credential.helper=",
        "-c",
        "core.hooksPath=/dev/null",
    ];
    command.extend(args);
    cmd(&command, Some(repo))
}
/// Shared immutable Git loader for target discovery and ordinary source intake.
fn immutable_repository(repo: &str, revision: &str) -> Result<(tempfile::TempDir, PathBuf)> {
    ensure(repository(repo), "invalid immutable paper repository")?;
    full_sha(revision)?;
    let temp = tempfile::tempdir()?;
    let checkout = temp.path().join("repo.git");
    git(
        temp.path(),
        &[
            "clone",
            "--bare",
            "--filter=blob:none",
            "--no-tags",
            &format!("https://github.com/{repo}.git"),
            local_path(&checkout)?,
        ],
    )?;
    git(
        &checkout,
        &["cat-file", "-e", &format!("{revision}^{{commit}}")],
    )?;
    Ok((temp, checkout))
}

pub(crate) fn harness() -> Result<PathBuf> {
    let bin = std::env::var_os("MATHESIS_PROOF_HARNESS_BINARY").ok_or_else(|| {
        Error::Dependency("paper targets require the publisher's pinned proof harness".into())
    })?;
    Ok(PathBuf::from(bin).canonicalize()?)
}
fn harness_call(binary: &Path, args: &[&str]) -> Result<String> {
    let mut command = vec![binary
        .to_str()
        .ok_or_else(|| Error::Invalid("invalid checker path".into()))?];
    command.extend(args);
    cmd(&command, None)
}
fn local_path(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| Error::Invalid("invalid staging path".into()))
}

// The archive digest is the Mathesis edition identity. The I1 source digest is
// the original manuscript member, which must occur at the exact path in that
// edition. The source may be directly archived, or under manuscript/ in a book.
fn source_in_archive(
    archive: &Path,
    archive_hash: &Value,
    version: u64,
    source: &Value,
) -> Result<bool> {
    let bytes = fs::read(archive)?;
    ensure(
        hash(archive_hash) && sha(&bytes) == s(archive_hash),
        "paper archive differs from published edition",
    )?;
    let path = s(&source["path"]);
    safe_path(path)?;
    ensure(
        !path.starts_with('-') && !path.contains(['*', '?', '[', ']']),
        "unsupported source archive member",
    )?;
    let edition_prefix = format!("versions/v{version}/manuscript/");
    let relative = if path.starts_with("versions/") {
        let Some(relative) = path.strip_prefix(&edition_prefix) else {
            return Ok(false);
        };
        Some(relative)
    } else {
        path.strip_prefix("manuscript/")
    };
    let names = [Some(path), relative];
    for member in names.into_iter().flatten() {
        if member.starts_with('-') {
            continue;
        }
        let mut child = Command::new("unzip")
            .arg("-p")
            .arg(archive)
            .arg(member)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut data = Vec::new();
        let read = child
            .stdout
            .take()
            .unwrap()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut data);
        if read.is_err() || data.len() > 2 * 1024 * 1024 {
            let _ = child.kill();
            let _ = child.wait();
            read?;
            continue;
        }
        if child.wait()?.success() && sha(&data) == s(&source["sha256"]) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn target_row(
    work: &Value,
    repo: &str,
    head: &str,
    manifest: &Value,
    id: &str,
    target: &Value,
) -> Result<Value> {
    let source = &target["source"];
    ensure(
        matches(r"^[A-Za-z0-9_-]{1,100}$", id)
            && revision(&source["revision"])
            && hash(&source["sha256"])
            && hash(&target["target_digest"])
            && hash(&work["source"]["sha256"])
            && revision(&manifest["harness_revision"])
            && text(&work["work"])
            && text(&work["title"])
            && arr(&work["authors"]).iter().all(|a| text(&a["name"])),
        "invalid paper target identity",
    )?;
    safe_path(s(&source["path"]))?;
    ensure(
        text(&source["locator"])
            && text(&source["prior_credit"])
            && !arr(&source["authors"]).is_empty()
            && arr(&source["authors"]).iter().all(text),
        "invalid source attribution",
    )?;
    for lang in ["en", "zh"] {
        ensure(
            ["title", "statement", "value"]
                .iter()
                .all(|k| text(&target["reading"][lang][k])),
            "missing bilingual mathematical reading",
        )?;
    }
    let kind = match s(&target["kind"]) {
        "written-result" => "written_result",
        "open-question" => "open_question",
        _ => return Err(Error::Invalid("unknown target kind".into())),
    };
    let url = format!("https://github.com/{repo}");
    let version = work["current_version"]
        .as_u64()
        .filter(|v| *v > 0 && *v <= u32::MAX as u64)
        .ok_or_else(|| Error::Invalid("missing archive edition".into()))?;
    let identity = format!("{repo}/{id}");
    let mut row = json!({"identity":identity,"id":id,"work":work["work"],"version":version,"paper_title":work["title"],
        "authors":arr(&work["authors"]).iter().map(|a| &a["name"]).collect::<Vec<_>>(),"source_authors":source["authors"],"prior_credit":source["prior_credit"],
        "primary":manifest["primary"]==id,"kind":kind,"state":"preparing","reading":target["reading"]["en"],"translations":target["reading"],
        "source_url":format!("{url}/blob/{}/{}",s(&source["revision"]),path_url(s(&source["path"]))),"source_location":source["locator"],
        "source_sha256":work["source"]["sha256"],"source_blob_sha256":source["sha256"],"repository_url":url,
        "target_url":format!("{url}/blob/{head}/lean/targets/{id}/Target.lean"),"target_sha256":target["target_digest"],
        "registry_revision":head,"registry_sha256":Value::Null,"harness_revision":manifest["harness_revision"],"environment":manifest["environment"],"admission":target["review"],"proofs":[]});
    if !target["request_alias"].is_null() {
        let alias = &target["request_alias"];
        ensure(
            alias["request"].as_u64().is_some_and(|n| n > 0)
                && hash(&alias["request_source_digest"])
                && alias["target_digest"] == target["target_digest"],
            "invalid shared request alias binding",
        )?;
        row["request_alias"] = alias.clone();
    }
    Ok(row)
}

fn asset_bytes(
    client: &reqwest::blocking::Client,
    origin: &RepositoryOrigin,
    release: &Value,
    name: &str,
) -> Result<Vec<u8>> {
    let repo = origin.release_repository(release)?;
    let assets: Vec<_> = arr(&release["assets"])
        .iter()
        .filter(|a| a["name"] == name)
        .collect();
    ensure(
        assets.len() == 1,
        "original release asset missing or duplicated",
    )?;
    let asset = assets[0];
    let expected = format!(
        "https://github.com/{repo}/releases/download/{}/{name}",
        s(&release["tag_name"])
    );
    ensure(
        asset["browser_download_url"] == expected
            && asset["uploader"]["login"] == "github-actions[bot]"
            && asset["state"] == "uploaded",
        "release asset provenance differs",
    )?;
    let size = asset["size"]
        .as_u64()
        .filter(|n| *n <= CAP as u64)
        .ok_or_else(|| Error::Invalid("release asset exceeds bound".into()))?;
    #[cfg(test)]
    let expected = caller_tests::public_url(&expected);
    let response = client
        .get(expected)
        .send()
        .map_err(|_| Error::Retryable("release read failed".into()))?;
    ensure(response.status().is_success(), "release asset unavailable")?;
    let mut bytes = Vec::new();
    response.take(size + 1).read_to_end(&mut bytes)?;
    ensure(
        bytes.len() as u64 == size && asset["digest"] == format!("sha256:{}", sha(&bytes)),
        "release asset checksum differs",
    )?;
    Ok(bytes)
}

fn release_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(40))
        .user_agent("mathesis-catalog-control")
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 4
                && attempt.url().scheme() == "https"
                && matches!(
                    attempt.url().host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|_| Error::Invalid("release download client unavailable".into()))
}

fn proof_run_matches(
    execution: &Value,
    run: &Value,
    workflow: &Value,
    repo: &str,
    head: &str,
    origin: &RepositoryOrigin,
) -> bool {
    execution["workflow_id"].as_u64().is_some_and(|id| id > 0)
        && execution["workflow_id"] == workflow["id"]
        && run["workflow_id"] == workflow["id"]
        && run["id"] == execution["run_id"]
        && run["run_attempt"] == execution["run_attempt"]
        && run["event"] == "pull_request_target"
        && run["conclusion"] == "success"
        && run["status"] == "completed"
        && run["path"] == WORKFLOW
        && run["head_sha"] == head
        && origin.provider_matches(&run["repository"])
        && origin.provider_url(
            &run["html_url"],
            &format!("/actions/runs/{}", execution["run_id"]),
        )
        && execution["run_url"]
            == format!(
                "https://github.com/{repo}/actions/runs/{}",
                execution["run_id"]
            )
}

fn proof_job_matches(jobs: &Value) -> bool {
    arr(&jobs["jobs"]).iter().any(|job| {
        job["name"] == "Paper contribution checks"
            && job["conclusion"] == "success"
            && [
                "Read candidate Git objects and select the target",
                "Check the exact proof in the offline sandbox",
                "Preserve actual inputs and receipts",
            ]
            .iter()
            .all(|name| {
                arr(&job["steps"])
                    .iter()
                    .any(|step| step["name"] == *name && step["conclusion"] == "success")
            })
    })
}

fn elaboration_run_matches(
    execution: &Value,
    run: &Value,
    workflow: &Value,
    repo: &str,
    branch: &str,
    head: &str,
    origin: &RepositoryOrigin,
) -> bool {
    execution["workflow_id"].as_u64().is_some_and(|id| id > 0)
        && execution["run_id"].as_u64().is_some_and(|id| id > 0)
        && execution["run_attempt"].as_u64().is_some_and(|id| id > 0)
        && matches(r"^sha256:[a-f0-9]{64}$", s(&execution["artifact_digest"]))
        && execution["workflow_id"] == workflow["id"]
        && run["workflow_id"] == workflow["id"]
        && run["id"] == execution["run_id"]
        && run["run_attempt"] == execution["run_attempt"]
        && matches!(s(&run["event"]), "push" | "workflow_dispatch")
        && run["conclusion"] == "success"
        && run["status"] == "completed"
        && run["path"] == WORKFLOW
        && run["head_sha"] == head
        && run["head_branch"] == branch
        && origin.provider_matches(&run["repository"])
        && origin.provider_url(
            &run["html_url"],
            &format!("/actions/runs/{}", execution["run_id"]),
        )
        && execution["run_url"]
            == format!(
                "https://github.com/{repo}/actions/runs/{}",
                execution["run_id"]
            )
}

fn elaboration_job_matches(jobs: &Value) -> bool {
    arr(&jobs["jobs"]).iter().any(|job| {
        job["name"] == "Paper contribution checks"
            && job["conclusion"] == "success"
            && [
                "Extract target statements for maintenance validation",
                "Preserve actual inputs and receipts",
            ]
            .iter()
            .all(|name| {
                arr(&job["steps"])
                    .iter()
                    .any(|step| step["name"] == *name && step["conclusion"] == "success")
            })
    })
}

fn elaboration_matches(
    record: &Value,
    elaboration_bytes: &[u8],
    repo: &str,
    head: &str,
    registry: &Value,
    checked: &Path,
) -> Result<Value> {
    let elaboration: Value = serde_json::from_slice(elaboration_bytes)?;
    let expected = object(&registry["targets"])?
        .iter()
        .map(|(id, target)| (id.clone(), target["target_digest"].clone()))
        .collect::<serde_json::Map<_, _>>();
    ensure(
        record["schema"] == "mathesis.paper-elaboration-evidence.v1"
            && record["repository"] == repo
            && record["revision"] == head
            && record["harness_revision"] == registry["harness_revision"]
            && record["elaboration_sha256"] == sha(elaboration_bytes)
            && elaboration["schema"] == "mathesis.target-elaboration.v1"
            && elaboration["closed_prop_guard"] == true
            && elaboration["environment"] == registry["environment"]
            && elaboration["environment"] == read(&checked.join("environment.json"))?
            && elaboration["environment_files"] == read(&checked.join("environment-files.json"))?
            && elaboration["targets"] == Value::Object(expected)
            && chrono::DateTime::parse_from_rfc3339(s(&elaboration["checked_at"])).is_ok(),
        "closed-Prop elaboration differs from admitted revision, checker, environment or exact targets",
    )?;
    Ok(elaboration)
}

fn elaboration_release(
    http: &Http,
    client: &reqwest::blocking::Client,
    origin: &RepositoryOrigin,
    head: &str,
    branch: &str,
    registry: &Value,
    checked: &Path,
    release: &Value,
) -> Result<Value> {
    let mut reader = GithubProofReader {
        http,
        client,
        config: &Value::Null,
        origin,
    };
    elaboration_release_with(
        &mut reader,
        origin,
        head,
        branch,
        registry,
        checked,
        release,
    )
}

fn elaboration_release_with(
    reader: &mut impl ProofReader,
    origin: &RepositoryOrigin,
    head: &str,
    branch: &str,
    registry: &Value,
    checked: &Path,
    release: &Value,
) -> Result<Value> {
    origin.check_revision(head)?;
    let tag = format!("paper-elaboration-{head}");
    ensure(
        release["author"]["login"] == "github-actions[bot]"
            && release["author"]["type"] == "Bot"
            && release["draft"] == false
            && release["prerelease"] == false
            && release["tag_name"] == tag
            && origin.provider_url(&release["html_url"], &format!("/releases/tag/{tag}")),
        "untrusted elaboration release identity",
    )?;
    let bytes = reader.asset(release, "elaboration.json")?;
    let record_bytes = reader.asset(release, "admission.json")?;
    let record: Value = serde_json::from_slice(&record_bytes)?;
    let repo = s(&record["repository"]);
    ensure(
        origin.contains(repo) && serde_json::from_str::<Value>(s(&release["body"]))? == record,
        "elaboration release record differs from original admission metadata",
    )?;
    let elaboration = elaboration_matches(&record, &bytes, repo, head, registry, checked)?;
    let execution = &record["execution"];
    let run_id = execution["run_id"]
        .as_u64()
        .ok_or_else(|| Error::Invalid("missing elaboration run".into()))?;
    let attempt = execution["run_attempt"]
        .as_u64()
        .ok_or_else(|| Error::Invalid("missing elaboration run attempt".into()))?;
    let workflow = reader.api("actions/workflows/paper-proof.yml")?;
    let run = reader.api(&format!("actions/runs/{run_id}/attempts/{attempt}"))?;
    ensure(
        elaboration_run_matches(execution, &run, &workflow, repo, branch, head, origin),
        "elaboration is missing its trusted protected-branch workflow execution",
    )?;
    let jobs = reader.api(&format!(
        "actions/runs/{run_id}/attempts/{attempt}/jobs?per_page=100"
    ))?;
    ensure(
        elaboration_job_matches(&jobs),
        "trusted run did not execute and preserve elaboration",
    )?;
    let artifacts = reader.api(&format!("actions/runs/{run_id}/artifacts?per_page=100"))?;
    let name = format!("paper-proof-catalog-{attempt}");
    let matching: Vec<_> = artifacts["artifacts"]
        .as_array()
        .ok_or_else(|| Error::Invalid("missing artifact inventory".into()))?
        .iter()
        .filter(|a| a["name"] == name)
        .collect();
    ensure(
        matching.len() <= 1
            && matching.iter().all(|a| {
                a["digest"] == execution["artifact_digest"] && a["workflow_run"]["id"] == run_id
            }),
        "original elaboration artifact identity differs",
    )?;
    Ok(
        json!({"release_url": format!("https://github.com/{repo}/releases/tag/{tag}"), "record": record, "original_elaboration": elaboration}),
    )
}

fn verified_release(
    http: &Http,
    client: &reqwest::blocking::Client,
    binary: &Path,
    checkout: &Path,
    origin: &RepositoryOrigin,
    branch: &str,
    registry: &Value,
    config: &Value,
    release: &Value,
) -> Result<(String, Value)> {
    let mut reader = GithubProofReader {
        http,
        client,
        config,
        origin,
    };
    verified_release_with(
        &mut reader,
        binary,
        checkout,
        origin,
        branch,
        registry,
        release,
    )
}

trait ProofReader {
    fn asset(&mut self, release: &Value, name: &str) -> Result<Vec<u8>>;
    fn api(&mut self, path: &str) -> Result<Value>;
    fn checker(&mut self, revision: &Value) -> Result<bool>;
}

struct GithubProofReader<'a> {
    http: &'a Http,
    client: &'a reqwest::blocking::Client,
    config: &'a Value,
    origin: &'a RepositoryOrigin,
}

impl ProofReader for GithubProofReader<'_> {
    fn asset(&mut self, release: &Value, name: &str) -> Result<Vec<u8>> {
        asset_bytes(self.client, self.origin, release, name)
    }
    fn api(&mut self, path: &str) -> Result<Value> {
        api(self.http, self.origin.current(), path)
    }
    fn checker(&mut self, revision: &Value) -> Result<bool> {
        admitted_checker(self.http, self.config, revision)
    }
}

fn verified_release_with(
    reader: &mut impl ProofReader,
    binary: &Path,
    checkout: &Path,
    origin: &RepositoryOrigin,
    branch: &str,
    registry: &Value,
    release: &Value,
) -> Result<(String, Value)> {
    ensure(
        release["author"]["login"] == "github-actions[bot]"
            && release["author"]["type"] == "Bot"
            && release["draft"] == false
            && release["prerelease"] == false,
        "untrusted release author or unpublished receipt",
    )?;
    let receipt_bytes = reader.asset(release, "receipt.json")?;
    let plan_bytes = reader.asset(release, "plan.json")?;
    let record_bytes = reader.asset(release, "record.json")?;
    let kernel_bytes = reader.asset(release, "kernel.log")?;
    let receipt: Value = serde_json::from_slice(&receipt_bytes)?;
    let plan: Value = serde_json::from_slice(&plan_bytes)?;
    let record: Value = serde_json::from_slice(&record_bytes)?;
    let release_record: Value = serde_json::from_str(s(&release["body"]))?;
    let identity = &receipt["identity"];
    let repo = s(&identity["repository"]);
    let run = &record["execution"];
    let id = s(&receipt["target"]);
    // Historical evidence is joined to its original registry, never to current
    // titles, readings, review annotations or checker/environment pins.
    let original_bytes = git(
        checkout,
        &["show", &format!("{}:{REGISTRY}", s(&identity["base"]))],
    )?;
    let original_registry: Value = serde_json::from_str(&original_bytes)?;
    ensure(
        reader.checker(&original_registry["harness_revision"])?,
        "historical proof checker is not admitted",
    )?;
    let target = &original_registry["targets"][id];
    ensure(
        exact_statement(target, &registry["targets"][id]),
        "original proof belongs to a different exact source or proposition",
    )?;
    let number = identity["pull_request"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Invalid("missing proof PR".into()))?;
    let run_id = run["run_id"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Invalid("missing proof run".into()))?;
    let run_attempt = run["run_attempt"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Invalid("missing proof run attempt".into()))?;
    ensure(
        record["schema"] == "mathesis.paper-accepted-proof.v1"
            && release_record == record
            && record["contribution"] == receipt
            && plan["schema"] == "mathesis.paper-contribution.v1"
            && receipt["schema"] == plan["schema"]
            && plan["maintenance"] == false
            && arr(&plan["shards"]).len() == 1
            && identity == &plan["identity"]
            && origin.contains(repo)
            && original_registry["repository"] == origin.origin()
            && plan["branch"] == branch
            && revision(&identity["head"])
            && revision(&identity["base"])
            && identity["harness_revision"] == original_registry["harness_revision"]
            && plan["shards"][0]["id"] == id
            && plan["shards"][0]["target"] == *target
            && target["state"] == "ready"
            && plan["shards"][0]["environment"] == original_registry["environment"]
            && receipt["comparison"]["report_digest"] == sha(&kernel_bytes)
            && matches(r"^sha256:[a-f0-9]{64}$", s(&run["artifact_digest"])),
        "stale or mismatched original proof evidence",
    )?;
    let head = s(&identity["head"]);
    let tag = s(&release["tag_name"]);
    ensure(
        tag == format!("paper-proof-pr-{number}-{head}")
            && origin.provider_url(&release["html_url"], &format!("/releases/tag/{tag}")),
        "release identity differs",
    )?;
    let workflow = reader.api("actions/workflows/paper-proof.yml")?;
    let actual_run = reader.api(&format!("actions/runs/{run_id}/attempts/{run_attempt}"))?;
    ensure(
        proof_run_matches(run, &actual_run, &workflow, repo, head, origin),
        "run is not the successful trusted fixed-target workflow",
    )?;
    let jobs = reader.api(&format!(
        "actions/runs/{run_id}/attempts/{run_attempt}/jobs?per_page=100"
    ))?;
    ensure(
        proof_job_matches(&jobs),
        "trusted run did not execute a successful proof and receipt upload",
    )?;
    let artifacts = reader.api(&format!("actions/runs/{run_id}/artifacts?per_page=100"))?;
    // The trusted publisher checked the original ZIP's checksum and copied
    // its original members. Actions artifacts expire; the release survives.
    let artifact_name = format!("paper-proof-{number}-{run_attempt}");
    let matching: Vec<_> = artifacts["artifacts"]
        .as_array()
        .ok_or_else(|| Error::Invalid("missing artifact inventory".into()))?
        .iter()
        .filter(|a| a["name"] == artifact_name)
        .collect();
    ensure(
        matching.len() <= 1
            && matching.iter().all(|a| {
                a["digest"] == run["artifact_digest"] && a["workflow_run"]["id"] == run_id
            }),
        "original CI artifact identity differs",
    )?;
    let pr = reader.api(&format!("pulls/{number}"))?;
    ensure(
        pr["number"] == number
            && origin.provider_matches(&pr["base"]["repo"])
            && pr["base"]["ref"] == branch
            && pr["user"]["id"] == identity["contributor_id"],
        "proof author or PR identity differs",
    )?;
    git(
        checkout,
        &[
            "merge-base",
            "--is-ancestor",
            s(&identity["base"]),
            &format!("refs/heads/{branch}"),
        ],
    )?;
    // Derive the plan again with the admitted checker from the exact historic
    // Git objects. Fetch the PR head object without checking out candidate code.
    if git(checkout, &["cat-file", "-e", &format!("{head}^{{commit}}")]).is_err() {
        git(checkout, &["fetch", "--no-tags", "origin", head])?;
    }
    let temp = tempfile::tempdir()?;
    let plan_file = temp.path().join("plan.json");
    let receipt_file = temp.path().join("receipt.json");
    let event_file = temp.path().join("event.json");
    let derived_file = temp.path().join("derived.json");
    atomic(&plan_file, &plan_bytes)?;
    atomic(&receipt_file, &receipt_bytes)?;
    // Provider IDs authenticate continuity; logins are mutable. Replay the
    // original identity without rewriting the accepted input or receipt.
    let historical_user = json!({"id":identity["contributor_id"],"login":identity["contributor"]});
    let mut event = json!({"repository":{"full_name":repo,"default_branch":branch},"pull_request":{"number":number,"base":{"sha":identity["base"],"ref":branch,"repo":{"full_name":repo}},"head":{"sha":head},"user":historical_user},"number":number});
    origin.historical_event(&plan, &mut event)?;
    write(&event_file, &event)?;
    harness_call(
        binary,
        &[
            "paper-history-plan",
            local_path(checkout)?,
            local_path(&event_file)?,
            s(&identity["harness_revision"]),
            local_path(&derived_file)?,
        ],
    )?;
    ensure(
        read(&derived_file)? == plan,
        "original plan does not match admitted base and proof bytes",
    )?;
    harness_call(
        binary,
        &[
            "paper-aggregate",
            local_path(&plan_file)?,
            local_path(&receipt_file)?,
        ],
    )?;
    let outcome = s(&receipt["receipt"]["verdict"]);
    let expected_outcome = if outcome == "disproved" && target["kind"] == "written-result" {
        "source-conflict"
    } else {
        outcome
    };
    ensure(
        ["proved", "disproved"].contains(&outcome)
            && record["outcome"] == expected_outcome
            && chrono::DateTime::parse_from_rfc3339(s(&receipt["receipt"]["checked_at"])).is_ok(),
        "invalid proof outcome",
    )?;
    let login = s(&identity["contributor"]);
    // Eligibility belongs to the core identity policy. Supply actual provider
    // facts; names, reviewer labels and repository membership are not identity.
    let ranked = matches!(s(&pr["user"]["type"]), "User" | "Bot")
        && login != "github-actions[bot]"
        && expected_outcome != "source-conflict";
    let url = format!("https://github.com/{repo}");
    Ok((
        id.into(),
        json!({"contributor":{"id":identity["contributor_id"],"login":login,"url":format!("https://github.com/{login}"),"agent":pr["user"]["type"]=="Bot"},"pull_url":format!("{url}/pull/{number}"),"proof_url":format!("{url}/blob/{head}/lean/proofs/{id}/Solution.lean"),"receipt_url":format!("{url}/releases/tag/{tag}"),"receipt_sha256":sha(&receipt_bytes),"run_url":run["run_url"],"checked_at":receipt["receipt"]["checked_at"],"outcome":outcome,"ranked":ranked,"original_receipt":receipt,"original_plan_sha256":sha(&plan_bytes),"original_record_sha256":sha(&record_bytes),"original_kernel_sha256":sha(&kernel_bytes),"execution":run,"github_user":pr["user"],"original_registry_revision":identity["base"],"original_harness_revision":identity["harness_revision"],"original_environment":plan["shards"][0]["environment"]}),
    ))
}

fn source_bound_rows(
    repo: &str,
    head: &str,
    work: &Value,
    archive: &Path,
    manifest: &Value,
    registry_hash: &str,
    diagnostics: &mut Vec<Value>,
) -> Result<BTreeMap<String, Value>> {
    let targets = object(&manifest["targets"])?;
    ensure(targets.len() <= 2000, "target registry exceeds bound")?;
    let version = work["current_version"]
        .as_u64()
        .filter(|v| *v > 0 && *v <= u32::MAX as u64)
        .ok_or_else(|| Error::Invalid("missing archive edition".into()))?;
    let mut rows = BTreeMap::new();
    for (id, target) in targets {
        let mut row = match target_row(work, repo, head, manifest, id, target) {
            Ok(row) => row,
            Err(error) => {
                eprintln!("paper target metadata pending for {repo}/{id}: {error}");
                diagnostics.push(pending(
                    repo,
                    work,
                    Some(id),
                    "repair invalid target metadata",
                ));
                continue;
            }
        };
        if !source_in_archive(
            archive,
            &work["source"]["sha256"],
            version,
            &target["source"],
        )? {
            diagnostics.push(pending(
                repo,
                work,
                Some(id),
                "bind the exact manuscript in the published source edition",
            ));
            continue;
        }
        row["registry_sha256"] = json!(registry_hash);
        rows.insert(id.clone(), row);
    }
    Ok(rows)
}

/// The same protected owner checker/workflow gate also applies to an empty
/// installed registry. Target discovery is not a capability attestation.
fn protected_preparation_policy(
    http: &Http,
    repo: &str,
    head: &str,
    manifest: &Value,
    reference: &Value,
    config: &Value,
) -> Result<()> {
    protected_preparation_policy_using(
        repo,
        head,
        manifest,
        reference,
        config,
        |checker| admitted_checker(http, config, checker),
        |repository, revision, path| raw(http, repository, revision, path),
    )
}

pub(crate) fn protected_preparation_policy_using(
    repo: &str,
    head: &str,
    manifest: &Value,
    reference: &Value,
    config: &Value,
    mut checker: impl FnMut(&Value) -> Result<bool>,
    mut read: impl FnMut(&str, &str, &str) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    ensure(
        reference["protected"] == true && checker(&manifest["harness_revision"])?,
        "paper target policy not bound to admitted checker",
    )?;
    let revision = s(&manifest["harness_revision"]);
    for (path, template) in [
        (WORKFLOW, "proof.yml"),
        (".github/workflows/paper-publish.yml", "publish.yml"),
    ] {
        let expected = read(
            s(&config["mathesis_repository"]),
            revision,
            &format!("sdk/proof-harness/templates/paper/{template}"),
        )?
        .ok_or_else(|| Error::Invalid("admitted paper workflow template missing".into()))?;
        let expected = std::str::from_utf8(&expected)
            .map_err(|_| Error::Invalid("invalid admitted workflow".into()))?
            .replace("__HARNESS_REVISION__", revision);
        ensure(
            read(repo, head, path)?.is_some_and(|b| b == expected.as_bytes()),
            "paper workflow differs from admitted template",
        )?;
    }
    Ok(())
}

fn inspect(
    http: &Http,
    repo: &str,
    info: &Value,
    work: &Value,
    archive: &Path,
    config: &Value,
    observed: &[u8],
    diagnostics: &mut Vec<Value>,
) -> Result<Vec<Value>> {
    let manifest: Value = serde_json::from_slice(observed)?;
    ensure(
        manifest["schema"] == "mathesis.paper-targets.v1" && repository(s(&manifest["repository"])),
        "invalid paper registry origin",
    )?;
    let branch = s(&manifest["branch"]);
    ensure(
        !branch.is_empty()
            && branch.len() <= 100
            && matches(r"^[A-Za-z0-9._/-]+$", branch)
            && !branch.contains(".."),
        "invalid paper branch",
    )?;
    ensure(
        repository(s(&info["full_name"]))
            && info["private"] == false
            && info["archived"] == false
            && info["default_branch"] == branch,
        "paper repository is not its published origin",
    )?;
    let current = s(&info["full_name"]);
    let reference = api(http, current, &format!("branches/{}", urlpart(branch)))?;
    let head = s(&reference["commit"]["sha"]);
    full_sha(head)?;
    let pinned = raw(http, current, head, REGISTRY)?
        .ok_or_else(|| Error::Invalid("registry disappeared from pinned revision".into()))?;
    ensure(
        pinned == observed,
        "paper registry advanced during discovery",
    )?;
    let installed = raw(http, current, head, CONTINUITY_PATH)?;
    let origin = location::authenticate_repository_origin_using(
        http,
        repo,
        &manifest,
        info,
        head,
        installed.as_deref(),
    )?;
    if let Some(associated) = discovered_repository(work, &Value::Null) {
        ensure(
            origin.contains(&associated),
            "published archive association is outside authenticated paper origin",
        )?;
    }
    let repo = origin.current();
    let targets = object(&manifest["targets"])?;
    let mut rows = source_bound_rows(
        origin.origin(),
        head,
        work,
        archive,
        &manifest,
        &sha(&pinned),
        diagnostics,
    )?;
    for row in rows.values_mut() {
        origin.project(row)?;
    }
    if rows.is_empty() {
        return Ok(vec![]);
    }
    // Even preparing rows must have an exact source and target in the pinned
    // repository history. Invalid Git bindings are reported as pending only.
    let bin = harness()?;
    let (temp, checkout) = immutable_repository(repo, head)?;
    git(
        &checkout,
        &[
            "merge-base",
            "--is-ancestor",
            head,
            &format!("refs/heads/{branch}"),
        ],
    )?;
    let checked = temp.path().join("targets");
    harness_call(
        &bin,
        &[
            "paper-targets",
            local_path(&checkout)?,
            head,
            local_path(&checked)?,
        ],
    )?;
    let mut preserved_solutions = BTreeSet::new();
    let mut proof_prs = proof_lineage::ProofLineages::default();
    let mut elaboration = None;
    let mut ancestor_elaborations = Vec::new();
    let mut inventory_started = false;
    let mut inventory_complete = false;
    let inspect = (|| -> Result<()> {
        protected_preparation_policy(http, repo, head, &manifest, &reference, config)?;
        for id in rows.keys() {
            if targets[id]["state"] != "ready" {
                continue;
            }
            if raw(http, repo, head, &format!("lean/proofs/{id}/Solution.lean"))?.is_some() {
                preserved_solutions.insert(id.clone());
            }
        }
        let client = release_client()?;
        let elaboration_tag = format!("paper-elaboration-{head}");
        inventory_started = true;
        for page in 1..=20 {
            let releases = api(http, repo, &format!("releases?per_page=100&page={page}"))?;
            let list = releases
                .as_array()
                .ok_or_else(|| Error::Invalid("invalid release listing".into()))?;
            for release in list {
                if release["tag_name"] == elaboration_tag {
                    match elaboration_release(
                        http, &client, &origin, head, branch, &manifest, &checked, release,
                    ) {
                        Ok(evidence) => elaboration = Some(evidence),
                        Err(error) => {
                            eprintln!("paper elaboration evidence pending for {repo}: {error}")
                        }
                    }
                    continue;
                }
                if s(&release["tag_name"]).starts_with("paper-elaboration-") {
                    ancestor_elaborations.push(release.clone());
                    continue;
                }
                let Some(number) = proof_release_pr(release) else {
                    continue;
                };
                match verified_release(
                    http, &client, &bin, &checkout, &origin, branch, &manifest, config, release,
                ) {
                    Ok((id, proof)) => {
                        if let Err(error) = proof_prs.insert(id, proof) {
                            eprintln!("paper proof evidence pending for {repo}: {error}");
                        }
                    }
                    Err(error) => {
                        proof_prs.withhold(number);
                        eprintln!("paper proof evidence pending for {repo}: {error}");
                    }
                }
            }
            if list.len() < 100 {
                inventory_complete = true;
                return Ok(());
            }
        }
        Err(Error::Invalid(
            "paper release inventory exceeds bound".into(),
        ))
    })();
    if let Err(error) = &inspect {
        eprintln!("paper target evidence pending for {repo}: {error}");
    }
    let withheld: Vec<_> = proof_prs.withheld_prs().map(|n| n.to_string()).collect();
    let held_targets = proof_prs.held_targets();
    // Partial inventories cannot establish the original successful execution:
    // an unavailable earlier release must not change evidence or credit identity.
    if inventory_complete {
        for (id, proof) in proof_prs.into_proofs() {
            if let Some(row) = rows.get_mut(&id) {
                row["proofs"].as_array_mut().unwrap().push(proof);
            }
        }
    }
    let mut retention_attempted = false;
    let mut retained = elaboration_retention::Candidates::default();
    for (id, row) in &mut rows {
        if let Some(evidence) = &elaboration {
            row["elaboration"] = evidence.clone();
        }
        if settle_proofs(row) {
            // A proved target can close the original preparation opportunity
            // when the current source also retains its authentic owner admission.
            if row["state"] == "verified"
                && targets[id]["state"] == "ready"
                && inspect.is_ok()
                && inventory_complete
                && held_targets
                    .as_ref()
                    .is_some_and(|scope| !scope.contains(id))
            {
                if let Ok(owner) = source_admission::authenticate(
                    http, &checkout, &origin, branch, head, &manifest, id,
                ) {
                    row["admission"]["owner_admission"] = owner;
                }
            }
            continue;
        } else if targets[id]["state"] != "ready" {
            diagnostics.push(pending(
                repo,
                work,
                Some(id),
                "complete independent source correspondence and owner admission",
            ));
        } else if inspect.is_err() {
            diagnostics.push(pending(
                repo,
                work,
                Some(id),
                if inventory_started {
                    "complete the original proof release inventory before reopening proof intake"
                } else {
                    "restore the protected checker policy and original evidence"
                },
            ));
        } else if held_targets.as_ref().is_none_or(|scope| scope.contains(id)) {
            diagnostics.push(pending(
                repo,
                work,
                Some(id),
                &format!("recover all original proof releases for provider PR {} before reopening proof intake", withheld.join(", ")),
            ));
        } else if preserved_solutions.contains(id) {
            diagnostics.push(pending(
                repo,
                work,
                Some(id),
                "recover the original receipt for the preserved solution",
            ));
        } else if let Ok(owner) =
            source_admission::authenticate(http, &checkout, &origin, branch, head, &manifest, id)
        {
            row["admission"]["owner_admission"] = owner;
            if elaboration.is_none() {
                // This branch is reachable only after the current protected
                // policy, complete release inventory, proof-lineage holds,
                // preserved-solution guard and current owner admission pass.
                if !retention_attempted {
                    retention_attempted = true;
                    match elaboration_retention::candidates(&checkout, head, &ancestor_elaborations)
                    {
                        Ok(result) => retained = result,
                        Err(error) => {
                            eprintln!("ancestor paper elaboration pending for {repo}: {error}")
                        }
                    }
                }
                if !elaboration_retention::project(
                    &mut retained,
                    row,
                    http,
                    &bin,
                    &checkout,
                    &origin,
                    info,
                    head,
                    &manifest,
                    &checked,
                    temp.path(),
                )? {
                    diagnostics.push(pending(repo, work, Some(id), "preserve successful pinned closed-Prop elaboration for this exact validation input and owner admission"));
                    continue;
                }
            }
            row["state"] = json!("ready");
            row["solution_path"] = json!(format!("lean/proofs/{id}/Solution.lean"));
            row["contribution_url"] = json!(format!(
                "https://github.com/{repo}/tree/{}/lean",
                path_url(branch)
            ));
        } else {
            diagnostics.push(pending(repo, work, Some(id), "preserve the independent source proposal/audit and its merged protected owner admission PR"));
        }
    }
    Ok(rows.into_values().collect())
}

fn settle_proofs(row: &mut Value) -> bool {
    let written_result = row["kind"] == "written_result";
    let proofs = row["proofs"].as_array_mut().unwrap();
    proofs.sort_by_key(|p| (s(&p["checked_at"]).to_owned(), s(&p["pull_url"]).to_owned()));
    let Some(proof) = proofs.first() else {
        return false;
    };
    let state = match s(&proof["outcome"]) {
        "proved" => "verified",
        "disproved" if written_result => "source_conflict",
        _ => "disproved",
    };
    row["state"] = json!(state);
    row.as_object_mut().unwrap().remove("contribution_url");
    true
}

fn pending(repo: &str, work: &Value, target: Option<&str>, reason: &str) -> Value {
    let mut row =
        json!({"repository":repo,"work":work["work"],"state":"preparing","reason":reason});
    if let Some(id) = target {
        row["target"] = json!(id);
    }
    row
}

pub fn discover(
    output: &Path,
    mapping: &Value,
    selected: &BTreeMap<String, Value>,
    config: &Value,
    http: &Http,
) -> Result<()> {
    let reader = http.paper_source_reader()?;
    let http = &reader;
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    let mut diagnostics = Vec::new();
    for (work_id, work) in selected {
        let candidates = discovery_candidates(work, mapping);
        let Some(first) = candidates.first() else {
            continue;
        };
        // Resolve navigation before reading raw content: an immutable archive
        // association may be the old address of an external author's repository.
        // Provider metadata remains untrusted until inspect authenticates the
        // exact installed continuity, revision and archive association.
        let mut failed = false;
        for repo in &candidates {
            let attempt = (|| -> Result<Option<Vec<Value>>> {
                let info = location::source_repository(http, repo)?;
                let current = s(&info["full_name"]);
                ensure(repository(current), "invalid current paper repository")?;
                let Some(bytes) = raw(http, current, "HEAD", REGISTRY)? else {
                    return Ok(None);
                };
                let archive = output
                    .join("papers")
                    .join(s(&mapping[work_id]))
                    .join("source.archive");
                let mut attempt_diagnostics = vec![];
                let targets = inspect(
                    http,
                    repo,
                    &info,
                    work,
                    &archive,
                    config,
                    &bytes,
                    &mut attempt_diagnostics,
                )?;
                diagnostics.extend(attempt_diagnostics);
                Ok(Some(targets))
            })();
            match attempt {
                Ok(None) => continue,
                Ok(Some(targets)) => {
                    for target in targets {
                        ensure(
                            seen.insert(s(&target["identity"]).to_ascii_lowercase()),
                            "duplicate original paper target identity",
                        )?;
                        rows.push(target);
                    }
                    failed = false;
                    break;
                }
                Err(error) => {
                    failed = true;
                    eprintln!("paper target discovery pending for {repo}: {error}");
                }
            }
        }
        if failed {
            diagnostics.push(pending(
                first,
                work,
                None,
                "restore the pinned registry, authenticated location and published source bindings",
            ));
        }
    }
    rows.sort_by_key(|row| s(&row["identity"]).to_owned());
    let snapshot = read(&output.join("catalog/snapshot.json"))?;
    let feed = json!({"schema":"mathesis.paper-targets-index.v1","generated_at":snapshot["time"],"targets":rows,"pending":diagnostics});
    let bytes = feed::encode(feed)?;
    atomic(&output.join("catalog").join(FEED), &bytes)?;
    atomic(&output.join("site").join(FEED), &bytes)
}

#[cfg(test)]
mod caller_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_canonical_proof_tags_identify_negative_hold_groups() {
        let head = "a".repeat(40);
        assert_eq!(
            proof_release_pr(&json!({"tag_name":format!("paper-proof-pr-7-{head}")})),
            Some(7)
        );
        for tag in [
            format!("paper-proof-pr-0-{head}"),
            format!("paper-proof-pr-07-{head}"),
            format!("paper-proof-pr-7-{head}-extra"),
            format!("paper-proof-pr-7-{}", "a".repeat(39)),
            "paper-proof-pr-7".into(),
            format!("unrelated-7-{head}"),
        ] {
            assert_eq!(proof_release_pr(&json!({"tag_name":tag})), None);
        }
    }

    #[test]
    fn repository_address_alias_cannot_reassign_a_paper_target_origin() {
        let old = "fixture-owner/example";
        let new = "fixture-owner/a-useful-theorem-zenodo-100";
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/paper-targets/inputs.json"))
                .unwrap();
        let manifest = &fixture["registry"];
        let original = packed(manifest);
        validate_repository_origin(old, manifest).unwrap();
        let error = validate_repository_origin(new, manifest).unwrap_err();
        assert!(error.to_string().contains("aliases cannot migrate"));
        assert_eq!(packed(manifest), original);
        let mut malformed = manifest.clone();
        malformed["schema"] = json!("unsupported");
        assert!(validate_repository_origin(old, &malformed).is_err());
    }

    #[test]
    fn public_feed_contract_is_source_bound_and_preparing_by_default() {
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/paper-targets/inputs.json"))
                .unwrap();
        let mut row = target_row(
            &fixture["work"],
            "fixture-owner/example",
            s(&fixture["head"]),
            &fixture["registry"],
            "example",
            &fixture["registry"]["targets"]["example"],
        )
        .unwrap();
        row["registry_sha256"] = fixture["registry_sha256"].clone();
        let generated = json!({"schema":"mathesis.paper-targets-index.v1","generated_at":"2026-11-30T00:00:00Z","targets":[row],"pending":[]});
        let expected: Value =
            serde_json::from_str(include_str!("../tests/fixtures/paper-targets/feed.json"))
                .unwrap();
        assert_eq!(generated, expected);
        assert_eq!(generated["targets"][0]["state"], "preparing");
        assert!(generated["targets"][0]["contribution_url"].is_null());
        assert_eq!(
            discovered_repository(
                &fixture["work"],
                &json!({"example":"different-owned-repository"})
            )
            .as_deref(),
            Some("fixture-owner/example")
        );
        let mut changed = fixture["work"].clone();
        changed["repository_url"] = json!("https://github.com/fixture-owner/example/../../other");
        assert!(discovered_repository(&changed, &json!({})).is_none());
        changed["source"]["sha256"] = Value::Null;
        assert!(target_row(
            &changed,
            "fixture-owner/example",
            s(&fixture["head"]),
            &fixture["registry"],
            "example",
            &fixture["registry"]["targets"]["example"]
        )
        .is_err());
    }

    #[test]
    fn edition_binding_checks_original_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("source.archive");
        atomic(&path, b"synthetic source fixture\n").unwrap();
        let digest = json!(sha(b"synthetic source fixture\n"));
        let source = json!({"path":"note.tex","sha256":digest});
        assert!(
            !source_in_archive(&path, &digest, 1, &source).unwrap(),
            "a complete archive digest never substitutes for an exact ZIP member"
        );
        assert!(source_in_archive(&path, &json!("1".repeat(64)), 1, &source).is_err());
        atomic(&path, b"different bytes\n").unwrap();
        assert!(source_in_archive(&path, &digest, 1, &source).is_err());
    }

    #[test]
    fn archive_member_binding_uses_the_exact_current_edition_for_every_state() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("source.zip");
        let source_bytes = b"synthetic source fixture\n";
        atomic(&temp.path().join("note.tex"), source_bytes).unwrap();
        cmd(&["zip", "-q", "source.zip", "note.tex"], Some(temp.path())).unwrap();
        let archive_hash = json!(sha(&fs::read(&path).unwrap()));
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/paper-targets/inputs.json"))
                .unwrap();
        let mut work = fixture["work"].clone();
        work["current_version"] = json!(2);
        work["source"]["sha256"] = archive_hash.clone();
        for state in ["preparing", "ready"] {
            for (member, digest, expected) in [
                ("note.tex", sha(source_bytes), true),
                ("manuscript/note.tex", sha(source_bytes), true),
                ("versions/v2/manuscript/note.tex", sha(source_bytes), true),
                ("missing.tex", sha(source_bytes), false),
                ("missing.tex", s(&archive_hash).into(), false),
                ("note.tex", s(&archive_hash).into(), false),
                ("manuscript/note.tex", s(&archive_hash).into(), false),
                ("versions/v1/manuscript/note.tex", sha(source_bytes), false),
                ("versions/v3/manuscript/note.tex", sha(source_bytes), false),
                (
                    "versions/v1/manuscript/note.tex",
                    s(&archive_hash).into(),
                    false,
                ),
                ("note.tex", "b".repeat(64), false),
            ] {
                let mut registry = fixture["registry"].clone();
                let target = &mut registry["targets"]["example"];
                target["state"] = json!(state);
                target["source"]["path"] = json!(member);
                target["source"]["sha256"] = json!(digest);
                let mut diagnostics = vec![];
                let rows = source_bound_rows(
                    s(&registry["repository"]),
                    s(&fixture["head"]),
                    &work,
                    &path,
                    &registry,
                    s(&fixture["registry_sha256"]),
                    &mut diagnostics,
                )
                .unwrap();
                assert_eq!(rows.contains_key("example"), expected, "{state}: {member}");
                assert_eq!(diagnostics.is_empty(), expected, "{state}: {member}");
                if !expected {
                    assert_eq!(diagnostics[0]["target"], "example");
                    assert_eq!(
                        diagnostics[0]["reason"],
                        "bind the exact manuscript in the published source edition"
                    );
                }
            }
        }
    }

    #[test]
    fn elaboration_binds_exact_target_checker_environment_and_original_bytes() {
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/paper-targets/inputs.json"))
                .unwrap();
        let registry = &fixture["registry"];
        let head = s(&fixture["head"]);
        let repo = s(&registry["repository"]);
        let target = &registry["targets"]["example"];
        let temp = tempfile::tempdir().unwrap();
        let files = json!({"lean-toolchain": "1".repeat(64), "lakefile.toml": "2".repeat(64), "lake-manifest.json": "3".repeat(64)});
        write(
            &temp.path().join("environment.json"),
            &registry["environment"],
        )
        .unwrap();
        write(&temp.path().join("environment-files.json"), &files).unwrap();
        let receipt = json!({"schema":"mathesis.target-elaboration.v1","environment":registry["environment"],"environment_files":files,"targets":{"example":target["target_digest"]},"closed_prop_guard":true,"checked_at":"2026-11-30T00:00:00Z"});
        let original = packed(&receipt);
        let record = json!({"schema":"mathesis.paper-elaboration-evidence.v1","repository":repo,"revision":head,"harness_revision":registry["harness_revision"],"elaboration_sha256":sha(&original)});
        assert_eq!(
            elaboration_matches(&record, &original, repo, head, registry, temp.path()).unwrap(),
            receipt
        );
        for (key, value) in [
            ("revision", json!("a".repeat(39))),
            ("repository", json!("other/repo")),
            ("harness_revision", json!("b".repeat(40))),
            ("elaboration_sha256", json!("a".repeat(64))),
        ] {
            let mut changed = record.clone();
            changed[key] = value;
            assert!(
                elaboration_matches(&changed, &original, repo, head, registry, temp.path())
                    .is_err()
            );
        }
        for (key, value) in [
            ("targets", json!({"example":"b".repeat(64)})),
            ("environment", json!({"different":true})),
            ("environment_files", json!({})),
            ("closed_prop_guard", json!(false)),
        ] {
            let mut changed = receipt.clone();
            changed[key] = value;
            let bytes = packed(&changed);
            let mut metadata = record.clone();
            metadata["elaboration_sha256"] = json!(sha(&bytes));
            assert!(
                elaboration_matches(&metadata, &bytes, repo, head, registry, temp.path()).is_err()
            );
        }
    }

    #[test]
    fn maintenance_elaboration_requires_exact_branch_and_completed_step() {
        let repo = "fixture-owner/example";
        let head = "a".repeat(40);
        let execution = json!({"workflow_id":1,"run_id":2,"run_attempt":1,"run_url":"https://github.com/fixture-owner/example/actions/runs/2","artifact_digest":format!("sha256:{}", "b".repeat(64))});
        let run = json!({"workflow_id":1,"id":2,"run_attempt":1,"event":"push","conclusion":"success","status":"completed","path":WORKFLOW,"head_sha":head,"head_branch":"main","repository":{"full_name":repo},"html_url":execution["run_url"]});
        let workflow = json!({"id":1});
        assert!(elaboration_run_matches(
            &execution,
            &run,
            &workflow,
            repo,
            "main",
            &head,
            &RepositoryOrigin::strict(repo)
        ));
        for (key, value) in [
            ("head_sha", json!("b".repeat(40))),
            ("head_branch", json!("other")),
            ("event", json!("pull_request_target")),
            ("conclusion", json!("failure")),
            ("path", json!(".github/workflows/other.yml")),
            ("run_attempt", json!(2)),
        ] {
            let mut changed = run.clone();
            changed[key] = value;
            assert!(!elaboration_run_matches(
                &execution,
                &changed,
                &workflow,
                repo,
                "main",
                &head,
                &RepositoryOrigin::strict(repo)
            ));
        }
        let mut jobs = json!({"jobs":[{"name":"Paper contribution checks","conclusion":"success","steps":[{"name":"Extract target statements for maintenance validation","conclusion":"success"},{"name":"Preserve actual inputs and receipts","conclusion":"success"}]}]});
        assert!(elaboration_job_matches(&jobs));
        jobs["jobs"][0]["steps"][0]["conclusion"] = json!("skipped");
        assert!(!elaboration_job_matches(&jobs));
    }

    #[test]
    fn green_arbitrary_workflow_and_maintenance_events_are_not_proof_evidence() {
        let repo = "fixture-owner/example";
        let head = "a".repeat(40);
        let execution = json!({"workflow_id":1,"run_id":2,"run_attempt":1,"run_url":"https://github.com/fixture-owner/example/actions/runs/2"});
        let run = json!({"workflow_id":1,"id":2,"run_attempt":1,"event":"pull_request_target","conclusion":"success","status":"completed","path":WORKFLOW,"head_sha":head,"repository":{"full_name":repo},"html_url":execution["run_url"]});
        let workflow = json!({"id":1});
        assert!(proof_run_matches(
            &execution,
            &run,
            &workflow,
            repo,
            &head,
            &RepositoryOrigin::strict(repo)
        ));
        for (key, value) in [
            ("path", json!(".github/workflows/arbitrary.yml")),
            ("event", json!("push")),
            ("conclusion", json!("failure")),
            ("head_sha", json!("b".repeat(40))),
            ("workflow_id", json!(3)),
            ("run_attempt", json!(2)),
        ] {
            let mut altered = run.clone();
            altered[key] = value;
            assert!(
                !proof_run_matches(
                    &execution,
                    &altered,
                    &workflow,
                    repo,
                    &head,
                    &RepositoryOrigin::strict(repo)
                ),
                "{key}"
            );
        }
        let steps = [
            "Read candidate Git objects and select the target",
            "Check the exact proof in the offline sandbox",
            "Preserve actual inputs and receipts",
        ];
        let mut jobs = json!({"jobs":[{"name":"Paper contribution checks","conclusion":"success","steps":steps.iter().map(|name|json!({"name":name,"conclusion":"success"})).collect::<Vec<_>>()}]});
        assert!(proof_job_matches(&jobs));
        jobs["jobs"][0]["steps"][1]["conclusion"] = json!("skipped");
        assert!(
            !proof_job_matches(&jobs),
            "maintenance elaboration is not verification"
        );
    }
}
