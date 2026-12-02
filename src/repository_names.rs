//! Owner-operated historical name migration. A rename changes navigation only.
//! Provider IDs, Git history, source bytes and enrolled target origins survive.
use crate::{
    collection,
    common::*,
    doi::{self, Fetch},
    github::{Api, ORG, SITE},
    publisher,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

const SCHEMA: &str = "mathesis.repository-name-migration.v1";
const REGISTRY: &str = "lean/targets.json";
const CONTINUITY: &str = "lean/repository-continuity.json";
const HUB: &str = "mathesis-papers.github.io";
const CAP: usize = 128 * 1024 * 1024;
mod adoption;
pub use adoption::adopt_source;

fn metadata(api: &mut dyn Api, name: &str) -> Result<Value> {
    let info = api
        .repo(name, false)?
        .ok_or_else(|| Error::Invalid("missing paper repository".into()))?;
    validate_metadata(&info, name)?;
    Ok(info)
}

fn validate_metadata(info: &Value, name: &str) -> Result<()> {
    ensure(
        info["full_name"] == format!("{ORG}/{name}")
            && info["id"].as_u64().is_some_and(|id| id > 0)
            && info["private"] == false
            && info["archived"] == false
            && info["default_branch"] == "main",
        "migration requires the exact public active paper repository",
    )
}

fn checked_blob(
    api: &mut dyn Api,
    name: &str,
    state: &crate::github::State,
    path: &str,
) -> Result<Vec<u8>> {
    let entry = state
        .entries
        .get(path)
        .ok_or_else(|| Error::Invalid(format!("missing {path}")))?;
    ensure(
        entry["type"] == "blob" && entry["mode"] == "100644",
        "migration input must be an ordinary Git blob",
    )?;
    let bytes = api.blob(name, entry)?;
    ensure(
        bytes.len() <= CAP && blob_sha(&bytes) == entry["sha"],
        "migration blob differs",
    )?;
    Ok(bytes)
}

fn verified_name(work: &Value, fetch: &dyn Fetch) -> Result<(String, Value)> {
    let doi = s(&work["doi"]);
    let id = doi
        .strip_prefix("10.5281/zenodo.")
        .filter(|id| matches(r"^[1-9][0-9]*$", id))
        .ok_or_else(|| {
            Error::Invalid("no exact-version Zenodo DOI; retain the existing name".into())
        })?;
    let record: Value = serde_json::from_slice(&fetch.fetch(
        &format!("https://zenodo.org/api/records/{id}"),
        2 * 1024 * 1024,
    )?)?;
    ensure(
        record["id"].as_u64().map(|id| id.to_string()).as_deref() == Some(id),
        "DOI registry identity differs",
    )?;
    let expected = json!({"pdf":work["pdf"],"source":work["source"]});
    for kind in ["pdf", "source"] {
        ensure(
            expected[kind]["bytes"]
                .as_u64()
                .is_some_and(|n| n > 0 && n <= CAP as u64)
                && matches(r"^[a-f0-9]{64}$", s(&expected[kind]["sha256"])),
            "invalid frozen paper descriptor",
        )?;
    }
    let verified = doi::verify_record(&record, work, &expected, fetch)?;
    let evidence = json!({"schema":"mathesis.paper-doi-discovery.v1","status":"verified",
        "work":work["work"],"title":work["title"],"version":work["current_version"],
        "catalog_doi":work["doi"],"concept_doi":verified["concept_doi"],
        "version_doi":verified["doi"],"files":verified["files"]});
    let mut row = work.clone();
    row["repository_naming_evidence"] = evidence.clone();
    let planned = publisher::plan_repositories(
        &json!({}),
        &[s(&work["work"]).into()],
        &BTreeMap::from([(s(&work["work"]).into(), row)]),
        "doi-title-v1",
    )?;
    Ok((s(&planned[s(&work["work"])]).into(), evidence))
}

fn paper_matches(paper: &Value, work: &Value) -> Result<()> {
    for field in ["work", "current_version", "authors", "license"] {
        ensure(paper["work"][field] == work[field], format!("published paper {field} differs from catalog; complete the ordinary publisher first"))?;
    }
    ensure(
        paper["work"]["title"]
            .as_str()
            .is_some_and(|title| !title.trim().is_empty()),
        "original paper title is missing",
    )?;
    for field in ["doi", "concept_doi"] {
        ensure(
            paper["work"][field].is_null() || paper["work"][field] == work[field],
            format!("published paper {field} conflicts with the verified catalog identity"),
        )?;
    }
    for kind in ["pdf", "source"] {
        ensure(
            paper["work"][kind]["sha256"] == work[kind]["sha256"]
                && paper["work"][kind]["bytes"] == work[kind]["bytes"],
            "published frozen paper differs from catalog",
        )?;
    }
    Ok(())
}

fn root_binding(paper: &Value, work: &Value, concept: &Value) -> Result<()> {
    let root = &paper["work"];
    ensure(
        root["work"] == work["work"],
        "original repository work differs",
    )?;
    ensure(
        !root["current_version"]
            .as_u64()
            .is_some_and(|version| version > work["current_version"].as_u64().unwrap_or(0)),
        "repository already contains a newer root edition; refresh the catalog first",
    )?;
    ensure(
        root["concept_doi"].is_null() || root["concept_doi"] == *concept,
        "original root concept DOI conflicts with the verified archive",
    )?;
    ensure(
        root["current_version"] != work["current_version"]
            || root["doi"].is_null()
            || root["doi"] == work["doi"],
        "original root exact-version DOI conflicts with the verified archive",
    )
}

fn frozen_files(
    api: &mut dyn Api,
    name: &str,
    state: &crate::github::State,
    paper: &Value,
    work: &Value,
    prefix: &str,
) -> Result<BTreeMap<String, String>> {
    let mut blobs = BTreeMap::new();
    for kind in ["pdf", "source"] {
        let info = &paper["files"][kind];
        let path = info["original_path"]
            .as_str()
            .or_else(|| info["path"].as_str())
            .unwrap_or(if kind == "pdf" {
                "paper.pdf"
            } else {
                "source.archive"
            });
        let path = format!("{prefix}{path}");
        safe_path(&path)?;
        let bytes = checked_blob(api, name, state, &path)?;
        ensure(
            sha(&bytes) == work[kind]["sha256"] && bytes.len() == work[kind]["bytes"],
            format!("repository frozen {kind} bytes differ from the verified archive"),
        )?;
        blobs.insert(kind.into(), blob_sha(&bytes));
    }
    Ok(blobs)
}

fn original_pdf(
    api: &mut dyn Api,
    navigation: &str,
    state: &crate::github::State,
    root: &Value,
    row: &Value,
    edition_blobs: &BTreeMap<String, String>,
) -> Result<Value> {
    let work = &row["work"];
    let old = s(&row["old"]);
    let edition_path = row["edition_paper_path"].as_str().unwrap_or("paper.json");
    let descriptor = &root["files"]["pdf"];
    let path = descriptor["original_path"]
        .as_str()
        .or_else(|| descriptor["path"].as_str())
        .unwrap_or("paper.pdf");
    safe_path(path)?;
    let hash = descriptor["sha256"]
        .as_str()
        .or_else(|| root["work"]["pdf"]["sha256"].as_str())
        .unwrap_or("");
    let bytes = descriptor["bytes"]
        .as_u64()
        .or_else(|| root["work"]["pdf"]["bytes"].as_u64())
        .unwrap_or(0);
    ensure(
        matches(r"^[a-f0-9]{64}$", hash) && bytes > 0 && bytes <= CAP as u64,
        "original PDF descriptor is incomplete",
    )?;
    let blob = if edition_path == "paper.json" {
        ensure(
            work["pdf"]["sha256"] == hash && work["pdf"]["bytes"] == bytes,
            "current root PDF differs from its verified edition",
        )?;
        edition_blobs["pdf"].clone()
    } else {
        let source = checked_blob(api, navigation, state, path)?;
        ensure(
            sha(&source) == hash && source.len() as u64 == bytes,
            "original root PDF bytes differ",
        )?;
        blob_sha(&source)
    };
    if path != "paper.pdf" {
        ensure(
            blob_sha(&checked_blob(api, navigation, state, "paper.pdf")?) == blob,
            "original public paper.pdf differs from the root PDF descriptor",
        )?;
    }
    let url = if work["pdf"]["sha256"] == hash && work["pdf"]["bytes"] == bytes {
        s(&row["naming_evidence"]["files"]["pdf"]["url"]).to_owned()
    } else {
        let path = path.split('/').map(urlpart).collect::<Vec<_>>().join("/");
        format!(
            "https://raw.githubusercontent.com/{ORG}/{old}/{}/{path}",
            s(&row["revision"])
        )
    };
    Ok(json!({"path":path,"bytes":bytes,"sha256":hash,"git_blob_sha":blob,"url":url}))
}

fn candidate(api: &mut dyn Api, fetch: &dyn Fetch, work: &Value, old: &str) -> Result<Value> {
    // Existing allocations retain their address across ordinary title/version
    // changes, just as the normal publisher's naming policy does.
    if matches(r"^10\.5281-zenodo\.[1-9][0-9]*-[a-z0-9][a-z0-9-]*$", old) {
        return Ok(
            json!({"status":"unchanged","old":old,"new":old,"reason":"existing DOI-title allocation retained"}),
        );
    }
    let (new, evidence) = verified_name(work, fetch)?;
    if new.eq_ignore_ascii_case(old) {
        return Ok(json!({"status":"unchanged","old":old,"new":new}));
    }
    let info = metadata(api, old)?;
    let state = api.state(old)?;
    full_sha(&state.parent)?;
    let paper_bytes = checked_blob(api, old, &state, "paper.json")?;
    let paper: Value = serde_json::from_slice(&paper_bytes)?;
    root_binding(&paper, work, &evidence["concept_doi"])?;
    let edition_path = if paper["work"]["current_version"] != work["current_version"]
        || ["pdf", "source"]
            .into_iter()
            .any(|kind| paper["work"][kind]["sha256"].is_null())
    {
        format!(
            "versions/v{}/publication/paper.json",
            work["current_version"]
        )
    } else {
        "paper.json".into()
    };
    let edition_bytes = if edition_path == "paper.json" {
        paper_bytes.clone()
    } else {
        checked_blob(api, old, &state, &edition_path)?
    };
    let edition: Value = serde_json::from_slice(&edition_bytes)?;
    let prefix = edition_path.strip_suffix("paper.json").unwrap();
    paper_matches(&edition, work)?;
    let edition_blobs = frozen_files(api, old, &state, &edition, work, prefix)?;
    let mut row = json!({"status":"ready","work":work,"old":old,"new":new,
        "repository_id":info["id"],"revision":state.parent,"tree":state.tree,
        "paper_sha256":sha(&paper_bytes),"original_title":paper["work"]["title"],
        "catalog_title":work["title"],"edition_paper_path":edition_path,
        "edition_paper_sha256":sha(&edition_bytes),"naming_evidence":evidence});
    row["root_pdf"] = original_pdf(api, old, &state, &paper, &row, &edition_blobs)?;
    if state.entries.contains_key(REGISTRY) {
        // Empty enrolled registries have the same immutable-origin contract.
        // Only the owning native adapter can authenticate an admitted rename.
        let registry_bytes = checked_blob(api, old, &state, REGISTRY)?;
        let registry: Value = serde_json::from_slice(&registry_bytes)?;
        if !state.entries.contains_key(CONTINUITY) {
            row["status"] = json!("owner_admission_required");
            row["reason"] = json!("adopt the compatible checker, then admit exact same-provider location continuity through the protected owner PR");
            row["registry_sha256"] = json!(sha(&registry_bytes));
        } else {
            let bytes = checked_blob(api, old, &state, CONTINUITY)?;
            let origin = crate::paper_targets::location::authenticate_repository_origin(
                &format!("{ORG}/{old}"),
                &registry,
                &info,
                &state.parent,
                Some(&bytes),
            )?;
            ensure(
                origin.origin() == s(&registry["repository"]),
                "native registry origin differs",
            )?;
            let continuity: Value = serde_json::from_slice(&bytes)?;
            ensure(
                continuity["current_repository"] == format!("{ORG}/{new}"),
                "existing continuity admits a different destination",
            )?;
            row["registry_sha256"] = json!(sha(&registry_bytes));
            row["continuity_sha256"] = json!(sha(&bytes));
        }
    }
    if row["status"] == "ready" {
        ensure(
            api.repo(&new, true)?.is_none(),
            "destination already exists; do not replace or create repositories",
        )?;
    }
    Ok(row)
}

// A late archive citation is a version-bound sidecar. Read its actual authority
// without rewriting the original snapshot, manuscript or review identities.
fn candidate_with_citation(
    api: &mut dyn Api,
    fetch: &dyn Fetch,
    work: &Value,
    old: &str,
    base: &str,
) -> Result<Value> {
    if !work["doi"].is_null() || base.is_empty() {
        return candidate(api, fetch, work, old);
    }
    let base = url::Url::parse(base)
        .map_err(|_| Error::Invalid("invalid public citation origin".into()))?;
    ensure(
        base.scheme() == "https"
            && base.username().is_empty()
            && base.password().is_none()
            && base.path() == "/"
            && base.query().is_none()
            && base.fragment().is_none(),
        "invalid public citation origin",
    )?;
    let url = format!(
        "{}/api/v1/collected-papers/{}",
        base.origin().ascii_serialization(),
        urlpart(s(&work["work"]))
    );
    let bytes = fetch.fetch(&url, 2 * 1024 * 1024)?;
    let current: Value = serde_json::from_slice(&bytes)?;
    ensure(
        current["id"] == work["work"]
            && same_version(&current["revision"], &work["current_version"])
            && current["license"] == work["license"],
        "late citation belongs to a changed source identity/version/license",
    )?;
    for kind in ["pdf", "source"] {
        ensure(
            current[kind]["sha256"] == work[kind]["sha256"]
                && current[kind]["bytes"] == work[kind]["bytes"],
            "late citation belongs to different frozen manuscript bytes",
        )?;
    }
    let Some(doi) = current["archive"]["doi"].as_str() else {
        return candidate(api, fetch, work, old);
    };
    let mut cited = work.clone();
    cited["doi"] = json!(doi);
    if cited["concept_doi"].is_null() {
        cited["concept_doi"] = current["archive"]["concept_doi"].clone();
    }
    let mut row = candidate(api, fetch, &cited, old)?;
    row["citation_observation"] = json!({"url":url,"sha256":sha(&bytes),"response":String::from_utf8(bytes).map_err(|_|Error::Invalid("public citation response is not UTF-8".into()))?});
    Ok(row)
}

pub fn prepare(root: &Path, output: &Path, api: &mut dyn Api, fetch: &dyn Fetch) -> Result<Value> {
    prepare_inner(root, output, api, fetch, false, None)
}

pub fn retry_blocked(
    root: &Path,
    output: &Path,
    api: &mut dyn Api,
    fetch: &dyn Fetch,
) -> Result<Value> {
    prepare_inner(root, output, api, fetch, true, None)
}

/// Refresh one independently advanced repository before the rename journal is
/// started. Preserve the prior discovery; never change an existing operation.
pub fn refresh_work(
    root: &Path,
    output: &Path,
    receipts: &Path,
    work: &str,
    api: &mut dyn Api,
    fetch: &dyn Fetch,
) -> Result<Value> {
    ensure(
        !receipts.exists(),
        "migration journal already exists; retain its frozen plan",
    )?;
    ensure(
        !read(output)?["rows"][work].is_null(),
        "refresh requires an existing discovery",
    )?;
    prepare_inner(root, output, api, fetch, true, Some(work))
}

fn prepare_inner(
    root: &Path,
    output: &Path,
    api: &mut dyn Api,
    fetch: &dyn Fetch,
    retry: bool,
    refresh: Option<&str>,
) -> Result<Value> {
    let mapping = read(&root.join("repositories.json"))?;
    let works = read(&root.join("works.json"))?;
    let publisher = read(&root.join("publisher.json"))?;
    let context = json!({"mapping":mapping,"works":works,"publisher":publisher});
    let mut plan = if output.is_file() {
        let plan = read(output)?;
        ensure(
            plan["schema"] == SCHEMA && plan["context_digest"] == digest(&context),
            "migration context changed; preserve the original plan and prepare a new one",
        )?;
        plan
    } else {
        json!({"schema":SCHEMA,"context_digest":digest(&context),"mapping":mapping,
            "aliases":publisher["repository_aliases"],"rows":{},"completed":false})
    };
    // Derived collision checks belong to the whole completed discovery, not an
    // intermediate retry checkpoint. A crash must leave that plan unapplyable.
    plan["completed"] = json!(false);
    for field in ["proposed_mapping", "proposed_aliases"] {
        plan.as_object_mut().unwrap().remove(field);
    }
    write(output, &plan)?;
    for work in arr(&works["works"]) {
        let id = s(&work["work"]);
        let old = s(&mapping[id]);
        ensure(!old.is_empty(), "work missing durable repository mapping")?;
        let previous = plan["rows"][id].clone();
        if refresh.is_some_and(|wanted| wanted != id) {
            continue;
        }
        let legacy_edition = previous["status"] == "ready"
            && previous["root_pdf"].is_null()
            && previous["edition_paper_path"]
                .as_str()
                .is_some_and(|path| path != "paper.json");
        if refresh.is_none()
            && !previous.is_null()
            && (!retry
                || (!legacy_edition
                    && !matches!(
                        s(&previous["status"]),
                        "blocked" | "owner_admission_required"
                    )))
        {
            continue;
        }
        let mut row = candidate_with_citation(api, fetch, work, old, s(&publisher["api_base"]))
            .unwrap_or_else(
                |error| json!({"status":"blocked","old":old,"reason":error.to_string()}),
            );
        if !previous.is_null() {
            let mut history = arr(&previous["previous_discoveries"]).to_vec();
            let mut old = previous;
            old.as_object_mut().unwrap().remove("previous_discoveries");
            history.push(old);
            row["previous_discoveries"] = json!(history);
        }
        plan["rows"][id] = row;
        write(output, &plan)?;
        eprintln!("repository-names {id}: {}", s(&plan["rows"][id]["status"]));
    }
    // Validate all proposed navigation names together, including retained gaps.
    let mut proposed = mapping.clone();
    let mut aliases = publisher["repository_aliases"].clone();
    if aliases.is_null() {
        aliases = json!({});
    }
    for (work, row) in object(&plan["rows"])? {
        if row["status"] == "ready" {
            proposed[work] = row["new"].clone();
            let mut names = arr(&aliases[work]).to_vec();
            if !names.contains(&row["old"]) {
                names.push(row["old"].clone());
            }
            aliases[work] = json!(names);
        }
    }
    let mut used = std::collections::BTreeSet::new();
    for name in object(&proposed)?.values() {
        ensure(
            used.insert(s(name).to_ascii_lowercase()),
            "proposed repository names collide",
        )?;
    }
    collection::validate_aliases(&proposed, &aliases)?;
    plan["proposed_mapping"] = proposed;
    plan["proposed_aliases"] = aliases;
    plan["completed"] = json!(true);
    write(output, &plan)?;
    Ok(plan)
}

fn plan(path: &Path) -> Result<Value> {
    let plan = read(path)?;
    ensure(
        plan["schema"] == SCHEMA && plan["completed"] == true,
        "migration plan is incomplete",
    )?;
    collection::validate_aliases(&plan["proposed_mapping"], &plan["proposed_aliases"])?;
    Ok(plan)
}

fn compatibility(plan: &Value) -> Result<(Value, Value)> {
    let mut mapping = json!({});
    let mut aliases = json!({});
    for (work, row) in object(&plan["rows"])? {
        if row["status"] == "ready" {
            mapping[work] = row["new"].clone();
            aliases[work] = json!([row["old"]]);
        }
    }
    collection::validate_aliases(&mapping, &aliases)?;
    Ok((mapping, aliases))
}

/// Generate compatibility paths and extend the existing managed 404 alias map.
pub fn redirects(path: &Path, output: &Path, fetch: &dyn Fetch) -> Result<Value> {
    let plan = plan(path)?;
    ensure(!output.exists(), "redirect output must be new")?;
    let temp = tempfile::tempdir()?;
    let mut mapping = json!({});
    let mut aliases = json!({});
    for (work, row) in object(&plan["rows"])? {
        if row["status"] != "ready" {
            continue;
        }
        let name = s(&row["new"]);
        mapping[work] = row["new"].clone();
        aliases[work] = json!([row["old"]]);
        let expected = if row["root_pdf"].is_null() {
            ensure(
                row["edition_paper_path"].as_str().unwrap_or("paper.json") == "paper.json",
                "legacy versioned migration needs its original root PDF pinned before staging",
            )?;
            &row["naming_evidence"]["files"]["pdf"]
        } else {
            &row["root_pdf"]
        };
        // The independently checked DOI supplied the descriptor. Stage the
        // original immutable Git publication, avoiding duplicate archive reads.
        let url = original_pdf_url(s(&row["old"]), s(&row["revision"]));
        let bytes = fetch.fetch(&url, CAP)?;
        ensure(
            expected["sha256"] == sha(&bytes) && expected["bytes"] == bytes.len(),
            "compatibility PDF differs",
        )?;
        atomic(&temp.path().join(name).join("paper.pdf"), &bytes)?;
    }
    collection::redirects(output, &mapping, &aliases, temp.path())?;
    let documents =
        collection::redirect_documents(&plan["proposed_mapping"], &plan["proposed_aliases"])?;
    if let Some(bytes) = documents.get("404.html") {
        atomic(&output.join("404.html"), bytes)?;
    }
    let inventory: Value = files(output, &[])?
        .into_iter()
        .map(|(path, bytes)| (path, json!(sha(&bytes))))
        .collect();
    Ok(
        json!({"schema":"mathesis.repository-redirect-stage.v1","plan_digest":digest(&plan),"files":inventory}),
    )
}

fn no_live_publisher(api: &mut dyn Api) -> Result<()> {
    for status in ["in_progress", "queued", "waiting", "pending", "requested"] {
        let result = api.call("GET", &format!("/repos/{ORG}/catalog/actions/workflows/publish.yml/runs?status={status}&per_page=100"), None, false)?.unwrap();
        ensure(
            result["total_count"] == 0,
            "ordinary publisher is active; retain its handle and finish before renaming",
        )?;
    }
    Ok(())
}

// Constructed only from an actual complete Git tree and completed Pages build.
// Its immutable Git blob IDs let a batch avoid refetching identical alias files.
struct CheckedHub {
    state: crate::github::State,
}
impl CheckedHub {
    fn load(api: &mut dyn Api, plan: &Value) -> Result<Self> {
        let state = api.state(HUB)?;
        let build = api
            .call(
                "GET",
                &format!("/repos/{ORG}/{HUB}/pages/builds/latest"),
                None,
                false,
            )?
            .unwrap();
        ensure(
            build["status"] == "built" && build["commit"] == state.parent,
            "compatibility Pages publication has not completed at the current hub revision",
        )?;
        let (mapping, aliases) = compatibility(plan)?;
        let mut documents = collection::redirect_documents(&mapping, &aliases)?;
        documents.insert(
            "404.html".into(),
            collection::redirect_documents(&plan["proposed_mapping"], &plan["proposed_aliases"])?
                ["404.html"]
                .clone(),
        );
        let checked = Self { state };
        for (path, bytes) in documents {
            checked.blob(&path, &blob_sha(&bytes))?;
        }
        Ok(checked)
    }
    fn blob(&self, path: &str, expected: &str) -> Result<()> {
        ensure(
            self.state.entries.get(path).is_some_and(|entry| {
                entry["type"] == "blob" && entry["mode"] == "100644" && entry["sha"] == expected
            }),
            "compatibility Git blob differs from its exact generated or verified source bytes",
        )
    }
    fn current(&self, api: &mut dyn Api) -> Result<()> {
        let head = api
            .call(
                "GET",
                &format!(
                    "/repos/{ORG}/{HUB}/git/ref/heads/{}",
                    urlpart(&self.state.branch)
                ),
                None,
                false,
            )?
            .unwrap();
        ensure(
            head["object"]["sha"] == self.state.parent,
            "compatibility site changed during migration",
        )
    }
}

/// Every replay observes the immutable provider ID before deciding to write.
pub fn apply(
    path: &Path,
    receipts: &Path,
    work: &str,
    api: &mut dyn Api,
    fetch: &dyn Fetch,
) -> Result<Value> {
    let plan = plan(path)?;
    no_live_publisher(api)?;
    let hub = CheckedHub::load(api, &plan)?;
    apply_checked(&plan, receipts, work, api, fetch, &hub)
}

pub fn apply_pending(
    path: &Path,
    receipts: &Path,
    limit: usize,
    api: &mut dyn Api,
    fetch: &dyn Fetch,
) -> Result<Value> {
    ensure(
        (1..=500).contains(&limit),
        "migration batch must contain 1..500 papers",
    )?;
    let plan = plan(path)?;
    no_live_publisher(api)?;
    let hub = CheckedHub::load(api, &plan)?;
    let journal = if receipts.is_file() {
        read(receipts)?
    } else {
        json!({})
    };
    if !journal.is_null() && receipts.is_file() {
        ensure(
            journal["schema"] == "mathesis.repository-name-receipts.v1"
                && journal["plan_digest"] == digest(&plan),
            "migration journal belongs to another plan",
        )?;
    }
    let mut observed = Vec::new();
    for (work, row) in object(&plan["rows"])? {
        if row["status"] != "ready" || journal["rows"][work]["state"] == "renamed" {
            continue;
        }
        let receipt = apply_checked(&plan, receipts, work, api, fetch, &hub)?;
        eprintln!("repository-names {work}: {}", s(&receipt["state"]));
        observed.push(receipt);
        if observed.len() == limit {
            break;
        }
    }
    Ok(json!({"schema":"mathesis.repository-name-batch.v1","observed":observed}))
}

fn apply_checked(
    plan: &Value,
    receipts: &Path,
    work: &str,
    api: &mut dyn Api,
    fetch: &dyn Fetch,
    hub: &CheckedHub,
) -> Result<Value> {
    let row = &plan["rows"][work];
    ensure(
        row["status"] == "ready",
        "paper is not admitted for this migration",
    )?;
    let mut journal = adoption::journal(plan, receipts)?;
    let admitted = &journal["source_adoptions"][work];
    let (revision, tree) = adoption::pin(row, admitted)?;
    let (name, evidence) = verified_name(&row["work"], fetch)?;
    ensure(
        name == row["new"] && evidence == row["naming_evidence"],
        "current DOI evidence differs from the frozen migration",
    )?;
    let id = row["repository_id"]
        .as_u64()
        .ok_or_else(|| Error::Invalid("missing provider ID".into()))?;
    let actual = api
        .call("GET", &format!("/repositories/{id}"), None, false)?
        .unwrap();
    let old = s(&row["old"]);
    let new = s(&row["new"]);
    let current = s(&actual["name"]);
    ensure(
        current == old || current == new,
        "provider repository moved outside the admitted migration",
    )?;
    validate_metadata(&actual, current)?;
    let info = actual.clone();
    ensure(info["id"] == id, "provider repository ID changed")?;
    let state = api.state(current)?;
    ensure(
        state.parent == revision && state.tree == tree,
        "paper advanced; prepare a fresh migration without reusing the old provider operation",
    )?;
    adoption::recheck(api, current, row, admitted)?;
    let previous = &journal["rows"][work];
    if !previous.is_null() {
        ensure(
            (previous["state"] == "intent" || previous["state"] == "renamed")
                && previous["repository_id"] == id
                && previous["old"] == old
                && previous["new"] == new
                && (previous["revision"] == revision || previous == &admitted["prior_intent"]),
            "existing migration intent or observation differs",
        )?;
    }
    if !admitted["prior_intent"].is_null() {
        ensure(
            current == new
                && (previous == &admitted["prior_intent"] || previous["state"] == "renamed"),
            "recovered intent must already be at the admitted destination",
        )?;
    }
    if previous["state"] == "renamed" {
        ensure(
            current == new
                && previous["repository_id"] == id
                && previous["old"] == old
                && previous["new"] == new
                && previous["revision"] == revision
                && previous["tree"] == tree,
            "rename observation differs from admitted identity",
        )?;
        return Ok(previous.clone());
    }
    let root_bytes = checked_blob(api, current, &state, "paper.json")?;
    ensure(
        sha(&root_bytes) == row["paper_sha256"],
        "paper metadata changed",
    )?;
    let paper: Value = serde_json::from_slice(&root_bytes)?;
    root_binding(&paper, &row["work"], &evidence["concept_doi"])?;
    let original_title = row.get("original_title").unwrap_or(&row["work"]["title"]);
    ensure(
        paper["work"]["title"] == *original_title
            && (row["catalog_title"].is_null() || row["catalog_title"] == row["work"]["title"]),
        "original or verified catalog title differs from the frozen name plan",
    )?;
    let edition_path = row["edition_paper_path"].as_str().unwrap_or("paper.json");
    ensure(
        edition_path == "paper.json"
            || edition_path
                == format!(
                    "versions/v{}/publication/paper.json",
                    row["work"]["current_version"]
                ),
        "edition descriptor is outside the exact current publication",
    )?;
    let edition_bytes = if edition_path == "paper.json" {
        root_bytes
    } else {
        checked_blob(api, current, &state, edition_path)?
    };
    let expected_edition_sha = row
        .get("edition_paper_sha256")
        .unwrap_or(&row["paper_sha256"]);
    ensure(
        sha(&edition_bytes) == *expected_edition_sha,
        "frozen publication descriptor differs",
    )?;
    let edition: Value = serde_json::from_slice(&edition_bytes)?;
    paper_matches(&edition, &row["work"])?;
    let frozen_blobs = frozen_files(
        api,
        current,
        &state,
        &edition,
        &row["work"],
        edition_path.strip_suffix("paper.json").unwrap(),
    )?;
    if state.entries.contains_key(REGISTRY) {
        let registry_bytes = checked_blob(api, current, &state, REGISTRY)?;
        let bytes = checked_blob(api, current, &state, CONTINUITY)?;
        ensure(
            row["registry_sha256"] == sha(&registry_bytes)
                && row["continuity_sha256"] == sha(&bytes),
            "protected registry/continuity differs",
        )?;
        let registry: Value = serde_json::from_slice(&registry_bytes)?;
        crate::paper_targets::location::authenticate_repository_origin(
            &format!("{ORG}/{current}"),
            &registry,
            &info,
            &state.parent,
            Some(&bytes),
        )?;
    } else {
        ensure(
            row["registry_sha256"].is_null() && row["continuity_sha256"].is_null(),
            "enrolled registry disappeared",
        )?;
    }
    let original = original_pdf(api, current, &state, &paper, row, &frozen_blobs)?;
    if row["root_pdf"].is_null() {
        ensure(
            edition_path == "paper.json",
            "legacy versioned migration needs its original root PDF pinned before applying",
        )?;
    } else {
        ensure(
            original == row["root_pdf"],
            "original public PDF differs from the frozen migration",
        )?;
    }
    hub.blob(&format!("{old}/paper.pdf"), s(&original["git_blob_sha"]))?;
    if current == old {
        ensure(journal["rows"][work]["state"] != "renamed", "repository returned to the original name after a completed migration; preserve its original receipt")?;
        ensure(api.repo(new, true)?.is_none(), "rename destination exists")?;
        no_live_publisher(api)?;
        hub.current(api)?;
        journal["rows"][work] = json!({"state":"intent","repository_id":id,"old":old,"new":new,"revision":state.parent});
        write(receipts, &journal)?;
        // An uncertain response is never blindly replayed: the next invocation
        // GETs /repositories/{id}, then verifies the original unchanged tree.
        api.call(
            "PATCH",
            &format!("/repos/{ORG}/{old}"),
            Some(&json!({"name":new})),
            false,
        )?;
    } else {
        hub.current(api)?;
    }
    let observed = metadata(api, new)?;
    let observed_state = api
        .call(
            "GET",
            &format!("/repos/{ORG}/{new}/branches/main"),
            None,
            false,
        )?
        .unwrap();
    ensure(
        observed["id"] == id
            && observed_state["name"] == "main"
            && observed_state["commit"]["sha"] == state.parent
            && observed_state["commit"]["commit"]["tree"]["sha"] == state.tree,
        "rename observation changed repository identity or Git content",
    )?;
    journal["rows"][work] = json!({"state":"renamed","repository_id":id,"old":old,"new":new,"revision":state.parent,"tree":state.tree,"compatibility_revision":hub.state.parent,"original_pdf":original});
    write(receipts, &journal)?;
    Ok(journal["rows"][work].clone())
}

fn original_pdf_url(repository: &str, revision: &str) -> String {
    format!("https://raw.githubusercontent.com/{ORG}/{repository}/{revision}/paper.pdf")
}

fn alias_pdf(
    config: &Value,
    mapping: &Value,
    work: &str,
) -> Result<Option<(String, Value, String)>> {
    let record = &config["repository_material_locations"][work];
    let pdf = &record["original_alias_pdf"];
    if pdf.is_null() {
        return Ok(None);
    }
    let old = s(&record["original_repository"])
        .strip_prefix(&format!("{ORG}/"))
        .ok_or_else(|| {
            Error::Invalid("original PDF repository is outside its organization".into())
        })?;
    let revision = s(&record["original_revision"]);
    full_sha(revision)?;
    ensure(
        record["schema"] == "mathesis.material-repository-location.v1"
            && record["work"] == work
            && record["current_repository"] == format!("{ORG}/{}", s(&mapping[work]))
            && matches(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$", old)
            && arr(&config["repository_aliases"][work]).contains(&json!(old))
            && record["provider_repository_id"]
                .as_u64()
                .is_some_and(|id| id > 0)
            && record["observation"]["state"] == "renamed"
            && record["observation"]["repository_id"] == record["provider_repository_id"]
            && record["observation"]["old"] == old
            && record["observation"]["new"] == mapping[work]
            && record["observation"]["revision"] == revision
            && record["observation"]["original_pdf"] == *pdf,
        "original PDF differs from its admitted repository migration",
    )?;
    ensure(
        pdf["bytes"]
            .as_u64()
            .is_some_and(|n| n > 0 && n <= CAP as u64)
            && matches(r"^[a-f0-9]{64}$", s(&pdf["sha256"]))
            && matches(r"^[a-f0-9]{40}$", s(&pdf["git_blob_sha"])),
        "original PDF binding is incomplete",
    )?;
    Ok(Some((
        old.into(),
        pdf.clone(),
        original_pdf_url(s(&mapping[work]), revision),
    )))
}

fn check_alias_pdf(bytes: &[u8], pdf: &Value) -> Result<()> {
    ensure(
        pdf["bytes"] == bytes.len()
            && pdf["sha256"] == sha(bytes)
            && pdf["git_blob_sha"] == blob_sha(bytes),
        "original alias PDF bytes differ",
    )
}

/// Ordinary publication must keep each migrated historical PDF at its original
/// bytes, even after the current manuscript advances to a different edition.
pub fn stage_alias_pdfs(
    site: &Path,
    config: &Value,
    mapping: &Value,
    fetch: &dyn Fetch,
) -> Result<()> {
    if config["repository_material_locations"].is_null() {
        return Ok(());
    }
    for work in object(&config["repository_material_locations"])?.keys() {
        if let Some((old, pdf, url)) = alias_pdf(config, mapping, work)? {
            let bytes = fetch.fetch(&url, CAP)?;
            check_alias_pdf(&bytes, &pdf)?;
            atomic(&site.join(old).join("paper.pdf"), &bytes)?;
        }
    }
    Ok(())
}

pub fn verify_alias_pdf(work: &str, plan: &Value, fetch: &dyn Fetch) -> Result<()> {
    if let Some((old, pdf, _)) = alias_pdf(&plan["config"], &plan["mapping"], work)? {
        check_alias_pdf(&fetch.fetch(&format!("{SITE}/{old}/paper.pdf"), CAP)?, &pdf)?;
    }
    Ok(())
}

pub fn controls(path: &Path, receipts: &Path, root: &Path, api: &mut dyn Api) -> Result<Value> {
    let plan = plan(path)?;
    no_live_publisher(api)?;
    ensure(receipts.is_file(), "migration receipts missing")?;
    let journal = adoption::journal(&plan, receipts)?;
    ensure(
        journal["schema"] == "mathesis.repository-name-receipts.v1"
            && journal["plan_digest"] == digest(&plan),
        "migration receipts differ",
    )?;
    let mut mapping = read(&root.join("repositories.json"))?;
    let mut config = read(&root.join("publisher.json"))?;
    for (work, row) in object(&plan["rows"])? {
        if row["status"] != "ready" {
            continue;
        }
        let admitted = &journal["source_adoptions"][work];
        let (revision, tree) = adoption::pin(row, admitted)?;
        ensure(
            journal["rows"][work]["state"] == "renamed"
                && journal["rows"][work]["repository_id"] == row["repository_id"]
                && journal["rows"][work]["old"] == row["old"]
                && journal["rows"][work]["new"] == row["new"]
                && journal["rows"][work]["revision"] == revision
                && journal["rows"][work]["tree"] == tree,
            "complete every admitted rename before updating publisher controls",
        )?;
        full_sha(s(&journal["rows"][work]["compatibility_revision"]))?;
        let info = metadata(api, s(&row["new"]))?;
        let state = api
            .call(
                "GET",
                &format!("/repos/{ORG}/{}/branches/main", s(&row["new"])),
                None,
                false,
            )?
            .unwrap();
        ensure(
            info["id"] == row["repository_id"] && state["name"] == "main",
            "current repository differs from the original rename receipt",
        )?;
        adoption::recheck(api, s(&row["new"]), row, admitted)?;
        let head = s(&state["commit"]["sha"]);
        let head_tree = s(&state["commit"]["commit"]["tree"]["sha"]);
        if head != revision || head_tree != tree {
            adoption::compare(api, s(&row["new"]), revision, tree, head, head_tree)?;
        }
        ensure(
            mapping[work] == row["old"] || mapping[work] == row["new"],
            "durable repository mapping changed independently",
        )?;
        mapping[work] = row["new"].clone();
        let original = &journal["rows"][work]["original_pdf"];
        ensure(
            !original.is_null(),
            "rename receipt has no original public PDF binding",
        )?;
        if !row["root_pdf"].is_null() {
            ensure(
                *original == row["root_pdf"],
                "original PDF observation differs from its plan",
            )?;
        } else {
            ensure(
                original["bytes"] == row["work"]["pdf"]["bytes"]
                    && original["sha256"] == row["work"]["pdf"]["sha256"],
                "original root PDF differs from its verified edition",
            )?;
        }
        let record = json!({"schema":"mathesis.material-repository-location.v1",
            "work":work,"version":row["work"]["current_version"],
            "original_repository":format!("{ORG}/{}",s(&row["old"])),
            "current_repository":format!("{ORG}/{}",s(&row["new"])),
            "provider_repository_id":row["repository_id"],"original_revision":revision,
            "original_tree":tree,"original_paper_sha256":row["paper_sha256"],
            "pdf":{"sha256":row["work"]["pdf"]["sha256"],"bytes":row["work"]["pdf"]["bytes"]},
            "source":{"sha256":row["work"]["source"]["sha256"],"bytes":row["work"]["source"]["bytes"]},
            "migration_plan_sha256":digest(&plan),"observation":journal["rows"][work],
            "original_alias_pdf":journal["rows"][work]["original_pdf"]});
        ensure(
            config["repository_material_locations"][work].is_null()
                || config["repository_material_locations"][work] == record,
            "an existing material location cannot be replaced with another migration",
        )?;
        config["repository_material_locations"][work] = record;
        let mut aliases = arr(&config["repository_aliases"][work]).to_vec();
        if !aliases.contains(&row["old"]) {
            aliases.push(row["old"].clone());
        }
        config["repository_aliases"][work] = json!(aliases);
    }
    collection::validate_aliases(&mapping, &config["repository_aliases"])?;
    write(&root.join("repositories.json"), &mapping)?;
    write(&root.join("publisher.json"), &config)?;
    Ok(
        json!({"mapping":mapping,"aliases":config["repository_aliases"],"material_locations":config["repository_material_locations"]}),
    )
}

#[cfg(test)]
mod tests;
