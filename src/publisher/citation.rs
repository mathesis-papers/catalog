//! Citation enrichment and authorized navigation preserve an existing immutable
//! manuscript. Neither replaces its metadata, history or binary publication bytes.
use super::*;

const EXPECTATION: &str = ".mathesis/publication-citation.json";
const HISTORY: &str = ".mathesis/collection-history.json";

fn compatibility(
    original: &[u8],
    current: &[u8],
    projection: &Path,
) -> Result<(Value, bool, Value)> {
    let old: Value = serde_json::from_slice(original)?;
    let new: Value = serde_json::from_slice(current)?;
    let mut restored = new.clone();
    let mut changed = false;
    let mut alias = Value::Null;
    if old["work"]["repository_name"] != new["work"]["repository_name"] {
        // An alias permits navigation only. Exact equality below still requires
        // the original work, edition, source, proof pins, attribution and files.
        // Re-read the sealed ordinary plan at consumption too; the expectation
        // cannot grant itself an address exception.
        let stage = projection
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .ok_or_else(|| Error::Invalid("missing navigation stage root".into()))?;
        let plan = read(&stage.join("plan.json"))?;
        let work = s(&new["work"]["work"]);
        let from = &old["work"]["repository_name"];
        let to = &new["work"]["repository_name"];
        collection::validate_aliases(&plan["mapping"], &plan["config"]["repository_aliases"])?;
        ensure(
            from.is_string()
                && to.is_string()
                && plan["mapping"][work] == *to
                && arr(&plan["config"]["repository_aliases"][work]).contains(from),
            "publication navigation requires this work's explicit repository alias",
        )?;
        restored["work"]["repository_name"] = from.clone();
        alias = json!({"from":from,"to":to});
    }
    for field in ["doi", "concept_doi"] {
        if old["work"][field] != new["work"][field] {
            ensure(
                old["work"].get(field) == Some(&Value::Null) && new["work"][field].is_string(),
                "citation may only enrich an absent DOI",
            )?;
            restored["work"][field] = Value::Null;
            changed = true;
        }
    }
    ensure(
        (changed || !alias.is_null()) && restored == old,
        "same-version publication changed non-citation/non-navigation metadata",
    )?;
    Ok((new, changed, alias))
}

fn binaries(projection: &Path, paper: &Value) -> Result<Value> {
    let mut expected = json!({});
    for (kind, name) in [("pdf", "paper.pdf"), ("source", "source.archive")] {
        let bytes = fs::read(projection.join(name))?;
        let hash = sha(&bytes);
        ensure(
            paper["files"][kind]["sha256"] == hash
                && paper["files"][kind]["bytes"] == bytes.len()
                && paper["files"][kind]["matches_public"] == true
                && paper["work"][kind]["sha256"] == hash
                && paper["work"][kind]["bytes"] == bytes.len(),
            "citation manuscript binary binding differs",
        )?;
        expected[kind] = json!({"sha256":hash,"bytes":bytes.len()});
    }
    Ok(expected)
}

fn archive_index(projection: &Path, paper: &Value) -> Result<Vec<u8>> {
    let output = projection
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| Error::Invalid("missing citation output root".into()))?;
    let bytes = fs::read(output.join("catalog/archive-index.json"))?;
    let index: Value = serde_json::from_slice(&bytes)?;
    let w = &paper["work"];
    let rows: Vec<_> = arr(&index["entries"])
        .iter()
        .filter(|r| r["id"] == w["work"] && r["version"] == w["current_version"])
        .collect();
    let factory = read(
        &output
            .parent()
            .ok_or_else(|| Error::Invalid("missing citation stage root".into()))?
            .join("factory/factory.json"),
    )?;
    let factory_rows: Vec<_> = arr(&factory["entries"])
        .iter()
        .filter(|r| r["work"] == w["work"] && r["version"] == w["current_version"])
        .collect();
    ensure(
        index["schema"] == "mathesis.archive-index.v1"
            && rows.len() == 1
            && factory_rows.len() == 1
            && rows[0]["kind"] == factory_rows[0]["kind"]
            && matches!(s(&rows[0]["kind"]), "collected" | "record")
            && rows[0]["doi"] == w["doi"]
            && arr(&index["entries"])
                .iter()
                .filter(|r| r["doi"] == w["doi"])
                .count()
                == 1,
        "citation archive index identity differs",
    )?;
    Ok(bytes)
}

fn verified_citation(projection: &Path, paper: &Value, fetch: &dyn doi::Fetch) -> Result<Value> {
    let expected = binaries(projection, paper)?;
    let w = &paper["work"];
    let id = s(&w["doi"])
        .strip_prefix("10.5281/zenodo.")
        .filter(|id| matches(r"^[1-9][0-9]*$", id))
        .ok_or_else(|| {
            Error::Invalid("citation enrichment requires the existing Zenodo verifier".into())
        })?;
    let record: Value = serde_json::from_slice(&fetch.fetch(
        &format!("https://zenodo.org/api/records/{id}"),
        2 * 1024 * 1024,
    )?)?;
    let verified = doi::verify_record(&record, w, &expected, fetch)?;
    ensure(
        verified["doi"] == w["doi"] && verified["concept_doi"] == w["concept_doi"],
        "citation registry identity differs",
    )?;
    Ok(verified)
}

/// Reuse the publisher's existing registry, artifact and exact archive-index
/// checks for same-edition DOI enrichment during saved collection conversion.
pub(crate) fn verify_collection_citation(projection: &Path, fetch: &dyn doi::Fetch) -> Result<()> {
    let paper = read(&projection.join("paper.json"))?;
    verified_citation(projection, &paper, fetch)?;
    archive_index(projection, &paper)?;
    Ok(())
}

/// DOI changes reuse the existing verifier and archive-index route. Authorized
/// navigation makes no new citation claim. The ordinary stage seal covers both
/// the fresh SDK projection and this original-byte expectation.
pub fn prepare_publication_citations(
    output: &Path,
    mapping: &Value,
    books: &BTreeSet<String>,
    fetch: &dyn doi::Fetch,
) -> Result<()> {
    for work in books {
        let repo = s(&mapping[work]);
        let projection = output.join("papers").join(repo);
        let current = fs::read(projection.join("paper.json"))?;
        let paper: Value = serde_json::from_slice(&current)?;
        let version = paper["work"]["current_version"]
            .as_u64()
            .filter(|v| *v > 0)
            .ok_or_else(|| Error::Invalid("missing citation manuscript version".into()))?;
        ensure(
            paper["work"]["work"] == *work && paper["work"]["repository_name"] == repo,
            "citation work or repository differs",
        )?;
        let path = format!("versions/v{version}/publication/paper.json");
        let base = format!("https://raw.githubusercontent.com/{ORG}/{repo}/main/");
        let original = match fetch.fetch(&format!("{base}{path}"), 8 * 1024 * 1024) {
            Ok(bytes) => bytes,
            Err(Error::Http { status: 404, .. }) => continue,
            Err(e) => return Err(e),
        };
        if original == current {
            continue;
        }
        let (_, citation_changed, alias) = compatibility(&original, &current, &projection)?;
        let history = fetch.fetch(&format!("{base}{HISTORY}"), 8 * 1024 * 1024)?;
        let h: Value = serde_json::from_slice(&history)?;
        ensure(
            h["schema"] == "mathesis.collection-history.v1"
                && h["work"] == *work
                && h["sha256"][&path] == sha(&original),
            "citation original publication is not owned by history",
        )?;
        let mut evidence = if citation_changed {
            let mut verified = verified_citation(&projection, &paper, fetch)?;
            verified["schema"] = json!("mathesis.paper-doi-discovery.v1");
            verified["version_doi"] = paper["work"]["doi"].clone();
            verified
        } else {
            json!({"schema":"mathesis.publication-navigation.v1","status":"preserved",
                "files":binaries(&projection, &paper)?})
        };
        evidence["work"] = json!(work);
        evidence["version"] = json!(version);
        evidence["immutable_publication"] = json!({"repository":repo,
            "repository_alias":alias,
            "metadata_base64":b64(&original),"metadata_sha256":sha(&original),
            "metadata_git_blob":blob_sha(&original),"history_sha256":sha(&history),
            "current_metadata_sha256":sha(&current)});
        if citation_changed {
            evidence["immutable_publication"]["archive_index_sha256"] =
                json!(sha(&archive_index(&projection, &paper)?));
        }
        write(&projection.join(EXPECTATION), &evidence)?;
    }
    Ok(())
}

pub(crate) fn publication_metadata(projection: &Path) -> Result<(Vec<u8>, Option<Value>)> {
    let current = fs::read(projection.join("paper.json"))?;
    let path = projection.join(EXPECTATION);
    if !path.is_file() {
        return Ok((current, None));
    }
    let evidence = read(&path)?;
    let binding = &evidence["immutable_publication"];
    let original = unb64(s(&binding["metadata_base64"]))?;
    let (paper, citation_changed, alias) = compatibility(&original, &current, projection)?;
    let w = &paper["work"];
    ensure(
        evidence["work"] == w["work"]
            && evidence["version"] == w["current_version"]
            && binding["repository"] == w["repository_name"]
            && binding["repository_alias"] == alias
            && binding["metadata_sha256"] == sha(&original)
            && binding["metadata_git_blob"] == blob_sha(&original)
            && binding["current_metadata_sha256"] == sha(&current),
        "citation sealed publication binding differs",
    )?;
    if citation_changed {
        ensure(
            evidence["schema"] == "mathesis.paper-doi-discovery.v1"
                && evidence["status"] == "verified"
                && evidence["version_doi"] == w["doi"]
                && evidence["doi"] == w["doi"]
                && evidence["concept_doi"] == w["concept_doi"]
                && binding["archive_index_sha256"] == sha(&archive_index(projection, &paper)?),
            "citation sealed DOI evidence differs",
        )?;
    } else {
        ensure(
            evidence["schema"] == "mathesis.publication-navigation.v1"
                && evidence["status"] == "preserved"
                && alias.is_object(),
            "publication navigation evidence differs",
        )?;
    }
    let expected = binaries(projection, &paper)?;
    for kind in ["pdf", "source"] {
        ensure(
            evidence["files"][kind]["sha256"] == expected[kind]["sha256"]
                && evidence["files"][kind]["bytes"] == expected[kind]["bytes"],
            "citation verified binary evidence differs",
        )?;
    }
    Ok((original, Some(evidence)))
}

pub(super) fn verify_published(
    projection: &Path,
    row: &Value,
    evidence: &Value,
    fetch: &dyn doi::Fetch,
) -> Result<()> {
    let paper = read(&projection.join("paper.json"))?;
    let w = &paper["work"];
    ensure(
        row["work"] == w["work"]
            && row["version"] == w["current_version"]
            && row["doi"] == w["doi"]
            && row["concept_doi"] == w["concept_doi"]
            && row["files"] == paper["files"],
        "citation factory identity differs",
    )?;
    let repo = s(&w["repository_name"]);
    let history = fetch.fetch(
        &format!("https://raw.githubusercontent.com/{ORG}/{repo}/main/{HISTORY}"),
        8 * 1024 * 1024,
    )?;
    ensure(
        evidence["immutable_publication"]["history_sha256"] == sha(&history),
        "published citation history differs",
    )?;
    if evidence["schema"] == "mathesis.publication-navigation.v1" {
        return Ok(());
    }
    let index = archive_index(projection, &paper)?;
    ensure(
        fetch.fetch(
            &format!("https://raw.githubusercontent.com/{ORG}/catalog/main/archive-index.json"),
            8 * 1024 * 1024,
        )? == index,
        "published current citation index differs",
    )?;
    let verified = verified_citation(projection, &paper, fetch)?;
    ensure(
        verified["files"] == evidence["files"],
        "published citation registry files differ from sealed evidence",
    )
}

#[cfg(test)]
pub(crate) fn test_collection_citation_alias(
    projection: &Path,
    original: &[u8],
    history: &[u8],
) -> Result<()> {
    let current = fs::read(projection.join("paper.json"))?;
    let (paper, doi_changed, alias) = compatibility(original, &current, projection)?;
    ensure(
        !doi_changed && alias.is_object(),
        "collection archive must use future navigation-only compatibility",
    )?;
    let work = &paper["work"];
    write(
        &projection.join(EXPECTATION),
        &json!({"schema":"mathesis.publication-navigation.v1","status":"preserved","files":binaries(projection,&paper)?,"work":work["work"],"version":work["current_version"],"immutable_publication":{"repository":work["repository_name"],"repository_alias":alias,"metadata_base64":b64(original),"metadata_sha256":sha(original),"metadata_git_blob":blob_sha(original),"history_sha256":sha(history),"current_metadata_sha256":sha(&current)}}),
    )?;
    let (metadata, binding) = publication_metadata(projection)?;
    ensure(
        metadata == original && binding.is_some(),
        "future ordinary book citation no longer preserves anchor bytes",
    )
}
