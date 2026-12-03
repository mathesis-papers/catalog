use crate::{
    common::*,
    github::{ORG, SITE},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};
pub const SCHEMA: &str = "mathesis.paper-collection.v1";
pub const MARKER: &str = ".mathesis/collection.json";
pub const FRONT: &str =
    "\n<!-- Mathesis generated repository guide; refresh with paper.py front. -->\n";
pub fn front_prefix(data: &[u8]) -> Result<&[u8]> {
    let pos = data
        .windows(FRONT.len())
        .position(|w| w == FRONT.as_bytes())
        .ok_or_else(|| Error::Invalid("missing generated README delimiter".into()))?;
    Ok(&data[..pos])
}
pub fn deployment_files() -> BTreeMap<String, Vec<u8>> {
    BTreeMap::from([
        (
            ".github/workflows/pages.yml".into(),
            include_bytes!("../controls/collection-pages.yml").to_vec(),
        ),
        (
            ".mathesis/catalog-control.lock.json".into(),
            packed(
                &json!({"schema":"mathesis.catalog-control-pin.v1","repository":"mathesis-papers/catalog","revision":env!("MATHESIS_CATALOG_CONTROL_REVISION")}),
            ),
        ),
    ])
}
pub fn validate_aliases(mapping: &Value, aliases: &Value) -> Result<()> {
    if aliases.is_null() {
        return Ok(());
    }
    let mut used: BTreeSet<String> = object(mapping)?
        .values()
        .map(|r| s(r).to_lowercase())
        .collect();
    for (work, names) in object(aliases)? {
        ensure(
            !mapping[work].is_null() && !arr(names).is_empty(),
            "aliases must belong to mapped works and be nonempty",
        )?;
        for n in arr(names) {
            let n = s(n);
            ensure(
                matches(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$", n) && used.insert(n.to_lowercase()),
                "alias unsafe or collides",
            )?;
        }
    }
    Ok(())
}
pub fn relocate_materials(v: &Value, old: &str, new: &str) -> Result<Value> {
    let old_base = format!("{SITE}/{old}/");
    let new_base = format!("{SITE}/{new}/");
    ensure(
        v["repository_url"] == format!("https://github.com/{ORG}/{old}")
            && v["site_url"] == old_base,
        "legacy materials identity differs",
    )?;
    fn replace(v: &Value, a: &str, b: &str) -> Value {
        match v {
            Value::String(t) => json!(t
                .strip_prefix(a)
                .map(|x| format!("{b}{x}"))
                .unwrap_or_else(|| t.clone())),
            Value::Array(v) => v.iter().map(|v| replace(v, a, b)).collect(),
            Value::Object(m) => m
                .iter()
                .map(|(k, v)| (k.clone(), replace(v, a, b)))
                .collect(),
            _ => v.clone(),
        }
    }
    let mut value = replace(v, &old_base, &new_base);
    value["repository_url"] = json!(format!("https://github.com/{ORG}/{new}"));
    Ok(value)
}
pub fn relocate_book(
    files: &BTreeMap<String, Vec<u8>>,
    old: &str,
    new: &str,
    registration_repo: &str,
) -> Result<BTreeMap<String, Vec<u8>>> {
    relocate_book_with_aliases(files, old, new, registration_repo, &BTreeSet::new())
}

pub(crate) fn relocate_book_with_aliases(
    files: &BTreeMap<String, Vec<u8>>,
    old: &str,
    new: &str,
    registration_repo: &str,
    verified_aliases: &BTreeSet<&str>,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut paper: Value = serde_json::from_slice(&files["paper.json"])?;
    let mut marker: Value = serde_json::from_slice(&files[".mathesis/generated.json"])?;
    ensure(
        marker["sha256"]["paper.json"] == sha(&files["paper.json"]),
        "book metadata edited outside publisher",
    )?;
    let current = s(&paper["work"]["repository_name"]);
    ensure(
        current == old || current == new || verified_aliases.contains(current),
        "book repository differs",
    )?;
    let config = String::from_utf8(files["site.toml"].clone())
        .map_err(|_| Error::Invalid("invalid site config".into()))?;
    let parsed: toml::Value = toml::from_str(&config).map_err(|e| Error::Invalid(e.to_string()))?;
    let source_repo = format!("{ORG}/{current}");
    let original_repo = format!("{ORG}/{old}");
    let consumer_repo = format!("{ORG}/{new}");
    let configured_repo = parsed
        .get("site")
        .and_then(|site| site.get("repo"))
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let local_repo = |name: &str| {
        name == source_repo
            || name == consumer_repo
            || name == original_repo
            || name
                .strip_prefix(&format!("{ORG}/"))
                .is_some_and(|alias| verified_aliases.contains(alias))
    };
    ensure(
        local_repo(registration_repo),
        "unsupported registration repository",
    )?;
    ensure(
        local_repo(configured_repo)
            && config
                .matches(&format!("repo = \"{configured_repo}\""))
                .count()
                == 1,
        "book repository config differs",
    )?;
    let base_url = parsed
        .get("site")
        .and_then(|site| site.get("base_url"))
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let base_repo = base_url
        .strip_prefix(&format!("{SITE}/"))
        .and_then(|name| name.strip_suffix('/'))
        .unwrap_or("");
    let base_setting = format!("base_url = \"{base_url}\"");
    ensure(
        (base_repo == old || base_repo == new || verified_aliases.contains(base_repo))
            && config.matches(&base_setting).count() == 1,
        "book address config differs",
    )?;
    let prefix = front_prefix(&files["README.md"])?;
    ensure(
        marker["sha256"]["README.md"] == sha(prefix),
        "book README prefix differs",
    )?;
    let new_base = format!("{SITE}/{new}/");
    let mut guide = String::from_utf8_lossy(&files["README.md"][prefix.len()..]).into_owned();
    for alias in std::iter::once(old).chain(verified_aliases.iter().copied()) {
        guide = guide.replace(&format!("{SITE}/{alias}/"), &new_base);
    }
    let mut out = files.clone();
    out.insert(
        "site.toml".into(),
        config
            .replace(
                &format!("repo = \"{configured_repo}\""),
                &format!("repo = \"{registration_repo}\""),
            )
            .replace(&base_setting, &format!("base_url = \"{new_base}\""))
            .into_bytes(),
    );
    out.insert("README.md".into(), [prefix, guide.as_bytes()].concat());
    if current != new {
        // Only the mutable root descriptor follows authenticated navigation.
        // The source registration and every frozen version retain their bytes;
        // the strict native checker can then bind either historical registration
        // or the current public route without inventing a publication alias.
        paper["work"]["repository_name"] = json!(new);
        let bytes = packed(&paper);
        marker["sha256"]["paper.json"] = json!(sha(&bytes));
        out.insert("paper.json".into(), bytes);
        out.insert(".mathesis/generated.json".into(), packed(&marker));
    }
    Ok(out)
}
pub fn ownership(files: &BTreeMap<String, Vec<u8>>, work: &str, version: &Value) -> Vec<u8> {
    let hashes: Value = files
        .iter()
        .filter(|(n, _)| n.as_str() != MARKER)
        .map(|(n, b)| (n.clone(), json!(sha(b))))
        .collect();
    let blobs: Value = files
        .iter()
        .filter(|(n, _)| n.as_str() != MARKER)
        .map(|(n, b)| (n.clone(), json!(blob_sha(b))))
        .collect();
    packed(
        &json!({"schema":SCHEMA,"work":work,"version":version,"sha256":hashes,"git_blobs":blobs}),
    )
}
pub fn page(title: &str, authors: &str, content: &str, lang: &str) -> String {
    format!(
        r#"<!doctype html><html lang="{}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{} — Mathesis</title><style>body{{max-width:68rem;margin:3rem auto;padding:0 2rem;font:18px/1.7 Georgia,serif}}header,article{{max-width:48rem}}nav{{display:flex;flex-wrap:wrap;gap:1rem}}p{{overflow-wrap:anywhere}}a{{color:#357053}}</style><link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/katex@0.16.22/dist/katex.min.css"><script defer src="https://cdn.jsdelivr.net/npm/katex@0.16.22/dist/katex.min.js"></script><script defer src="https://cdn.jsdelivr.net/npm/katex@0.16.22/dist/contrib/auto-render.min.js" onload="renderMathInElement(document.body,{{delimiters:[{{left:'$$',right:'$$',display:true}},{{left:'$',right:'$',display:false}},{{left:'\\(',right:'\\)',display:false}},{{left:'\\[',right:'\\]',display:true}}],throwOnError:false}})"></script></head><body><header><a href="https://papers.trureturing.org/">Mathesis papers</a><h1>{}</h1><p>{}</p></header>{}<footer><a href="https://mathesis-omega-research.apps.chrono-ai.fun/contribute">Contribute to the mathematics and its formalization</a></footer></body></html>"#,
        html(lang),
        html(title),
        html(title),
        html(authors),
        content
    )
}
fn paragraphs(t: &str) -> String {
    t.split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!("<p>{}</p>", html(p).replace('\n', " ")))
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn copy_tree(source: &Path, dest: &Path) -> Result<()> {
    ensure(!dest.exists(), "destination already exists")?;
    fs::create_dir_all(dest)?;
    for (n, b) in files(source, &[])? {
        let p = confined(dest, &n)?;
        put_file(&p, &b, &mode(&source.join(n))?)?;
    }
    Ok(())
}
pub fn prepare(projection: &Path, detail: &Value, dest: &Path, api_base: &str) -> Result<()> {
    prepare_inner(projection, detail, dest, api_base, false)
}

/// Initial mapping only: preserve complete readable source members before the
/// first immutable Git publication. Existing paper editions are not backfilled.
pub fn prepare_new(projection: &Path, detail: &Value, dest: &Path, api_base: &str) -> Result<()> {
    prepare_inner(projection, detail, dest, api_base, true)
}

fn prepare_inner(
    projection: &Path,
    detail: &Value,
    dest: &Path,
    api_base: &str,
    new_manuscript_members: bool,
) -> Result<()> {
    let paper = read(&projection.join("paper.json"))?;
    let w = &paper["work"];
    ensure(
        w["publication"] == "public" && w["license"] == "CC-BY-4.0",
        "paper outside public scope",
    )?;
    let identity = detail["id"]
        .as_str()
        .or_else(|| detail["record"].as_str())
        .unwrap_or("");
    let version = detail
        .get("revision")
        .or_else(|| detail.get("version"))
        .unwrap_or(&Value::Null);
    ensure(
        identity == s(&w["work"]) && same_version(version, &w["current_version"]),
        "detail differs from frozen version",
    )?;
    copy_tree(projection, dest)?;
    let title = s(&w["title"]);
    let authors = arr(&w["authors"])
        .iter()
        .map(|a| s(&a["name"]))
        .collect::<Vec<_>>()
        .join(", ");
    let repo = s(&w["repository_name"]);
    let site = format!("{SITE}/{repo}/");
    let repository = format!("https://github.com/{ORG}/{repo}");
    let source = if projection.join("source.archive").is_file() {
        format!("{repository}/raw/refs/heads/main/source.archive")
    } else {
        format!("{repository}/tree/main/manuscript")
    };
    let mut links = vec![
        ("PDF".to_owned(), format!("{site}paper.pdf")),
        ("Source".into(), source),
        (
            "Citation".into(),
            format!("{repository}/blob/main/CITATION.cff"),
        ),
        ("Repository".into(), repository.clone()),
        (
            "Mathesis record".into(),
            format!(
                "{}/papers/{}?version={}",
                api_base.trim_end_matches('/'),
                urlpart(s(&w["record"])),
                w["current_version"]
            ),
        ),
    ];
    if let Some(doi) = w["doi"].as_str() {
        links.push(("DOI".into(), format!("https://doi.org/{doi}")))
    }
    if let Some(u) = detail["lean"]["url"].as_str() {
        links.push(("Lean source".into(), u.into()))
    }
    let mut reading = json!({});
    for lang in ["en", "zh"] {
        if let Some(text) = detail["plain_language"][lang]
            .as_str()
            .filter(|t| !t.trim().is_empty())
        {
            let url = format!("{site}{lang}/");
            reading[lang] = json!(url);
            links.push((
                (if lang == "en" {
                    "Read in English"
                } else {
                    "中文解读"
                })
                .into(),
                url,
            ));
            atomic(
                &dest.join(format!("site/{lang}/index.html")),
                page(
                    title,
                    &authors,
                    &format!(
                        "<nav><a href=\"../\">{}</a></nav><article>{}</article>",
                        if lang == "en" { "Paper" } else { "论文" },
                        paragraphs(text)
                    ),
                    lang,
                )
                .as_bytes(),
            )?;
        }
    }
    let nav = links
        .iter()
        .map(|(l, u)| format!("<a href=\"{}\">{}</a>", html(u), html(l)))
        .collect::<Vec<_>>()
        .join("");
    let mut citation = format!("{authors}. {title}. Version {}.", w["current_version"]);
    if let Some(d) = w["doi"].as_str() {
        citation.push_str(&format!(" https://doi.org/{d}"))
    }
    let content=format!("<p>Published paper · Version {} · CC BY 4.0</p><nav>{nav}</nav><article><h2>Abstract</h2>{}<h2>Citation</h2><p>{}</p>{}</article>",w["current_version"],paragraphs(w["abstract_text"].as_str().or_else(||detail["abstract"].as_str()).unwrap_or("")),html(&citation),if detail["lean"].is_object(){"<h2>Formalization</h2><p>Published Lean source accompanies this paper. Exact statement coverage and independently checked contributions are recorded on its Mathesis page.</p>"}else{""});
    atomic(
        &dest.join("site/index.html"),
        page(title, &authors, &content, "en").as_bytes(),
    )?;
    write(
        &dest.join("site/mathesis-materials.json"),
        &json!({"schema":"mathesis.materials.v1","work":w["work"],"version":w["current_version"],"repository_url":repository,"site_url":site,"doi":w["doi"],"reading":reading,"slides":[],"visualizations":[]}),
    )?;
    for (n, b) in deployment_files() {
        atomic(&dest.join(n), &b)?;
    }
    for (n, b) in files(projection, &[])? {
        atomic(
            &dest.join(format!("versions/v{}/{}", w["current_version"], n)),
            &b,
        )?;
    }
    if new_manuscript_members {
        crate::source_members::materialize(projection, dest)?;
    }
    let current = files(dest, &[])?;
    atomic(
        &dest.join(MARKER),
        &ownership(&current, s(&w["work"]), &w["current_version"]),
    )
}
pub fn legacy_projection(source: &Path, dest: &Path) -> Result<()> {
    copy_tree(source, dest)?;
    let original = dest.join("source.archive");
    let target = dest.join("manuscript/original-source.archive");
    ensure(
        original.is_file() && !target.exists(),
        "legacy source missing or occupied",
    )?;
    fs::create_dir_all(target.parent().unwrap())?;
    fs::rename(original, target)?;
    let mut p = read(&dest.join("paper.json"))?;
    p["files"]["source"]["path"] = json!("manuscript/");
    p["files"]["source"]["original_path"] = json!("manuscript/original-source.archive");
    write(&dest.join("paper.json"), &p)?;
    let mut marker = read(&dest.join(".mathesis/generated.json"))?;
    let hashes: Value = files(dest, &[])?
        .into_iter()
        .filter(|(n, _)| n != ".mathesis/generated.json")
        .map(|(n, b)| (n, json!(sha(&b))))
        .collect();
    marker["generated_paths"] = json!(object(&hashes)?.keys().collect::<Vec<_>>());
    marker["snapshot_identity"] = json!(digest(&hashes));
    marker["sha256"] = hashes;
    write(&dest.join(".mathesis/generated.json"), &marker)
}
pub fn redirect_documents(mapping: &Value, aliases: &Value) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut output = BTreeMap::new();
    if aliases.is_null() || object(aliases)?.is_empty() {
        return Ok(output);
    }
    let destinations: Value = object(aliases)?
        .iter()
        .flat_map(|(w, names)| {
            arr(names)
                .iter()
                .map(move |n| (s(n).to_owned(), mapping[w].clone()))
        })
        .collect();
    let script=format!("<script>const names={};const parts=location.pathname.split('/');if(names[parts[1]]){{parts[1]=names[parts[1]];location.replace(parts.join('/')+location.search+location.hash)}}</script>",serde_json::to_string(&destinations)?.replace('<',"\\u003c"));
    output.insert("404.html".into(),format!("<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Mathesis papers</title>{script}<p>This paper may have moved. <a href=\"/\">Browse the papers</a>.</p></html>\n").into_bytes());
    for (w, names) in object(aliases)? {
        let repo = s(&mapping[w]);
        for old in arr(names) {
            let old = s(old);
            for suffix in ["", "en/", "zh/"] {
                let url = format!("{SITE}/{repo}/{suffix}");
                output.insert(format!("{old}/{suffix}index.html"),format!("<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><link rel=\"canonical\" href=\"{}\">{script}<p><a href=\"{}\">Open the paper</a>.</p></html>\n",html(&url),html(&url)).into_bytes());
            }
        }
    }
    Ok(output)
}

pub fn redirects(site: &Path, mapping: &Value, aliases: &Value, projections: &Path) -> Result<()> {
    for (path, bytes) in redirect_documents(mapping, aliases)? {
        atomic(&site.join(path), &bytes)?;
    }
    if aliases.is_null() {
        return Ok(());
    }
    for (work, names) in object(aliases)? {
        let repo = s(&mapping[work]);
        for old in arr(names) {
            atomic(
                &site.join(s(old)).join("paper.pdf"),
                &fs::read(projections.join(repo).join("paper.pdf"))?,
            )?;
        }
    }
    Ok(())
}
