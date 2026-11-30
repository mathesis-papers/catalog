//! Registration selection for the existing alias adapter. The external tbook
//! parser supplies uses; canonical issue bodies/comments supply marker/source
//! pairs. Routing names alone never establish a registration.
use crate::{
    collection,
    common::*,
    curation::QUEUE,
    github::{Api, State, ORG},
};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path, process::Command};

/// Resolve one complete existing identity, without manufacturing registrations
/// or relaxing tbook's same-document marker/source requirement.
pub fn resolve(
    groups: &Value,
    configured: &str,
    candidates: &[String],
    page: &mut dyn FnMut(&str) -> Result<Value>,
) -> Result<String> {
    ensure(
        candidates.iter().any(|c| c == configured),
        "unsupported registration identity",
    )?;
    let groups = groups
        .as_array()
        .ok_or_else(|| Error::Invalid("invalid tbook request inventory".into()))?;
    if groups.is_empty() {
        // Unbadged links create no written-proof obligation.
        return Ok(configured.into());
    }
    let mut complete = candidates.to_vec();
    complete.sort();
    complete.dedup();
    for group in groups {
        let url = s(&group["request"]);
        let prefix = format!("https://github.com/{QUEUE}/issues/");
        let number = url
            .strip_prefix(&prefix)
            .filter(|n| matches(r"^[1-9][0-9]{0,19}$", n))
            .ok_or_else(|| {
                Error::Invalid("written-proof registration has no canonical request".into())
            })?;
        let path = format!("/repos/{QUEUE}/issues/{number}");
        let issue = page(&path)?;
        ensure(
            issue["number"].as_u64().map(|n| n.to_string()).as_deref() == Some(number)
                && issue.get("pull_request").is_none(),
            "registration URL is not the expected issue",
        )?;
        let mut documents = vec![s(&issue["body"]).to_owned()];
        if issue["comments"].as_u64().unwrap_or(0) > 0 {
            for n in 1..=100 {
                let batch = page(&format!("{path}/comments?per_page=100&page={n}"))?;
                let batch = batch
                    .as_array()
                    .ok_or_else(|| Error::Invalid("invalid registration comment page".into()))?;
                documents.extend(batch.iter().map(|c| s(&c["body"]).to_owned()));
                if batch.len() < 100 {
                    break;
                }
                ensure(
                    n < 100,
                    "registration comments exceed bounded observation; no partial resolution",
                )?;
            }
        }
        let uses = group["uses"]
            .as_array()
            .filter(|u| !u.is_empty())
            .ok_or_else(|| Error::Invalid("written-proof group has no uses".into()))?;
        for usage in uses {
            let (book, id, doi, source) = (
                s(&usage["book"]),
                s(&usage["id"]),
                s(&usage["doi"]),
                s(&usage["source"]),
            );
            ensure(
                !book.is_empty() && !id.is_empty() && !doi.is_empty() && !source.is_empty(),
                "incomplete written-proof source",
            )?;
            let clause = format!("DOI:{doi} | {source}");
            complete.retain(|repo| {
                let marker = format!("<!-- tbook:{repo}:{book}:{id} -->");
                documents
                    .iter()
                    .any(|body| body.contains(&marker) && body.contains(&clause))
            });
        }
    }
    ensure(complete.len() == 1, format!("registration identity gap: expected one complete admitted identity, found {}; preserve configuration and resolve canonical marker/source evidence", complete.len()))?;
    Ok(complete.remove(0))
}

/// Ordinary publisher adaptation, before its optimistic book transaction. Only
/// admitted template code runs; manuscript/book code is data in a scratch root.
pub fn relocate(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    template: &Path,
    saved: &BTreeMap<String, Vec<u8>>,
    old: &str,
    work: &str,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let paper: Value = serde_json::from_slice(&saved["paper.json"])?;
    ensure(
        paper["work"]["work"] == work,
        "registration belongs to another work",
    )?;
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    for (name, entry) in &remote.entries {
        if name == "site.toml"
            || name == ".mathesis/book.json"
            || (name.starts_with("books/")
                && (name.ends_with(".md") || name.ends_with("/book.toml")))
        {
            ensure(
                entry["type"] == "blob" && matches!(s(&entry["mode"]), "100644" | "100755"),
                "unsupported registration input mode",
            )?;
            let bytes = match saved.get(name) {
                Some(b) => b.clone(),
                None => api.blob(repo, entry)?,
            };
            atomic(&confined(root, name)?, &bytes)?;
        }
    }
    let mapping = read(&root.join(".mathesis/book.json"))?;
    ensure(
        mapping["work"] == paper["work"]["work"]
            && mapping["version"] == paper["work"]["current_version"],
        "registration belongs to another work/version",
    )?;
    let output = Command::new("bash")
        .arg(template.join("tbook"))
        .args(["requests", "--json"])
        .current_dir(root)
        .env("TBOOK_ROOT", root)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env_remove("PYTHONPATH")
        .env_remove("TBOOK_REPO")
        .env_remove("TBOOK_BASE_URL")
        .output()?;
    ensure(
        output.status.success(),
        format!("{repo}: admitted tbook request inventory failed; no registration rewrite"),
    )?;
    let groups: Value = serde_json::from_slice(&output.stdout)?;
    for group in groups
        .as_array()
        .ok_or_else(|| Error::Invalid("invalid tbook inventory".into()))?
    {
        for usage in arr(&group["uses"]) {
            ensure(
                usage["book"] == mapping["book"],
                "registration inventory contains another book",
            )?;
        }
    }
    let config: toml::Value = toml::from_str(
        std::str::from_utf8(&saved["site.toml"])
            .map_err(|_| Error::Invalid("invalid site config".into()))?,
    )
    .map_err(|e| Error::Invalid(e.to_string()))?;
    let configured = config
        .get("site")
        .and_then(|site| site.get("repo"))
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let candidates = vec![
        format!("{ORG}/{}", s(&paper["work"]["repository_name"])),
        format!("{ORG}/{repo}"),
    ];
    let registration = resolve(&groups, configured, &candidates, &mut |p| {
        api.call("GET", p, None, false)?
            .ok_or_else(|| Error::Invalid("canonical registration absent".into()))
    })?;
    collection::relocate_book(saved, old, repo, &registration)
}
