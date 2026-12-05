use crate::{
    collection,
    common::*,
    doi,
    github::{Api, Http, State, ORG, SITE},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Duration,
};
mod catalog_state;
mod citation;
mod naming;
pub use citation::prepare_publication_citations;
#[cfg(test)]
pub(crate) use citation::test_collection_citation_alias;
pub(crate) use citation::{
    publication_metadata as citation_publication_metadata, verify_collection_citation,
};
pub use naming::split_doi_publications;
pub fn formalization_managed(p: &str) -> bool {
    [
        "README.md",
        "LEADERBOARD.md",
        "leaderboard.json",
        "snapshot.json",
        "lean-toolchain",
        "lakefile.toml",
        "lake-manifest.json",
        "mathesis-libraries.json",
        ".gitignore",
        ".mathesis/generated.json",
        ".github/workflows/check.yml",
        "Cargo.toml",
        "Cargo.lock",
        "mathesis-control.lock.json",
        // The SDK owns this crate's sources, not arbitrary tools or build output.
        "tools/projection/Cargo.toml",
        "tools/projection/Cargo.lock",
        "tools/projection/src/lib.rs",
        "tools/projection/src/main.rs",
    ]
    .contains(&p)
        || [
            "targets/",
            "curated/",
            "proofs/",
            "disproofs/",
            "index/",
            "environment/",
            "ci/mathlib/",
            "src/",
            "scripts/",
        ]
        .iter()
        .any(|x| p.starts_with(x))
}
/// The generated side of the ownership boundary is shared by prepare and apply.
/// Legacy owned Python paths remain managed for deletion, never new production.
pub fn formalization_files(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    ensure(
        read(&root.join("snapshot.json"))?["schema"] == "mathesis.formalization-repository.v1",
        "formalization projection missing",
    )?;
    let generated = files(root, &[])?;
    ensure(
        generated.contains_key(".mathesis/generated.json")
            && generated
                .keys()
                .all(|p| formalization_managed(p) && !p.ends_with(".py")),
        "unmanaged formalization output",
    )?;
    Ok(generated)
}
pub fn catalog_managed(p: &str) -> bool {
    [
        "README.md",
        "works.json",
        "nodes.json",
        "stats.json",
        "snapshot.json",
        "repositories.json",
        "archive-index.json",
        "archive-discovery-index.json",
        "factory.json",
        "FACTORY.md",
        crate::paper_targets::FEED,
    ]
    .contains(&p)
        || p.starts_with("materials/")
        || crate::paper_pipeline::whole::publication::managed(p)
}
pub fn select_works(
    config: &Value,
    allowed: &Value,
    works: &Value,
) -> Result<(BTreeMap<String, Value>, Vec<String>)> {
    let selected: BTreeMap<_, _> = arr(works)
        .iter()
        .filter(|w| w["publication"] == "public")
        .map(|w| (s(&w["work"]).to_owned(), w.clone()))
        .collect();
    let mode = config["publication_selection"]
        .as_str()
        .unwrap_or("allow_list");
    ensure(
        matches!(mode, "allow_list" | "all_eligible"),
        "unknown publication selection",
    )?;
    let mut seen = BTreeSet::new();
    let mut eligible = Vec::new();
    for w in allowed
        .as_array()
        .ok_or_else(|| Error::Invalid("publish.json must be unique list".into()))?
    {
        let id = w
            .as_str()
            .ok_or_else(|| Error::Invalid("invalid allow list".into()))?;
        ensure(
            selected.contains_key(id) && seen.insert(id),
            format!("allow-listed work absent, duplicate or out of scope: {id}"),
        )?;
        eligible.push(id.into())
    }
    if mode == "all_eligible" {
        eligible = selected.keys().cloned().collect()
    }
    Ok((selected, eligible))
}
pub fn plan_repositories(
    mapping: &Value,
    allowed: &[String],
    selected: &BTreeMap<String, Value>,
    naming: &str,
) -> Result<Value> {
    ensure(
        matches!(naming, "slug" | "objectid-v1" | "doi-v1" | "doi-title-v1"),
        "unknown repository naming",
    )?;
    let mut planned = mapping.clone();
    let mut allocated_concepts = BTreeSet::new();
    for work in allowed {
        if !planned[work].is_null() {
            continue;
        }
        let row = &selected[work];
        let name = if naming == "slug" {
            s(&row["repository_name"]).into()
        } else if naming == "doi-title-v1" {
            let name = naming::doi_title(work, row)?;
            let concept = s(&row[naming::EVIDENCE]["concept_doi"]);
            let id = concept.trim_start_matches("10.5281/zenodo.");
            let doi_name = format!("10.5281-zenodo.{id}");
            let doi_prefix = format!("{doi_name}-");
            let title_suffix = format!("-zenodo-{id}");
            ensure(
                allocated_concepts.insert(concept.to_owned())
                    && !selected.iter().any(|(other, r)| {
                        other != work && !mapping[other].is_null() && r["concept_doi"] == concept
                    })
                    && !object(mapping)?.values().any(|n| {
                        let n = s(n).to_ascii_lowercase();
                        n == doi_name || n.starts_with(&doi_prefix) || n.ends_with(&title_suffix)
                    }),
                "Zenodo identity collision with another work",
            )?;
            name
        } else if naming == "doi-v1" {
            if let Some(doi) = row["concept_doi"].as_str().or_else(|| row["doi"].as_str()) {
                ensure(matches(r"^10\.\d{4,9}/\S+$", doi), "invalid DOI")?;
                let n = regex::Regex::new(r"[^a-z0-9._-]+")
                    .unwrap()
                    .replace_all(&doi.to_lowercase(), "-")
                    .into_owned();
                ensure(n.len() <= 100, "DOI repository too long")?;
                n
            } else {
                ensure(
                    matches(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$", work),
                    "invalid fallback repository",
                )?;
                work.to_lowercase()
            }
        } else {
            let mut dates = arr(&row["versions"])
                .iter()
                .filter_map(|v| v["published_on"].as_str())
                .collect::<Vec<_>>();
            if let Some(d) = row["published_on"].as_str() {
                dates.push(d)
            }
            let ts = dates
                .iter()
                .map(|d| {
                    chrono::DateTime::parse_from_rfc3339(d)
                        .map(|d| d.timestamp())
                        .map_err(|_| Error::Invalid("invalid timezone publication date".into()))
                })
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .min()
                .ok_or_else(|| Error::Invalid("missing publication date".into()))?;
            ensure(
                (0..=u32::MAX as i64).contains(&ts),
                "date outside ObjectId range",
            )?;
            format!(
                "{ts:08x}{}",
                &sha(format!("mathesis-paper-repository:v1:{work}").as_bytes())[..16]
            )
        };
        planned[work] = json!(name);
    }
    let mut seen = BTreeSet::new();
    for name in object(&planned)?.values() {
        let n = s(name).to_lowercase();
        ensure(
            matches(r"^[a-z0-9][a-z0-9._-]{0,99}$", &n) && seen.insert(n.clone()),
            "repository collision or invalid name",
        )?;
        ensure(
            ![
                "catalog",
                ".github",
                "paper-template",
                "mathesis-papers.github.io",
                "formalization",
                "production-state",
                ".",
                "..",
            ]
            .contains(&n.as_str()),
            "reserved repository",
        )?;
    }
    Ok(planned)
}
pub fn seal_files(stage: &Path) -> Result<Value> {
    Ok(files(
        stage,
        &["template", "snapshot", "applied-prepared-targets.json"],
    )?
    .iter()
    .filter(|(n, _)| n.as_str() != "seal.json")
    .map(|(n, d)| {
        Ok((
            n.clone(),
            json!({"sha256":sha(d),"mode":mode(&stage.join(n))?}),
        ))
    })
    .collect::<Result<serde_json::Map<String, Value>>>()?
    .into())
}
fn sdk_run(binary: &Path, args: &[&str]) -> Result<()> {
    let mut a = vec![binary.to_string_lossy().into_owned()];
    a.extend(args.iter().map(|x| x.to_string()));
    run(&a, None)
}
pub fn material_downloads(
    mapping: &Value,
    selected: &BTreeMap<String, Value>,
    dest: &Path,
    aliases: &Value,
    previous: &Path,
    http: &dyn doi::Fetch,
) -> Result<()> {
    for (work, repo) in object(mapping)? {
        if !selected.contains_key(work) {
            continue;
        }
        let mut candidates = arr(&aliases[work])
            .iter()
            .map(|v| s(v).to_owned())
            .collect::<Vec<_>>();
        candidates.push(s(repo).into());
        let mut found = None;
        let mut unavailable = None;
        for candidate in candidates {
            let url = format!("{SITE}/{candidate}/mathesis-materials.json");
            match http
                .fetch(&url, 1024 * 1024)
                .and_then(|b| Ok(serde_json::from_slice(&b)?))
            {
                Ok(v) => {
                    found = Some(v);
                    break;
                }
                Err(Error::Http { status: 404, .. }) => {}
                Err(
                    e @ Error::Http {
                        status: 502 | 503 | 504,
                        ..
                    },
                ) if !aliases[work].is_null() => unavailable = Some(e),
                Err(e) => return Err(e),
            }
        }
        if found.is_none()
            && !aliases[work].is_null()
            && previous.join(work).join("materials.json").is_file()
        {
            let p = read(&previous.join(work).join("materials.json"))?;
            ensure(
                p["schema"] == "mathesis.catalog-materials.v1" && p["work"] == work.as_str(),
                "previous material identity differs",
            )?;
            if p["manifest_available"] == true {
                let mut p = p;
                p["schema"] = json!("mathesis.materials.v1");
                found = Some(p)
            }
        }
        let mut v = match found {
            Some(v) => v,
            None => {
                if let Some(e) = unavailable {
                    return Err(e);
                }
                continue;
            }
        };
        ensure(
            v["schema"] == "mathesis.materials.v1" && v["work"] == work.as_str(),
            "material work/schema differs",
        )?;
        if v["repository_url"] != format!("https://github.com/{ORG}/{}", s(repo)) {
            let old = arr(&aliases[work])
                .iter()
                .find(|n| v["repository_url"] == format!("https://github.com/{ORG}/{}", s(n)))
                .ok_or_else(|| Error::Invalid("material repository differs".into()))?;
            v = collection::relocate_materials(&v, s(old), s(repo))?
        }
        ensure(
            v["site_url"] == format!("{SITE}/{}/", s(repo)),
            "material site differs",
        )?;
        if v["version"] != selected[work]["current_version"] {
            ensure(
                v["version"]
                    .as_u64()
                    .zip(selected[work]["current_version"].as_u64())
                    .map(|(a, b)| a > 0 && a < b)
                    .unwrap_or(false),
                "material version ahead of snapshot",
            )?;
            // Keep the observed identity for display/readback. The SDK's exact-
            // version input directory must never receive historical products.
            write(
                &dest
                    .parent()
                    .unwrap()
                    .join("historical-materials")
                    .join(format!("{}.json", s(repo))),
                &v,
            )?;
            continue;
        }
        write(&dest.join(format!("{}.json", s(repo))), &v)?;
    }
    Ok(())
}
pub fn prepare(binary: &Path, source: &Path, stage: &Path) -> Result<()> {
    prepare_with_archives(binary, source, stage, None)
}
pub fn prepare_with_archives(
    binary: &Path,
    source: &Path,
    stage: &Path,
    archive_report: Option<&Path>,
) -> Result<()> {
    ensure(!stage.exists(), "stage exists; use fresh directory")?;
    fs::create_dir_all(stage)?;
    let config = read(&source.join("publisher.json"))?;
    let publication = config["paper_publication"].as_str().unwrap_or("book");
    ensure(
        matches!(publication, "book" | "collection"),
        "unknown publication mode",
    )?;
    let mapping = read(&source.join("repositories.json"))?;
    let allowed = read(&source.join("publish.json"))?;
    let snapshot = stage.join("snapshot");
    let output = stage.join("output");
    sdk_run(
        binary,
        &[
            "snapshot",
            "--api-base",
            s(&config["api_base"]),
            "--output",
            &snapshot.to_string_lossy(),
        ],
    )?;
    sdk_run(
        binary,
        &["fetch", "--snapshot", &snapshot.to_string_lossy()],
    )?;
    let render = |map: &Path, materials: bool| -> Result<()> {
        let mut args = vec![
            "render".into(),
            "--snapshot".into(),
            snapshot.to_string_lossy().into_owned(),
            "--output".into(),
            output.to_string_lossy().into_owned(),
            "--organization".into(),
            ORG.into(),
            "--site-base".into(),
            s(&config["api_base"]).into(),
            "--mapping".into(),
            map.to_string_lossy().into_owned(),
        ];
        if materials {
            args.extend([
                "--materials".into(),
                stage.join("materials").to_string_lossy().into_owned(),
            ]);
        }
        let mut a = vec![binary.to_string_lossy().into_owned()];
        a.extend(args);
        run(&a, None)?;
        sdk_run(binary, &["check", "--output", &output.to_string_lossy()])
    };
    render(&source.join("repositories.json"), false)?;
    let works = read(&output.join("catalog/works.json"))?;
    let (mut selected, mut eligible) = select_works(&config, &allowed, &works["works"])?;
    let http = Http::new()?;
    let archives = archive_report.map(read).transpose()?;
    if let Some(report) = &archives {
        ensure(
            report["schema"] == "mathesis.accepted-archive-report.v1",
            "invalid accepted archive report schema",
        )?;
        write(&stage.join("archive-publications-original.json"), report)?;
        write(
            &stage.join("archive-publications-original-summary.json"),
            &crate::archive::summary(report)?,
        )?;
    }
    let mut deferred = Vec::new();
    if config["repository_naming"] == "doi-title-v1" {
        // Only allocate from freshly verified frozen artifacts. Archive metadata
        // cannot supply its own verification flag. Retained mappings need no
        // registry lookup and never change for a new title or manuscript version.
        let mut evidence = json!({});
        for work in &eligible {
            if mapping[work].is_null() {
                let row = selected.get_mut(work).unwrap();
                let projection = confined(&output.join("papers"), s(&row["repository_name"]))?;
                let report = match archives
                    .as_ref()
                    .map(|archives| crate::archive::naming_evidence(&projection, archives, &http))
                    .transpose()
                {
                    Ok(Some(Some(report))) => report,
                    Ok(_) => doi::discover(&projection, &http)?,
                    Err(error) => {
                        json!({"schema":"mathesis.paper-doi-discovery.v1","work":work,"version":row["current_version"],"status":"unconfirmed","limitation":error.to_string()})
                    }
                };
                evidence[work] = report.clone();
                row[naming::EVIDENCE] = report;
            }
        }
        write(&stage.join("repository-naming-evidence.json"), &evidence)?;
        (eligible, deferred) = split_doi_publications(&mapping, &eligible, &selected)?;
    }
    write(&stage.join("repository-deferred.json"), &json!(deferred))?;
    let planned = plan_repositories(
        &mapping,
        &eligible,
        &selected,
        config["repository_naming"].as_str().unwrap_or("slug"),
    )?;
    write(&stage.join("planned-repositories.json"), &planned)?;
    collection::validate_aliases(&planned, &config["repository_aliases"])?;
    material_downloads(
        &planned,
        &selected,
        &stage.join("materials"),
        &config["repository_aliases"],
        &source.join("materials"),
        &http,
    )?;
    render(&stage.join("planned-repositories.json"), true)?;
    formalization_files(&output.join("formalization"))?;
    let books: BTreeSet<_> = arr(&config["book_works"])
        .iter()
        .map(|v| s(v).to_owned())
        .collect();
    let collected: Vec<_> = if publication == "collection" {
        object(&planned)?
            .keys()
            .filter(|w| selected.contains_key(*w) && !books.contains(*w))
            .cloned()
            .collect()
    } else {
        vec![]
    };
    let new: Vec<_> = object(&planned)?
        .keys()
        .filter(|w| mapping[*w].is_null())
        .cloned()
        .collect();
    write(
        &stage.join("plan.json"),
        &json!({"publisher_revision":env!("MATHESIS_CATALOG_CONTROL_REVISION"),"original_mapping":mapping,"mapping":planned,"new_works":new,"collection_works":collected,"allow_list":allowed,"config":config}),
    )?;
    let accepted = read(&snapshot.join("raw/papers.json"))?;
    let mut details = BTreeMap::new();
    for p in arr(&accepted) {
        if p["archive_consent"] == true && !p["archive"].is_null() {
            details.insert(s(&p["record"]).to_owned(), p.clone());
        }
    }
    for work in &collected {
        let row = &selected[work];
        let detail = if let Some(d) = details.get(work) {
            d.clone()
        } else {
            http.json(
                &format!(
                    "{}/api/v1/collected-papers/{}?version={}",
                    s(&config["api_base"]).trim_end_matches('/'),
                    urlpart(work),
                    row["current_version"]
                ),
                8 * 1024 * 1024,
            )?
        };
        details.insert(work.clone(), detail.clone());
        let prepare = if new.contains(work) {
            collection::prepare_new
        } else {
            collection::prepare
        };
        prepare(
            &output.join("papers").join(s(&planned[work])),
            &detail,
            &stage.join("papers").join(s(&planned[work])),
            s(&config["api_base"]),
        )?;
    }
    collection::redirects(
        &output.join("site"),
        &planned,
        &config["repository_aliases"],
        &output.join("papers"),
    )?;
    crate::repository_names::stage_alias_pdfs(&output.join("site"), &config, &planned, &http)?;
    let template = stage.join("template");
    crate::content::checkout(
        "mathesis-papers/paper-template",
        &template,
        Some(s(&config["template_commit"])),
    )?;
    atomic(
        &stage.join("checklist.md"),
        &fs::read(template.join("docs/layer-mathesis/PREPARATION_CHECKLIST.md"))?,
    )?;
    for work in &new {
        if collected.contains(work) {
            continue;
        }
        let repo = s(&planned[work]);
        let dest = stage.join("papers").join(repo);
        crate::content::archive_checkout(&template, &dest)?;
        let legacy = stage.join("book-input").join(repo);
        collection::legacy_projection(&output.join("papers").join(repo), &legacy)?;
        let row = &selected[work];
        crate::content::paper(
            &dest,
            &[
                "fill",
                "--input",
                &legacy.to_string_lossy(),
                "--slug",
                work,
                "--title-zh",
                s(&row["title"]),
                "--title-en",
                s(&row["title"]),
                "--repository",
                &format!("{ORG}/{repo}"),
            ],
        )?;
        write(
            &dest.join(format!("books/{work}/viz/visualizations.json")),
            &json!({"version":1,"visualizations":[]}),
        )?;
        crate::content::paper(&dest, &["check"])?;
        run(
            &["./tbook".into(), "check".into(), "--offline".into()],
            Some(&dest),
        )?;
    }
    factory(
        &output,
        &planned,
        &details,
        &object(&planned)?
            .keys()
            .filter(|w| selected.contains_key(*w) && !collected.contains(*w))
            .cloned()
            .collect(),
    )?;
    discover_archives(&output, &planned, &selected, &http)?;
    if let Some(archives) = &archives {
        let current = crate::archive::current_report(&output, archives, &http)?;
        for work in &new {
            if arr(&archives["entries"])
                .iter()
                .any(|row| row["work"] == *work && row["status"] == "verified")
            {
                ensure(
                    arr(&current["entries"])
                        .iter()
                        .any(|row| row["work"] == *work && row["status"] == "verified"),
                    "new archive source changed during staging; prepare a fresh repository plan",
                )?;
            }
        }
        write(&stage.join("archive-publications.json"), &current)?;
        write(
            &stage.join("archive-publications-summary.json"),
            &crate::archive::summary(&current)?,
        )?;
        let path = output.join("catalog/archive-discovery-index.json");
        let current_index = read(&path)?;
        let previous = match http.json(
            &format!(
                "https://raw.githubusercontent.com/{ORG}/catalog/main/archive-discovery-index.json"
            ),
            8 * 1024 * 1024,
        ) {
            Ok(previous) => previous,
            Err(Error::Http { status: 404, .. }) => {
                json!({"schema":"mathesis.archive-index.v1","entries":[]})
            }
            Err(error) => return Err(error),
        };
        let preserved = crate::archive::merge_index(
            &previous,
            &json!({"schema":"mathesis.accepted-archive-report.v1","generated_at":current["generated_at"],"archive_index":current_index}),
        )?;
        write(&path, &crate::archive::merge_index(&preserved, &current)?)?;
    }
    prepare_publication_citations(
        &output,
        &planned,
        &object(&planned)?
            .keys()
            .filter(|w| selected.contains_key(*w) && !collected.contains(*w))
            .cloned()
            .collect(),
        &http,
    )?;
    crate::paper_targets::discover(&output, &planned, &selected, &config, &http)?;
    // These files become paper-owned after the initial installation. Keep
    // them outside the collection's periodic ownership marker above.
    crate::paper_harness::stage_new(stage, &read(&stage.join("plan.json"))?)?;
    write(&stage.join("seal.json"), &seal_files(stage)?)?;
    Ok(())
}
pub fn factory(
    output: &Path,
    planned: &Value,
    details: &BTreeMap<String, Value>,
    books: &BTreeSet<String>,
) -> Result<Value> {
    let works = read(&output.join("catalog/works.json"))?;
    let snapshot = read(&output.join("catalog/snapshot.json"))?;
    let mut formal = BTreeMap::new();
    for p in glob::glob(&format!(
        "{}/formalization/index/papers/*.json",
        output.display()
    ))
    .map_err(|e| Error::Invalid(e.to_string()))?
    {
        let p = p.map_err(|e| Error::Invalid(e.to_string()))?;
        let v = read(&p)?;
        formal.insert(s(&v["work"]).to_owned(), v);
    }
    let mut rows = Vec::new();
    for w in arr(&works["works"]) {
        let id = s(&w["work"]);
        if w["publication"] != "public" || planned[id].is_null() {
            continue;
        }
        let repo = s(&planned[id]);
        let paper = read(&output.join("papers").join(repo).join("paper.json"))?;
        let material = read(
            &output
                .join("catalog/materials")
                .join(id)
                .join("materials.json"),
        )?;
        let detail = details.get(id).unwrap_or(&Value::Null);
        let mut langs = BTreeSet::new();
        for lang in ["en", "zh"] {
            if (!books.contains(id) && !s(&detail["plain_language"][lang]).trim().is_empty())
                || !material["reading"][lang].is_null()
            {
                langs.insert(lang.to_owned());
            }
        }
        let mut counts = json!({});
        if let Some(f) = formal.get(id) {
            if let Some(split) = f["split"].as_object() {
                for (k, v) in split {
                    counts[k] = json!(arr(v).len())
                }
            }
        }
        let mut media = json!({});
        for key in [
            "slides",
            "visualizations",
            "videos",
            "formalization_requests",
        ] {
            media[key] = json!(arr(&material[key]).len());
        }
        let mut next = Vec::new();
        if w["doi"].is_null() {
            next.push("attach_verified_doi")
        }
        if langs.len() < 2 {
            next.push("prepare_bilingual_reading")
        }
        if media["slides"] == 0 {
            next.push("prepare_slides")
        }
        if media["videos"] == 0 {
            next.push("prepare_video")
        }
        if counts["no_target_yet"].as_u64().unwrap_or(0) > 0 {
            next.push("prepare_exact_targets")
        }
        if counts["open_target"].as_u64().unwrap_or(0) > 0 {
            next.push("submit_proofs_for_open_targets")
        }
        let historical_path = output
            .parent()
            .unwrap()
            .join("historical-materials")
            .join(format!("{repo}.json"));
        let historical = if books.contains(id) && historical_path.is_file() {
            read(&historical_path)?
        } else {
            Value::Null
        };
        rows.push(json!({"manuscript_path":if books.contains(id){json!(format!("versions/v{}/publication/",w["current_version"]))}else{Value::Null},"historical_materials":historical,"work":id,"kind":if detail["record"].is_string()&&detail["id"].is_null(){"record"}else{"collected"},"version":w["current_version"],"title":w["title"],"repository_url":format!("https://github.com/{ORG}/{repo}"),"site_url":format!("{SITE}/{repo}/"),"mode":if books.contains(id){"authored_book"}else{"paper"},"doi":w["doi"],"concept_doi":w["concept_doi"],"files":paper["files"],"reading_languages":langs,"materials":media,"lean_source":w["lean_source"],"formalization":counts,"trureturing_write_back":formal.get(id).map(|f|f["trureturing_write_back"].clone()),"next_steps":next}));
    }
    rows.sort_by(|a, b| s(&a["work"]).cmp(s(&b["work"])));
    let deferred_path = output.parent().unwrap().join("repository-deferred.json");
    let deferred = if deferred_path.is_file() {
        read(&deferred_path)?
    } else {
        json!([])
    };
    let value = json!({"schema":"mathesis.paper-factory.v1","snapshot_time":snapshot["time"],"scope":"Checked current public archive projections; Pages deployment is checked separately. No new review or proof credit.","papers":rows.len(),"entries":rows,"deferred_repositories":deferred});
    // Adapt the existing SDK page in place; no second paper renderer or policy.
    let site_index = output.join("site/index.html");
    if site_index.is_file() {
        let mut page = fs::read_to_string(&site_index)?;
        for row in arr(&value["entries"]) {
            let old = &row["historical_materials"];
            if old.is_null() {
                continue;
            }
            let anchor = format!(
                "<a href=\"{}\">Reading and materials</a>",
                html(s(&row["site_url"]))
            );
            let snapshot = format!("{}{}", s(&row["site_url"]), s(&row["manuscript_path"]));
            let replacement = format!("<a href=\"{}\">Historical materials (version {})</a> · <a href=\"{}paper.pdf\">Current manuscript (version {})</a> · <a href=\"{}source.archive\">Current source</a> · current materials pending", html(s(&row["site_url"])), old["version"], html(&snapshot), row["version"], html(&snapshot));
            ensure(
                page.matches(&anchor).count() == 1 || page.contains(&replacement),
                "SDK material navigation differs",
            )?;
            page = page.replace(&anchor, &replacement);
        }
        atomic(&site_index, page.as_bytes())?;
    }
    let destination = output.parent().unwrap().join("factory");
    write(&destination.join("factory.json"), &value)?;
    let mut md=format!("# Paper factory\n\n{}\n\nSnapshot: `{}`.\n\n| Paper | Version | DOI | Reading | Slides / videos / visuals | Formalization |\n|---|---:|---|---|---|---|\n",s(&value["scope"]),s(&snapshot["time"]));
    for row in arr(&value["entries"]) {
        let counts = object(&row["formalization"])?;
        let progress = counts
            .iter()
            .filter(|(_, n)| n.as_u64().unwrap_or(0) > 0)
            .map(|(k, n)| format!("{n} {}", k.replace('_', " ")))
            .collect::<Vec<_>>()
            .join(", ");
        let doi = if let Some(d) = row["doi"].as_str() {
            format!("[DOI](https://doi.org/{d})")
        } else {
            "Awaiting DOI".into()
        };
        let materials_note = if row["historical_materials"].is_object() {
            format!(
                "Current materials pending; [historical version {}]({})",
                row["historical_materials"]["version"],
                s(&row["site_url"])
            )
        } else {
            arr(&row["reading_languages"])
                .iter()
                .map(s)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let manuscript = if let Some(path) = row["manuscript_path"].as_str() {
            format!(
                "[{}]({}/tree/main/{path})",
                row["version"],
                s(&row["repository_url"])
            )
        } else {
            row["version"].to_string()
        };
        md.push_str(&format!(
            "| [{}]({}) | {} | {doi} | {} | {} / {} / {} | {} |\n",
            s(&row["title"]).replace('|', "&#124;").replace('\n', " "),
            s(&row["repository_url"]),
            manuscript,
            materials_note,
            row["materials"]["slides"],
            row["materials"]["videos"],
            row["materials"]["visualizations"],
            if progress.is_empty() {
                "No indexed statements"
            } else {
                &progress
            }
        ));
    }
    md.push_str("\nPublication proceeds independently of exposition and proof work. A pinned Lean source is not statement-level verification. Exact targets, verified bundles and original attribution remain in [formalization](https://github.com/the-omega-institute/mathesis-formalization). Public Mathesis receipts and leaderboards are authoritative.\n");
    atomic(&destination.join("FACTORY.md"), md.as_bytes())?;
    Ok(value)
}
fn discover_archives(
    output: &Path,
    mapping: &Value,
    selected: &BTreeMap<String, Value>,
    http: &Http,
) -> Result<()> {
    let mut index = read(&output.join("catalog/archive-index.json"))?;
    for (id, w) in selected {
        if mapping[id].is_null()
            || arr(&index["entries"]).iter().any(|r| {
                r["kind"] == "collected"
                    && r["id"] == id.as_str()
                    && r["version"] == w["current_version"]
            })
        {
            continue;
        }
        let repo = output.join("papers").join(s(&mapping[id]));
        let paper = read(&repo.join("paper.json"))?;
        let expected = format!("/api/v1/collected-papers/{}/files/pdf", urlpart(id));
        if s(&paper["work"]["pdf"]["url"]).split('?').next() != Some(expected.as_str()) {
            continue;
        }
        let r = doi::discover_with_mapping(&repo, mapping[id].as_str(), http)?;
        if r["status"] == "verified"
            && r["work"] == id.as_str()
            && r["version"] == w["current_version"]
        {
            index["entries"].as_array_mut().ok_or_else(||Error::Invalid("invalid archive index".into()))?.push(json!({"kind":"collected","id":id,"version":w["current_version"],"doi":r["version_doi"]}));
        }
    }
    index["entries"].as_array_mut().unwrap().sort_by_key(|r| {
        (
            s(&r["kind"]).to_owned(),
            s(&r["id"]).to_owned(),
            r["version"].as_u64(),
        )
    });
    write(&output.join("catalog/archive-discovery-index.json"), &index)
}
fn pages(api: &mut dyn Api, repo: &str) -> Result<()> {
    let p = format!("/repos/{ORG}/{repo}/pages");
    match api.call("GET", &p, None, true)? {
        None => {
            api.call("POST", &p, Some(&json!({"build_type":"workflow"})), false)?;
        }
        Some(r) if r["build_type"] != "workflow" => {
            api.call("PUT", &p, Some(&json!({"build_type":"workflow"})), false)?;
        }
        _ => {}
    }
    Ok(())
}
fn issue(api: &mut dyn Api, repo: &str, checklist: &str) -> Result<()> {
    if std::env::var("PUBLISHER_ISSUES").as_deref() == Ok("0") {
        return Ok(());
    }
    const MARKER: &str = "<!-- mathesis-publisher:prepare-materials:v1 -->";
    const TITLE: &str = "Prepare the reading, visualizations and slides";
    for page in 1..=100 {
        let rows = api
            .call(
                "GET",
                &format!("/repos/{ORG}/{repo}/issues?state=all&per_page=100&page={page}"),
                None,
                false,
            )?
            .unwrap();
        if arr(&rows).iter().any(|r| {
            r["pull_request"].is_null() && (s(&r["body"]).contains(MARKER) || r["title"] == TITLE)
        }) {
            return Ok(());
        }
        if arr(&rows).len() < 100 {
            api.call(
                "POST",
                &format!("/repos/{ORG}/{repo}/issues"),
                Some(&json!({"title":TITLE,"body":format!("{MARKER}\n\n{checklist}")})),
                false,
            )?;
            return Ok(());
        }
    }
    Err(Error::Invalid("issue enumeration exceeds bound".into()))
}
pub(crate) mod filemap;

/// The ordinary book deployment and saved-material recovery replay the same
/// checked snapshot, admitted runtime and owned operational-guide transition.
/// This plans bytes only; the caller retains its exact-tree and Git ref fences.
pub fn book_deployment_plan(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    projection: &Path,
    template: &Path,
    navigation: BTreeMap<String, Vec<u8>>,
    runtime: &mut crate::book_runtime::Runtime,
) -> Result<crate::book_runtime::Update> {
    let mut updates = publication_snapshot(api, repo, remote, projection)?;
    let registration = filemap::update(api, repo, remote, template, &updates)?;
    updates.extend(navigation);
    let mut planned =
        crate::book_runtime::plan_with_runtime(api, repo, remote, template, &updates, runtime)?;
    updates.extend(planned.files);
    merge_book_guidance(api, repo, remote, projection, &mut updates)?;
    if let Some((path, bytes)) = registration {
        ensure(
            !updates.contains_key(&path) && !planned.managed.contains(&path),
            "publication FILEMAP overlaps native layer ownership",
        )?;
        planned.modes.insert(path.clone(), "100644".into());
        updates.insert(path, bytes);
    }
    planned.files = updates;
    Ok(planned)
}

fn merge_book_guidance(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    projection: &Path,
    updates: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    // The SDK's operational guide is mutable without a scientific revision.
    // Apply after the layer front, retaining its independently generated suffix.
    if projection.join("CONTRIBUTING.md").is_file() || projection.join("README.md").is_file() {
        let mut guidance = crate::guidance::plan(api, repo, remote, projection)?;
        const MARKER: &str = ".mathesis/generated.json";
        if let (Some(planned), Some(guided)) = (updates.get(MARKER), guidance.get(MARKER)) {
            let entry = remote.entries.get(MARKER).ok_or_else(|| {
                Error::Invalid("missing shared publisher ownership baseline".into())
            })?;
            let original = api.blob(repo, entry)?;
            ensure(
                entry["type"] == "blob"
                    && entry["mode"] == "100644"
                    && entry["sha"] == blob_sha(&original),
                "shared publisher ownership baseline differs",
            )?;
            let marker = merge_book_guidance_marker(
                &original,
                planned,
                guided,
                updates.get("paper.json").map(Vec::as_slice),
            )?;
            guidance.insert(MARKER.into(), marker);
        }
        if let Some(readme) = guidance.get("README.md") {
            if let Some(runtime_readme) = updates.get("README.md") {
                let old_front = collection::front_prefix(runtime_readme)?;
                let new_front = collection::front_prefix(readme)?;
                let mut combined = new_front.to_vec();
                combined.extend_from_slice(&runtime_readme[old_front.len()..]);
                updates.insert("README.md".into(), combined);
            }
        }
        for (name, bytes) in guidance {
            if name != "README.md" || !updates.contains_key("README.md") {
                updates.insert(name, bytes);
            }
        }
    }
    Ok(())
}

/// Navigation and operational guidance share an ownership manifest but own
/// disjoint fields. Replay their exact deltas from the same checked baseline;
/// replacing either complete manifest would discard the other operation.
fn merge_book_guidance_marker(
    original: &[u8],
    planned: &[u8],
    guided: &[u8],
    paper: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let base: Value = serde_json::from_slice(original)?;
    let mut planned: Value = serde_json::from_slice(planned)?;
    let guided: Value = serde_json::from_slice(guided)?;
    for marker in [&base, &planned, &guided] {
        object(marker)?;
        object(&marker["sha256"])?;
    }
    let paper = paper.ok_or_else(|| {
        Error::Invalid("shared publisher ownership requires planned navigation metadata".into())
    })?;
    let mut unchanged = planned.clone();
    unchanged["sha256"]["paper.json"] = base["sha256"]["paper.json"].clone();
    ensure(
        unchanged == base && planned["sha256"]["paper.json"] == sha(paper),
        "navigation ownership changes more than the checked paper metadata",
    )?;
    let mut unchanged = guided.clone();
    for name in ["README.md", "CONTRIBUTING.md"] {
        ensure(
            matches(r"^[a-f0-9]{64}$", s(&guided["sha256"][name])),
            "guidance ownership omits a checked operational hash",
        )?;
        unchanged["sha256"][name] = base["sha256"][name].clone();
    }
    unchanged["snapshot_identity"] = base["snapshot_identity"].clone();
    ensure(
        unchanged == base && guided["snapshot_identity"] == compact_digest(&guided["sha256"]),
        "guidance ownership changes more than its checked operational fields",
    )?;
    for name in ["README.md", "CONTRIBUTING.md"] {
        planned["sha256"][name] = guided["sha256"][name].clone();
    }
    // Preserve the exact guidance-era identity. Navigation historically updates
    // its paper hash without relabelling that earlier snapshot; a fresh digest
    // here would fail to reproduce the admitted ordinary publication sequence.
    planned["snapshot_identity"] = guided["snapshot_identity"].clone();
    Ok(packed(&planned))
}

#[cfg(test)]
#[path = "publisher/guidance_tests.rs"]
mod guidance_tests;

pub fn apply(api: &mut dyn Api, source: &Path, stage: &Path, receipts: &mut Value) -> Result<()> {
    use crate::paper_pipeline::whole::publication as prepared;
    let mut native_runtime = crate::book_runtime::Runtime::default();
    let mut pages_control = crate::control_pin::Retention::default();
    let source_reader = Http::new()?.paper_source_reader()?;
    ensure(
        read(&stage.join("seal.json"))? == seal_files(stage)?,
        "staged bytes changed after validation",
    )?;
    let plan = read(&stage.join("plan.json"))?;
    ensure(
        plan["original_mapping"] == read(&source.join("repositories.json"))?
            && plan["allow_list"] == read(&source.join("publish.json"))?
            && plan["config"] == read(&source.join("publisher.json"))?,
        "publisher controls or pins changed since prepare",
    )?;
    let bootstraps = crate::paper_harness::checked_new(stage, &plan)?;
    let publisher_actor = if bootstraps.is_empty() {
        None
    } else {
        Some(api.publisher_app_actor()?)
    };
    let output = stage.join("output");
    let archive_path = stage.join("archive-publications.json");
    let archive_publications = if archive_path.is_file() {
        Some(read(&archive_path)?)
    } else {
        None
    };
    if let Some(archives) = &archive_publications {
        crate::archive::guard_report(&output, archives, None, &source_reader)?;
    }
    ensure(
        fs::read(output.join("site/CNAME"))? == b"papers.trureturing.org\n",
        "generated CNAME differs",
    )?;
    let production_path = source.join("production.json");
    let production = if production_path.try_exists()? {
        read(&production_path)?
    } else {
        Value::Null
    };
    let prepared_enabled = production["whole_paper"]["prepared_publication"] == true;
    let prepared_projection = if prepared_enabled {
        let projected: Result<BTreeMap<String, Vec<u8>>> = (|| {
            let works = read(&output.join("catalog/works.json"))?;
            let (works, eligible) =
                select_works(&plan["config"], &plan["allow_list"], &works["works"])?;
            let public_works = eligible
                .into_iter()
                .filter_map(|key| works.get(&key).cloned().map(|work| (key, work)))
                .filter(|(_, work)| work["source"].is_object())
                .collect();
            let mut ledger = crate::github::Ledger::new(api, s(&production["state_repository"]))?;
            let mut files = prepared::project_with(
                &mut ledger,
                &public_works,
                &plan["mapping"],
                &source_reader,
                production["whole_paper"]["template_projection"] == true,
                &prepared::bank::load(&source)?,
            )?;
            crate::paper_targets::prepared_lifecycle::filter(
                &mut files,
                &output.join("catalog").join(crate::paper_targets::FEED),
                &source_reader,
            )?;
            Ok(files)
        })();
        match projected {
            Ok(files) => Some(files),
            Err(error) => {
                receipts["prepared_source_projection"] =
                    json!({"status":"unavailable","error":error.to_string()});
                eprintln!("prepared target projection unavailable: {error}");
                None
            }
        }
    } else {
        None
    };
    let mut states = BTreeMap::new();
    for repo in [
        "catalog",
        ".github",
        "mathesis-papers.github.io",
        "formalization",
    ] {
        states.insert(repo, api.state(repo)?);
    }
    let formal_info = api.repo("formalization", false)?.unwrap();
    ensure(
        formal_info["private"] != true && formal_info["archived"] != true,
        "formalization must exist public and active",
    )?;
    let formal = formalization_files(&output.join("formalization"))?;
    for name in ["repositories.json", "publish.json", "publisher.json"] {
        let row = states["catalog"]
            .entries
            .get(name)
            .ok_or_else(|| Error::Conflict("missing remote publisher controls".into()))?;
        let remote: Value = serde_json::from_slice(&api.blob("catalog", row)?)?;
        ensure(
            remote == read(&source.join(name))?
                || (name == "repositories.json" && remote == plan["mapping"]),
            "remote controls changed since checkout",
        )?;
    }
    if let Some(c) = states["mathesis-papers.github.io"].entries.get("CNAME") {
        ensure(
            String::from_utf8_lossy(&api.blob("mathesis-papers.github.io", c)?).trim()
                == "papers.trureturing.org",
            "remote CNAME differs",
        )?;
    }
    let aliases = &plan["config"]["repository_aliases"];
    let mut works: BTreeSet<_> = arr(&plan["new_works"])
        .iter()
        .chain(arr(&plan["collection_works"]))
        .map(|v| s(v).to_owned())
        .collect();
    if let Some(a) = aliases.as_object() {
        works.extend(a.keys().cloned())
    }
    works.extend(
        arr(&plan["config"]["book_works"])
            .iter()
            .filter(|w| {
                output
                    .join("papers")
                    .join(s(&plan["mapping"][s(w)]))
                    .join("paper.json")
                    .is_file()
            })
            .map(|w| s(w).to_owned()),
    );
    for work in works {
        if let Some(archives) = &archive_publications {
            crate::archive::guard_report(&output, archives, Some(&work), &source_reader)?;
        }
        let repo = s(&plan["mapping"][&work]);
        let info = api.repo(repo, true)?;
        let created = info.is_none();
        let info = match info {
            Some(i) => i,
            None => {
                ensure(
                    aliases[&work].is_null(),
                    "rename incomplete; refusing duplicate repository",
                )?;
                let paper = read(&output.join("papers").join(repo).join("paper.json"))?;
                api.call("POST",&format!("/repos/{ORG}/paper-template/generate"),Some(&json!({"owner":ORG,"name":repo,"description":s(&paper["work"]["title"]).chars().take(350).collect::<String>(),"private":false,"include_all_branches":false})),false)?.unwrap()
            }
        };
        ensure(
            info["private"] != true && info["archived"] != true,
            "paper must be public and active",
        )?;
        let mut remote = None;
        for attempt in 0..6 {
            match api.state(repo) {
                Ok(r) => {
                    remote = Some(r);
                    break;
                }
                Err(Error::Http {
                    status: 404 | 409, ..
                }) if attempt < 5 => std::thread::sleep(Duration::from_secs((1 << attempt).min(8))),
                Err(e) => return Err(e),
            }
        }
        let remote = remote.ok_or_else(|| Error::Retryable("repository setup pending".into()))?;
        // A recovered initial publication must pass the existing complete
        // scientific ownership guard before its one repository settings write.
        if bootstraps.contains_key(&work)
            && remote.entries.contains_key("paper.json")
            && !remote
                .entries
                .contains_key(crate::paper_harness::PROTECTION_MARKER)
        {
            let marker = remote.entries.get(collection::MARKER).ok_or_else(|| {
                Error::Conflict("new paper recovery lacks its collection ownership".into())
            })?;
            let previous: Value = serde_json::from_slice(&api.blob(repo, marker)?)?;
            ensure(
                previous["schema"] == collection::SCHEMA && previous["work"] == work.as_str(),
                "initial paper collection ownership differs",
            )?;
            checked_collection_ownership(
                api,
                repo,
                &remote,
                &previous,
                &output.join("papers").join(repo),
            )?;
        }
        let (remote, preserve_harness, protection_intent) =
            if let Some(bootstrap) = bootstraps.get(&work) {
                let protection = bootstrap.protect_remote(
                    api,
                    repo,
                    remote,
                    &info,
                    publisher_actor.unwrap(),
                    created,
                )?;
                (
                    protection.remote,
                    protection.preserve_harness,
                    Some(protection.intent),
                )
            } else {
                (remote, false, None)
            };
        let entries = &remote.entries;
        if let Some(entry) = entries.get(crate::paper_targets::REGISTRY) {
            let registry: Value = serde_json::from_slice(&api.blob(repo, entry)?)?;
            let continuity = entries
                .get(crate::paper_targets::CONTINUITY_PATH)
                .map(|entry| api.blob(repo, entry))
                .transpose()?;
            crate::paper_targets::location::authenticate_repository_origin_using(
                &source_reader,
                &format!("{ORG}/{repo}"),
                &registry,
                &info,
                &remote.parent,
                continuity.as_deref(),
            )?;
        }
        let migrated = entries.contains_key(".mathesis/book.json")
            && entries.contains_key(".mathesis/collection-history.json");
        if migrated {
            let h: Value = serde_json::from_slice(
                &api.blob(repo, &entries[".mathesis/collection-history.json"])?,
            )?;
            ensure(
                h["schema"] == "mathesis.collection-history.v1" && h["work"] == work.as_str(),
                "migration identity differs",
            )?;
        }
        let is_collection = arr(&plan["collection_works"]).iter().any(|w| w == &work) && !migrated;
        let pending = !is_collection
            && !migrated
            && entries.contains_key(collection::MARKER)
            && !entries.contains_key(".mathesis/book.json");
        receipts[repo] = json!({"before":remote.parent,"after":remote.parent,"changed_paths":0});
        let mut previous = Value::Null;
        if let Some(p) = entries.get("paper.json") {
            let w: Value = serde_json::from_slice(&api.blob(repo, p)?)?;
            ensure(
                w["work"]["work"] == work.as_str()
                    && (w["work"]["repository_name"] == repo
                        || arr(&aliases[&work]).contains(&w["work"]["repository_name"])),
                "existing paper belongs to different work",
            )?;
            ensure(
                entries.contains_key(".mathesis/generated.json"),
                "incomplete existing import",
            )?;
            if is_collection || pending {
                let m = entries.get(collection::MARKER).ok_or_else(|| {
                    Error::Conflict("existing book cannot be replaced by collection".into())
                })?;
                previous = serde_json::from_slice(&api.blob(repo, m)?)?;
                ensure(
                    previous["schema"] == collection::SCHEMA && previous["work"] == work.as_str(),
                    "collection ownership differs",
                )?;
                previous = checked_collection_ownership(
                    api,
                    repo,
                    &remote,
                    &previous,
                    &output.join("papers").join(repo),
                )?;
            } else {
                ensure(
                    entries.contains_key(".mathesis/book.json"),
                    "incomplete book import",
                )?
            }
        } else {
            ensure(
                created
                    || crate::github::routing::same_navigation(
                        s(&info["template_repository"]["full_name"]),
                        &format!("{ORG}/paper-template"),
                    ),
                "unpopulated repository not from template",
            )?
        }
        let mut book_update = None;
        if !is_collection && entries.contains_key("paper.json") {
            let mut navigation = BTreeMap::new();
            let template = stage.join("template");
            if !pending && !aliases[&work].is_null() {
                ensure(
                    cmd(&["git", "rev-parse", "HEAD"], Some(&template))?
                        == plan["config"]["template_commit"]
                        && cmd(
                            &["git", "status", "--porcelain", "--untracked-files=no"],
                            Some(&template),
                        )?
                        .is_empty(),
                    "staged template differs from publisher pin",
                )?;
                let mut saved = BTreeMap::new();
                for p in [
                    "paper.json",
                    ".mathesis/generated.json",
                    "site.toml",
                    "README.md",
                ] {
                    saved.insert(p.into(), api.blob(repo, &entries[p])?);
                }
                navigation.extend(crate::registration::relocate(
                    api,
                    repo,
                    &remote,
                    &template,
                    &saved,
                    &work,
                    crate::registration::AliasNavigation {
                        aliases: arr(&aliases[&work]),
                        provider_id: info["id"].as_u64(),
                        lookup: &mut |requested| {
                            crate::paper_targets::location::source_repository(
                                &source_reader,
                                requested,
                            )
                        },
                    },
                )?);
            }
            if entries.contains_key("template.d/mathesis.toml")
                || entries.contains_key("template.d/mathesis.manifest.json")
            {
                ensure(
                    cmd(&["git", "rev-parse", "HEAD"], Some(&template))?
                        == plan["config"]["template_commit"],
                    "staged native template revision differs from publisher pin",
                )?;
            }
            book_update = Some(book_deployment_plan(
                api,
                repo,
                &remote,
                &output.join("papers").join(repo),
                &template,
                navigation,
                &mut native_runtime,
            )?);
        }
        // Authenticate optional pin reuse during the read-only preflight, before
        // metadata/Pages or Git changes. The sealed staged bytes stay intact.
        let selected_pages_pin = if is_collection && entries.contains_key("paper.json") {
            let path = confined(&stage.join("papers").join(repo), crate::control_pin::LOCK)?;
            if path.is_file() {
                let mut control =
                    BTreeMap::from([(crate::control_pin::LOCK.into(), read_cap(&path, 4096)?)]);
                pages_control.preserve(api, repo, &remote, &mut control)?;
                control.remove(crate::control_pin::LOCK)
            } else {
                None
            }
        } else {
            None
        };
        // A custom hook/ownership conflict is resolved before any mutation to
        // this book, including metadata and Pages configuration.
        let projection = read(&output.join("papers").join(repo).join("paper.json"))?;
        let metadata = json!({"description":s(&projection["work"]["title"]).chars().take(350).collect::<String>(),"homepage":format!("{SITE}/{repo}/")});
        if info["description"] != metadata["description"]
            || info["homepage"] != metadata["homepage"]
        {
            api.call(
                "PATCH",
                &format!("/repos/{ORG}/{repo}"),
                Some(&metadata),
                false,
            )?;
        }
        pages(api, repo)?;
        if let Some(crate::book_runtime::Update {
            files: updates,
            managed: retired,
            modes,
        }) = book_update
        {
            receipts[repo] = api.sync(
                repo,
                &updates,
                &|p| updates.contains_key(p) || retired.contains(p),
                "Publish exact manuscript snapshot and admitted native Mathesis layer; preserve materials",
                Some(remote.clone()),
                &modes,
            )?;
        }
        if !entries.contains_key("paper.json") || is_collection {
            let root = stage.join("papers").join(repo);
            let mut local = files(&root, &[])?;
            if preserve_harness {
                bootstraps[&work].omit_owned(&mut local);
            }
            let mut modes = BTreeMap::new();
            for p in local.keys() {
                modes.insert(p.clone(), mode(&root.join(p))?);
            }
            if is_collection {
                for (path, bytes) in crate::source_reading::publication(
                    api,
                    repo,
                    &remote,
                    &output.join("papers").join(repo),
                )? {
                    modes.insert(path.clone(), "100644".into());
                    local.insert(path, bytes);
                }
            }
            if entries.contains_key("paper.json") {
                refresh_collection_inventory(
                    api,
                    repo,
                    entries,
                    &previous,
                    &mut local,
                    &mut modes,
                    selected_pages_pin,
                )?;
            }
            if !is_collection {
                let snapshot =
                    publication_snapshot(api, repo, &remote, &output.join("papers").join(repo))?;
                filemap::initial(&stage.join("template"), &mut local, &snapshot)?;
                local.extend(snapshot);
            }
            // The settings intent belongs to the paper, not the collection's
            // recurring output. Add it only after ownership is calculated.
            if let Some(intent) = protection_intent {
                local.insert(crate::paper_harness::PROTECTION_MARKER.into(), intent);
                modes.insert(
                    crate::paper_harness::PROTECTION_MARKER.into(),
                    "100644".into(),
                );
            }
            let prior: BTreeSet<String> = previous["sha256"]
                .as_object()
                .map(|m| m.keys().cloned().collect())
                .unwrap_or_default();
            let managed = |p: &str| {
                !entries.contains_key("paper.json")
                    || local.contains_key(p)
                    || ((prior.contains(p) || p == collection::MARKER)
                        && !p.starts_with("versions/")
                        && !crate::source_reading::managed_path(p))
            };
            receipts[repo] = api.sync(
                repo,
                &local,
                &managed,
                &format!("Publish Mathesis paper {work}"),
                Some(remote.clone()),
                &modes,
            )?;
        }
        // Only a native-bootstrap receipt authorizes the narrow workflow-event
        // policy. This also completes mapped papers created before the cutover.
        if bootstraps.contains_key(&work)
            || remote.entries.contains_key(crate::paper_harness::MARKER)
        {
            if let Some(policy) = crate::paper_harness::actions_policy::publication_receipt(
                api,
                repo,
                &info,
                &work,
                s(&plan["config"]["mathesis_commit"]),
                bootstraps.contains_key(&work),
            )? {
                if !receipts["paper_actions_policies"].is_object() {
                    receipts["paper_actions_policies"] = json!({});
                }
                receipts["paper_actions_policies"][repo] = policy;
            }
        }
        if !is_collection && !pending {
            issue(api, repo, &fs::read_to_string(stage.join("checklist.md"))?)?;
        }
    }
    receipts["formalization"] = api.sync(
        "formalization",
        &formal,
        &formalization_managed,
        "Refresh Mathesis formalization projection",
        states.remove("formalization"),
        &BTreeMap::new(),
    )?;
    let profile = BTreeMap::from([(
        "profile/README.md".into(),
        fs::read(output.join("profile/README.md"))?,
    )]);
    receipts[".github"] = api.sync(
        ".github",
        &profile,
        &|p| p == "profile/README.md",
        "Refresh Mathesis organization profile",
        states.remove(".github"),
        &BTreeMap::new(),
    )?;
    let mut site = files(&output.join("site"), &[])?;
    if let Some(prepared_projection) = &prepared_projection {
        site.extend(prepared_projection.clone());
    }
    let alias_names: BTreeSet<_> = aliases
        .as_object()
        .map(|m| {
            m.values()
                .flat_map(|v| arr(v).iter().map(|v| s(v).to_owned()))
                .collect()
        })
        .unwrap_or_default();
    receipts["mathesis-papers.github.io"] = api.sync(
        "mathesis-papers.github.io",
        &site,
        &|p| {
            [
                "index.html",
                "404.html",
                "CNAME",
                ".nojekyll",
                "materials-index.json",
                crate::paper_targets::FEED,
            ]
            .contains(&p)
                || prepared_projection.is_some() && prepared::managed(p)
                || p.starts_with("doi/")
                || alias_names.contains(p.split('/').next().unwrap_or(""))
        },
        "Refresh Mathesis paper site",
        states.remove("mathesis-papers.github.io"),
        &BTreeMap::new(),
    )?;
    let mut catalog = files(&output.join("catalog"), &[])?;
    if let Some(prepared_projection) = &prepared_projection {
        catalog.extend(prepared_projection.clone());
    }
    catalog.extend(files(&stage.join("factory"), &[])?);
    let catalog_state = catalog_state::refresh(api, states.remove("catalog"))?;
    if let Some(archives) = &archive_publications {
        crate::archive::guard_report(&output, archives, None, &source_reader)?;
    }
    receipts["catalog"] = api.sync(
        "catalog",
        &catalog,
        &|path| {
            catalog_managed(path) && (prepared_projection.is_some() || !prepared::managed(path))
        },
        "Refresh Mathesis catalog and repository mapping",
        Some(catalog_state),
        &BTreeMap::new(),
    )?;
    if prepared_enabled {
        let prepared_receipt = prepared_projection
            .map(|projection| {
                let digests: BTreeMap<_, _> = projection
                    .into_iter()
                    .map(|(name, bytes)| (name, sha(&bytes)))
                    .collect();
                json!(digests)
            })
            .unwrap_or(Value::Null);
        write(
            &stage.join("applied-prepared-targets.json"),
            &prepared_receipt,
        )?;
    }
    Ok(())
}
/// Reconcile only the existing native owner's exact operational guide plan.
/// The collection's recorded blobs remain the independent base: a self-updated
/// generated manifest alone cannot authorize edits to science or policy.
fn checked_collection_ownership(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    previous: &Value,
    projection: &Path,
) -> Result<Value> {
    ensure(
        object(&previous["sha256"])?.keys().collect::<BTreeSet<_>>()
            == object(&previous["git_blobs"])?.keys().collect(),
        "collection inventory differs",
    )?;
    let mut changed = BTreeSet::new();
    for name in object(&previous["sha256"])?.keys() {
        safe_path(name)?;
        let entry = remote.entries.get(name).ok_or_else(|| {
            Error::Conflict(format!("collection-owned file missing: {repo}/{name}"))
        })?;
        ensure(
            entry["type"] == "blob" && (entry["mode"] == "100644" || entry["mode"] == "100755"),
            format!("collection-owned file mode/type differs: {repo}/{name}"),
        )?;
        ensure(
            !["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"].contains(&name.as_str())
                || entry["mode"] == "100644",
            format!("collection guide mode differs: {repo}/{name}"),
        )?;
        if entry["sha"] != previous["git_blobs"][name] {
            ensure(
                ["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"]
                    .contains(&name.as_str()),
                format!("collection edited outside publisher: {repo}/{name}"),
            )?;
            changed.insert(name.clone());
        }
    }
    if changed.is_empty() {
        return Ok(previous.clone());
    }
    let mut base = remote.clone();
    let mut originals = BTreeMap::new();
    for name in ["README.md", "CONTRIBUTING.md", ".mathesis/generated.json"] {
        let recorded = s(&previous["git_blobs"][name]);
        ensure(
            matches(r"^[a-f0-9]{40}$", recorded)
                && remote
                    .entries
                    .get(name)
                    .is_some_and(|e| e["mode"] == "100644" && e["type"] == "blob"),
            "collection guide ownership incomplete or mode differs",
        )?;
        let entry = json!({"path":name,"sha":recorded,"type":"blob","mode":"100644"});
        let data = api.blob(repo, &entry)?;
        ensure(
            blob_sha(&data) == recorded && previous["sha256"][name] == sha(&data),
            "original collection guide receipt differs",
        )?;
        base.entries.insert(name.into(), entry);
        originals.insert(recorded.to_owned(), data);
    }
    struct OriginalGuides<'a> {
        api: &'a mut dyn Api,
        blobs: BTreeMap<String, Vec<u8>>,
    }
    impl Api for OriginalGuides<'_> {
        fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
            Err(Error::Invalid("guide reconciliation is read-only".into()))
        }
        fn blob(&mut self, repo: &str, entry: &Value) -> Result<Vec<u8>> {
            match self.blobs.get(s(&entry["sha"])) {
                Some(bytes) => Ok(bytes.clone()),
                None => self.api.blob(repo, entry),
            }
        }
    }
    let expected = crate::guidance::plan(
        &mut OriginalGuides {
            api,
            blobs: originals,
        },
        repo,
        &base,
        projection,
    )?;
    ensure(
        changed == expected.keys().cloned().collect(),
        "collection changes differ from native owner guidance plan",
    )?;
    let mut reconciled = previous.clone();
    for (name, bytes) in expected {
        let entry = &remote.entries[&name];
        ensure(
            entry["sha"] == blob_sha(&bytes) && api.blob(repo, entry)? == bytes,
            format!("collection guide differs from native owner plan: {repo}/{name}"),
        )?;
        reconciled["sha256"][&name] = json!(sha(&bytes));
        reconciled["git_blobs"][&name] = entry["sha"].clone();
    }
    Ok(reconciled)
}
/// Publish the already checked SDK manuscript at the existing immutable version
/// address. Root book/source/receipt identities and every product stay intact.
/// History inventories are extended only with verified owned bytes.
pub fn publication_snapshot(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    projection: &Path,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let paper = read(&projection.join("paper.json"))?;
    let work = s(&paper["work"]["work"]);
    let version = paper["work"]["current_version"]
        .as_u64()
        .filter(|v| *v > 0)
        .ok_or_else(|| Error::Invalid("missing current manuscript version".into()))?;
    ensure(
        paper["work"]["repository_name"] == repo,
        "current manuscript repository differs",
    )?;
    let mut updates = BTreeMap::new();
    let history_name = ".mathesis/collection-history.json";
    let history_bytes = remote
        .entries
        .get(history_name)
        .map(|entry| api.blob(repo, entry))
        .transpose()?;
    let mut history = if let Some(bytes) = &history_bytes {
        let record: Value = serde_json::from_slice(bytes)?;
        ensure(
            record["schema"] == "mathesis.collection-history.v1" && record["work"] == work,
            "manuscript history identity differs",
        )?;
        ensure(
            matches(
                r"^(?:[a-f0-9]{40}|[a-f0-9]{64})$",
                s(&record["source_commit"]),
            ),
            "manuscript history source differs",
        )?;
        record
    } else {
        json!({"schema":"mathesis.collection-history.v1","work":work,"source_commit":remote.parent,"sha256":{}})
    };
    let original_history = history.clone();
    let collection_bytes = remote
        .entries
        .get(collection::MARKER)
        .map(|entry| api.blob(repo, entry))
        .transpose()?;
    let original_collection = collection_bytes
        .as_ref()
        .map(|bytes| serde_json::from_slice::<Value>(bytes))
        .transpose()?;
    let mut collection = if let Some(marker) = &original_collection {
        ensure(
            marker["schema"] == collection::SCHEMA && marker["work"] == work,
            "collection snapshot identity differs",
        )?;
        Some(checked_collection_ownership(
            api, repo, remote, marker, projection,
        )?)
    } else {
        None
    };
    // Also cover legacy collections that have an ownership marker but no
    // collection-history record yet. Never adopt unowned human version paths.
    if let Some(marker) = &collection {
        for (name, hash) in object(&marker["sha256"])? {
            if name.starts_with("versions/") {
                ensure(
                    history["sha256"][name].is_null() || history["sha256"][name] == *hash,
                    "historical inventories disagree",
                )?;
                history["sha256"][name] = hash.clone();
            }
        }
    }
    for (name, hash) in object(&history["sha256"])? {
        safe_path(name)?;
        ensure(
            matches(r"^versions/v[1-9][0-9]*/.+$", name),
            "invalid manuscript history path",
        )?;
        let entry = remote
            .entries
            .get(name)
            .ok_or_else(|| Error::Invalid("historical manuscript missing".into()))?;
        ensure(
            entry["mode"] == "100644" || entry["mode"] == "100755",
            "invalid historical file mode",
        )?;
        ensure(
            *hash == sha(&api.blob(repo, entry)?),
            "historical manuscript changed",
        )?;
    }
    ensure(
        remote
            .entries
            .keys()
            .filter(|p| p.starts_with("versions/"))
            .all(|p| !history["sha256"][p].is_null()),
        "unowned version file requires explicit integration",
    )?;
    let (metadata, citation) = citation::publication_metadata(projection)?;
    if let Some(binding) = &citation {
        ensure(
            history_bytes.as_ref().is_some_and(|bytes| {
                binding["immutable_publication"]["history_sha256"] == sha(bytes)
            }) && remote
                .entries
                .contains_key(&format!("versions/v{version}/publication/paper.json")),
            "citation immutable history differs",
        )?;
    }
    for name in ["paper.json", "paper.pdf", "source.archive"] {
        let data = if name == "paper.json" {
            metadata.clone()
        } else {
            fs::read(projection.join(name))?
        };
        if name != "paper.json" {
            let kind = if name == "paper.pdf" { "pdf" } else { "source" };
            ensure(
                paper["files"][kind]["sha256"] == sha(&data)
                    && paper["files"][kind]["matches_public"] == true,
                "current manuscript frozen hash differs",
            )?;
        }
        let path = format!("versions/v{version}/publication/{name}");
        if let Some(entry) = remote.entries.get(&path) {
            ensure(
                !history["sha256"][&path].is_null()
                    && history["sha256"][&path] == sha(&data)
                    && entry["sha"] == blob_sha(&data),
                "immutable current manuscript differs",
            )?;
        }
        history["sha256"][&path] = json!(sha(&data));
        if collection.is_some() && !remote.entries.contains_key(".mathesis/book.json") {
            // The existing collection Pages job copies site/. Its historical
            // root stays intact while this exact snapshot uses the same job.
            let site_path = format!("site/{path}");
            if let Some(entry) = remote.entries.get(&site_path) {
                ensure(
                    collection.as_ref().unwrap()["git_blobs"][&site_path] == entry["sha"]
                        && entry["sha"] == blob_sha(&data),
                    "immutable published snapshot differs",
                )?;
            }
            updates.insert(site_path, data.clone());
        }
        updates.insert(path, data);
    }
    ensure(
        citation.is_none() || history == original_history,
        "citation enrichment cannot extend manuscript history",
    )?;
    updates.insert(
        history_name.into(),
        if history == original_history {
            history_bytes.unwrap_or_else(|| packed(&history))
        } else {
            packed(&history)
        },
    );
    if let Some(marker) = &mut collection {
        for (name, data) in &updates {
            marker["sha256"][name] = json!(sha(data));
            marker["git_blobs"][name] = json!(blob_sha(data));
        }
        updates.insert(
            collection::MARKER.into(),
            if Some(&*marker) == original_collection.as_ref() {
                collection_bytes.unwrap_or_else(|| packed(marker))
            } else {
                packed(marker)
            },
        );
    }
    updates.extend(crate::source_reading::publication(
        api, repo, remote, projection,
    )?);
    Ok(updates)
}

/// Shared collection refresh inventory. Existing edition members are immutable,
/// and only the ordinary checked projection may supply current generated files.
pub(crate) fn refresh_collection_inventory(
    api: &mut dyn Api,
    repo: &str,
    entries: &BTreeMap<String, Value>,
    previous: &Value,
    local: &mut BTreeMap<String, Vec<u8>>,
    modes: &mut BTreeMap<String, String>,
    selected_pages_pin: Option<Vec<u8>>,
) -> Result<()> {
    for (path, bytes) in local.iter_mut() {
        if path.starts_with("versions/") {
            if let Some(entry) = entries.get(path) {
                if entry["sha"] != blob_sha(bytes) {
                    *bytes = api.blob(repo, entry)?;
                }
            }
        }
    }
    carry_collection_history(api, repo, entries, previous, local, modes)?;
    if let Some(bytes) = selected_pages_pin {
        local.insert(crate::control_pin::LOCK.into(), bytes);
    }
    let paper: Value = serde_json::from_slice(&local["paper.json"])?;
    local.insert(
        collection::MARKER.into(),
        collection::ownership(
            local,
            s(&paper["work"]["work"]),
            &paper["work"]["current_version"],
        ),
    );
    Ok(())
}

/// Preserve existing publisher-owned version files in both bytes and ownership.
/// An unrelated human path is preserved remotely but never adopted here.
pub fn carry_collection_history(
    api: &mut dyn Api,
    repo: &str,
    entries: &BTreeMap<String, Value>,
    previous: &Value,
    local: &mut BTreeMap<String, Vec<u8>>,
    modes: &mut BTreeMap<String, String>,
) -> Result<()> {
    for (path, entry) in entries {
        if path.starts_with("versions/")
            && !local.contains_key(path)
            && !previous["sha256"][path].is_null()
        {
            ensure(
                entry["sha"] == previous["git_blobs"][path],
                "historical collection Git identity changed",
            )?;
            let bytes = api.blob(repo, entry)?;
            ensure(
                previous["sha256"][path] == sha(&bytes),
                "historical collection source hash changed",
            )?;
            modes.insert(path.clone(), s(&entry["mode"]).into());
            local.insert(path.clone(), bytes);
        }
    }
    Ok(())
}

pub fn verify(stage: &Path, fetch: &dyn doi::Fetch) -> Result<Value> {
    let plan = read(&stage.join("plan.json"))?;
    let target_feed = stage.join("output/site").join(crate::paper_targets::FEED);
    let target_feed_ok = if target_feed.is_file() {
        let expected = fs::read(&target_feed)?;
        fetch
            .fetch(
                &format!("{SITE}/{}", crate::paper_targets::FEED),
                8 * 1024 * 1024,
            )
            .is_ok_and(|actual| actual == expected)
    } else {
        true
    };
    let prepared = stage.join("applied-prepared-targets.json");
    let prepared_targets_feed_ok = prepared
        .is_file()
        .then(|| {
            read(&prepared).ok().and_then(|receipt| {
                receipt.as_object().map(|checks| {
                    checks.contains_key(crate::paper_pipeline::whole::publication::FEED)
                        && checks.iter().all(|(name, expected)| {
                            crate::paper_pipeline::whole::publication::managed(name)
                                && fetch
                                    .fetch(&format!("{SITE}/{name}"), 8 * 1024 * 1024)
                                    .is_ok_and(|actual| *expected == sha(&actual))
                        })
                })
            })
        })
        .flatten();
    let inventory = read(&stage.join("factory/factory.json"))?;
    let mut rows = Vec::new();
    for row in arr(&inventory["entries"]) {
        let result = verify_row(stage, &plan, row, fetch);
        let mut r = json!({"work":row["work"],"version":row["version"],"ok":result.is_ok()});
        if row["historical_materials"].is_object() {
            r["historical_material_version"] = row["historical_materials"]["version"].clone();
            r["current_materials"] = json!("pending");
        }
        match result {
            Ok(l) => {
                r["reading_languages"] = l;
                let projection = stage
                    .join("output/papers")
                    .join(s(&plan["mapping"][s(&row["work"])]));
                if let Some(citation) = citation::publication_metadata(&projection)?.1 {
                    let binding = &citation["immutable_publication"];
                    if citation["schema"] == "mathesis.paper-doi-discovery.v1" {
                        r["citation"] = json!({"doi":citation["version_doi"],"status":"verified",
                            "immutable_metadata_sha256":binding["metadata_sha256"],
                            "current_projection_metadata_sha256":binding["current_metadata_sha256"]});
                    }
                    if binding["repository_alias"].is_object() {
                        r["navigation"] = json!({"repository_alias":binding["repository_alias"],
                            "immutable_metadata_sha256":binding["metadata_sha256"],
                            "current_projection_metadata_sha256":binding["current_metadata_sha256"]});
                    }
                }
            }
            Err(e) => r["error"] = json!(e.to_string()),
        }
        rows.push(r)
    }
    Ok(
        json!({"schema":"mathesis.paper-factory-verification.v1","snapshot_time":inventory["snapshot_time"],"papers":rows.len(),"passed":rows.iter().filter(|r|r["ok"]==true).count(),"paper_targets_feed_ok":target_feed_ok,"prepared_targets_feed_ok":prepared_targets_feed_ok,"entries":rows}),
    )
}
pub fn verification_complete(report: &Value, prepared_required: bool) -> bool {
    report["passed"] == report["papers"]
        && report["paper_targets_feed_ok"] == true
        && (!prepared_required || report["prepared_targets_feed_ok"] == true)
}

#[cfg(test)]
#[test]
fn prepared_readback_is_required_when_publication_is_enabled() {
    struct PublicBytes(Vec<u8>);
    impl doi::Fetch for PublicBytes {
        fn fetch(&self, _: &str, _: usize) -> Result<Vec<u8>> {
            Ok(self.0.clone())
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let stage = temp.path();
    write(&stage.join("plan.json"), &json!({})).unwrap();
    write(&stage.join("factory/factory.json"), &json!({"entries":[]})).unwrap();
    let receipt = stage.join("applied-prepared-targets.json");
    let feed = crate::paper_pipeline::whole::publication::FEED;
    let bytes = b"prepared target projection";
    let network = PublicBytes(bytes.to_vec());
    for data in [
        Value::Null,
        json!({"prepared-paper-targets/not-a-package.json":sha(bytes)}),
        json!({(feed):sha(b"stale bytes")}),
    ] {
        write(&receipt, &data).unwrap();
        let report = verify(stage, &network).unwrap();
        assert!(verification_complete(&report, false));
        assert!(!verification_complete(&report, true));
    }
    write(&receipt, &json!({(feed):sha(bytes)})).unwrap();
    let report = verify(stage, &network).unwrap();
    assert!(verification_complete(&report, true));
}

fn verify_row(stage: &Path, plan: &Value, row: &Value, fetch: &dyn doi::Fetch) -> Result<Value> {
    let work = s(&row["work"]);
    crate::repository_names::verify_alias_pdf(work, plan, fetch)?;
    let repo = s(&plan["mapping"][work]);
    let site = s(&row["site_url"]);
    ensure(site == format!("{SITE}/{repo}/"), "unexpected paper site")?;
    let root = fetch.fetch(site, 8 * 1024 * 1024)?;
    ensure(
        String::from_utf8_lossy(&root)
            .to_lowercase()
            .contains("<html"),
        "missing paper landing",
    )?;
    if row["mode"] == "paper" {
        ensure(
            root == fs::read(stage.join("papers").join(repo).join("site/index.html"))?,
            "landing differs from prepared paper",
        )?
    }
    if let Some(path) = row["manuscript_path"].as_str() {
        ensure(
            path == format!("versions/v{}/publication/", row["version"]),
            "unexpected manuscript snapshot path",
        )?;
        let projection = stage.join("output/papers").join(repo);
        let (metadata, citation) = citation::publication_metadata(&projection)?;
        for name in ["paper.json", "paper.pdf", "source.archive"] {
            let expected = if name == "paper.json" {
                metadata.clone()
            } else {
                fs::read(projection.join(name))?
            };
            let url = format!("https://raw.githubusercontent.com/{ORG}/{repo}/main/{path}{name}");
            ensure(
                fetch.fetch(&url, 128 * 1024 * 1024)? == expected,
                format!("published current manuscript {name} differs"),
            )?;
            ensure(
                fetch.fetch(&format!("{site}{path}{name}"), 128 * 1024 * 1024)? == expected,
                format!("deployed current manuscript {name} differs"),
            )?;
        }
        if let Some(binding) = citation {
            citation::verify_published(&projection, row, &binding, fetch)?;
        }
    }
    let mut manifest: Value = serde_json::from_slice(
        &fetch.fetch(&format!("{site}mathesis-materials.json"), 1024 * 1024)?,
    )?;
    if manifest["repository_url"] != row["repository_url"] {
        let old = arr(&plan["config"]["repository_aliases"][work])
            .iter()
            .find(|n| manifest["repository_url"] == format!("https://github.com/{ORG}/{}", s(n)))
            .ok_or_else(|| Error::Invalid("material repository differs".into()))?;
        manifest = collection::relocate_materials(&manifest, s(old), repo)?;
    }
    let historical = row["historical_materials"].is_object();
    let expected_version = if historical {
        &row["historical_materials"]["version"]
    } else {
        &row["version"]
    };
    ensure(
        manifest["schema"] == "mathesis.materials.v1"
            && manifest["work"] == row["work"]
            && manifest["version"] == *expected_version
            && manifest["site_url"] == site,
        "published version or identity differs",
    )?;
    if historical {
        ensure(
            row["manuscript_path"].is_string()
                && expected_version
                    .as_u64()
                    .zip(row["version"].as_u64())
                    .is_some_and(|(a, b)| a > 0 && a < b)
                && manifest == row["historical_materials"],
            "historical materials differ from prepared identity",
        )?;
    }
    // The root's manuscript is independently identified even when its products
    // are historical. Never certify an old PDF/source as the current snapshot.
    if row["manuscript_path"].is_string() {
        let paper: Value = serde_json::from_slice(&fetch.fetch(
            &format!("https://raw.githubusercontent.com/{ORG}/{repo}/main/paper.json"),
            8 * 1024 * 1024,
        )?)?;
        ensure(
            paper["work"]["work"] == row["work"]
                && paper["work"]["current_version"] == manifest["version"]
                && (paper["work"]["repository_name"] == repo
                    || arr(&plan["config"]["repository_aliases"][work])
                        .contains(&paper["work"]["repository_name"])),
            "material manuscript identity differs",
        )?;
        for (kind, name) in [("pdf", "paper.pdf"), ("source", "source.archive")] {
            if !historical {
                ensure(
                    paper["files"][kind]["sha256"] == row["files"][kind]["sha256"],
                    "current material manuscript differs",
                )?;
            }
            let path = if kind == "source" {
                if let Some(path) = paper["files"][kind]["original_path"].as_str() {
                    path
                } else if paper["files"][kind]["path"] == "manuscript/" {
                    // Legacy books declare an extracted directory, not an
                    // archive download. The CURRENT archive is still checked
                    // byte-for-byte in Git and Pages above; never invent a
                    // root archive or treat that directory as its bytes.
                    continue;
                } else {
                    ensure(
                        paper["files"][kind]["path"] == name,
                        "unknown material source path",
                    )?;
                    name
                }
            } else {
                name
            };
            safe_path(path)?;
            let bytes = fetch.fetch(
                &format!("https://raw.githubusercontent.com/{ORG}/{repo}/main/{path}"),
                128 * 1024 * 1024,
            )?;
            ensure(
                paper["files"][kind]["sha256"] == sha(&bytes),
                format!("published material {kind} hash differs"),
            )?;
        }
    }
    if let Some(reading) = manifest["reading"].as_object() {
        for (lang, url) in reading {
            ensure(s(url).starts_with(site), "reading leaves site")?;
            let body = fetch.fetch(s(url), 8 * 1024 * 1024)?;
            let expected = stage
                .join("papers")
                .join(repo)
                .join("site")
                .join(lang)
                .join("index.html");
            if row["mode"] == "paper" && expected.is_file() {
                ensure(
                    body == fs::read(expected)?,
                    "reading differs from prepared text",
                )?;
            }
        }
    }
    for field in ["slides", "visualizations", "videos"] {
        for media in arr(&manifest[field]) {
            for key in if field == "slides" {
                vec!["pdf_url", "notes_url"]
            } else if field == "videos" {
                vec!["url", "mp4_url", "poster_url"]
            } else {
                vec!["url"]
            } {
                let url = s(&media[key]);
                if url.is_empty() {
                    continue;
                }
                media_url(site, url)?;
                let cap = if key.ends_with("pdf_url") || key == "notes_url" {
                    128 * 1024 * 1024
                } else if key == "mp4_url" {
                    128 * 1024 * 1024
                } else {
                    8 * 1024 * 1024
                };
                let body = fetch.fetch(url, cap)?;
                ensure(
                    if key == "mp4_url" {
                        body.get(4..8) == Some(b"ftyp")
                    } else if key.ends_with("pdf_url") || key == "notes_url" {
                        body.starts_with(b"%PDF-")
                    } else if key == "poster_url" {
                        !body.is_empty()
                    } else {
                        String::from_utf8_lossy(&body)
                            .to_lowercase()
                            .contains("<html")
                    },
                    "published media unreadable",
                )?;
            }
        }
    }
    if row["mode"] == "paper" {
        ensure(
            manifest
                == read(
                    &stage
                        .join("papers")
                        .join(repo)
                        .join("site/mathesis-materials.json"),
                )?,
            "manifest not yet published",
        )?
    }
    for (kind, name) in [("pdf", "paper.pdf"), ("source", "source.archive")] {
        if row["manuscript_path"].is_string()
            || (kind == "source" && row["mode"] == "authored_book")
        {
            continue;
        }
        if let Some(hash) = row["files"][kind]["sha256"].as_str() {
            if stage.join("output/papers").join(repo).join(name).is_file() {
                let url = if kind == "pdf" && row["mode"] == "paper" {
                    format!("{site}{name}")
                } else {
                    format!("https://raw.githubusercontent.com/{ORG}/{repo}/main/{name}")
                };
                ensure(
                    sha(&fetch.fetch(&url, 128 * 1024 * 1024)?) == hash,
                    format!("published {kind} hash differs"),
                )?;
            }
        }
    }
    if historical {
        return Ok(json!([]));
    }
    Ok(json!(manifest["reading"]
        .as_object()
        .map(|m| m.keys().collect::<Vec<_>>())
        .unwrap_or_default()))
}
pub fn media_url(site: &str, url: &str) -> Result<()> {
    ensure(
        url.starts_with(site)
            && !url.contains(['%', '\\'])
            && !url
                .split('#')
                .next()
                .unwrap_or("")
                .split('/')
                .any(|p| p == "." || p == "..")
            && url::Url::parse(url)
                .map(|u| u.query().is_none())
                .unwrap_or(false),
        "media leaves paper site",
    )
}
