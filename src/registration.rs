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
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::Command,
};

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

pub struct AliasNavigation<'a> {
    pub aliases: &'a [Value],
    pub provider_id: Option<u64>,
    pub lookup: &'a mut dyn FnMut(&str) -> Result<Value>,
}

/// Ordinary publisher adaptation, before its optimistic book transaction. Only
/// admitted template code runs; manuscript/book code is data in a scratch root.
pub fn relocate(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    template: &Path,
    saved: &BTreeMap<String, Vec<u8>>,
    work: &str,
    navigation: AliasNavigation<'_>,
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
    let output = crate::metadata_process::output(
        Command::new("bash")
            .arg(template.join("tbook"))
            .args(["requests", "--json"])
            .current_dir(root)
            .env("TBOOK_ROOT", root)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env_remove("PYTHONPATH")
            .env_remove("TBOOK_REPO")
            .env_remove("TBOOK_BASE_URL"),
        &format!("{repo}: admitted tbook request inventory"),
    )?;
    ensure(
        output.status.success(),
        format!(
            "{repo}: admitted tbook request inventory exited {:?}; no registration rewrite",
            output.status.code()
        ),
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
    let site = config.get("site");
    let configured = site
        .and_then(|site| site.get("repo"))
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let aliases: Vec<_> = navigation.aliases.iter().map(s).collect();
    let old = aliases
        .first()
        .copied()
        .ok_or_else(|| Error::Invalid("missing original book alias".into()))?;
    ensure(
        aliases
            .iter()
            .all(|name| matches(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$", name)),
        "invalid book alias",
    )?;
    let frozen = s(&paper["work"]["repository_name"]);
    let candidates: Vec<_> = aliases
        .iter()
        .copied()
        .chain(std::iter::once(repo))
        .map(|name| format!("{ORG}/{name}"))
        .collect();
    let prefix = format!("{ORG}/");
    let site_prefix = format!("{}/", crate::github::SITE);
    let base = site
        .and_then(|site| site.get("base_url"))
        .and_then(toml::Value::as_str)
        .and_then(|url| url.strip_prefix(&site_prefix))
        .and_then(|url| url.strip_suffix('/'))
        .unwrap_or("");
    let mut verified = BTreeSet::new();
    let mut verify = |name, already_admitted| -> Result<()> {
        if name != repo
            && name != already_admitted
            && aliases.contains(&name)
            && verified.insert(name)
        {
            let requested = format!("{ORG}/{name}");
            let observed = (navigation.lookup)(&requested)?;
            ensure(
                navigation.provider_id.is_some_and(|id| id > 0)
                    && observed["id"].as_u64() == navigation.provider_id
                    && observed["full_name"] == format!("{ORG}/{repo}")
                    && observed["private"] == false
                    && observed["archived"] == false,
                format!("{work}: historical registration alias {requested} did not resolve to the current paper repository"),
            )?;
        }
        Ok(())
    };
    verify(frozen, old)?;
    verify(configured.strip_prefix(&prefix).unwrap_or(""), frozen)?;
    verify(base, old)?;
    let registration = resolve(&groups, configured, &candidates, &mut |p| {
        api.call("GET", p, None, false)?
            .ok_or_else(|| Error::Invalid("canonical registration absent".into()))
    })?;
    verify(registration.strip_prefix(&prefix).unwrap_or(""), frozen)?;
    collection::relocate_book_with_aliases(saved, old, repo, &registration, &verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const WORK: &str = "a320043-square-values-refutation";
    const FROZEN: &str = "6af0f0e8964ba435e7b3ffca";
    const CURRENT: &str = "10.5281-zenodo.24058056-oeis-a320043-comments-revision-43-a-square-value-refutation-extending-zhu-s";
    const ID: u64 = 1456942858;
    const CLAUSE: &str = "DOI:10.5281/zenodo.24058057 | The main theorem";

    struct ReadOnly {
        documents: Vec<String>,
    }
    impl Api for ReadOnly {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            _: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            assert_eq!(method, "GET");
            let issue_path = format!("/repos/{QUEUE}/issues/42");
            let document = if path == issue_path {
                json!({"number":42,"body":self.documents[0],"comments":self.documents.len()-1})
            } else {
                assert_eq!(path, format!("{issue_path}/comments?per_page=100&page=1"));
                json!([{ "body":self.documents[1] }])
            };
            Ok(Some(document))
        }
        fn blob(&mut self, _: &str, _: &Value) -> Result<Vec<u8>> {
            Ok(packed(&json!({"work":WORK,"book":WORK,"version":2})))
        }
    }

    #[test]
    fn migrated_book_registration_requires_same_provider_and_same_document_proof() {
        let temp = tempfile::tempdir().unwrap();
        let inventory = json!([{"request":format!("https://github.com/{QUEUE}/issues/42"),
            "uses":[{"book":WORK,"id":"main","doi":"10.5281/zenodo.24058057","source":"The main theorem"}]}]);
        atomic(
            &temp.path().join("tbook"),
            format!("cat <<'FIXTURE'\n{inventory}\nFIXTURE\n").as_bytes(),
        )
        .unwrap();
        let paper =
            packed(&json!({"work":{"work":WORK,"repository_name":FROZEN,"current_version":2}}));
        let intro = b"Frozen source and credit\n";
        let guide = format!("Open {}/{WORK}/\n", crate::github::SITE);
        let files = BTreeMap::from([
            ("paper.json".into(), paper.clone()),
            (
                ".mathesis/generated.json".into(),
                packed(&json!({"sha256":{"paper.json":sha(&paper),"README.md":sha(intro)}})),
            ),
            (
                "README.md".into(),
                [
                    intro.as_slice(),
                    collection::FRONT.as_bytes(),
                    guide.as_bytes(),
                ]
                .concat(),
            ),
            (
                "site.toml".into(),
                format!(
                    "[site]\nrepo = \"{ORG}/{WORK}\"\nbase_url = \"{}/{WORK}/\"\n",
                    crate::github::SITE
                )
                .into_bytes(),
            ),
        ]);
        let state = State {
            branch: "main".into(),
            parent: "a".repeat(40),
            tree: "b".repeat(40),
            entries: BTreeMap::from([(
                ".mathesis/book.json".into(),
                json!({"type":"blob","mode":"100644"}),
            )]),
        };
        let aliases = [json!(FROZEN), json!(WORK)];
        let marker = format!("<!-- tbook:{ORG}/{WORK}:{WORK}:main -->");
        let original = format!("{marker}\n{CLAUSE}");
        let adapt = |saved: &BTreeMap<String, Vec<u8>>, provider_id, documents| {
            relocate(
                &mut ReadOnly { documents },
                CURRENT,
                &state,
                temp.path(),
                saved,
                WORK,
                AliasNavigation {
                    aliases: &aliases,
                    provider_id: Some(ID),
                    lookup: &mut |requested| {
                        assert!(
                            requested == format!("{ORG}/{WORK}")
                                || requested == format!("{ORG}/{FROZEN}")
                        );
                        Ok(
                            json!({"id":provider_id,"full_name":format!("{ORG}/{CURRENT}"),"private":false,"archived":false}),
                        )
                    },
                },
            )
        };
        let moved = adapt(&files, ID, vec![original.clone()]).unwrap();
        let mut root: Value = serde_json::from_slice(&moved["paper.json"]).unwrap();
        assert_eq!(root["work"]["repository_name"], CURRENT);
        root["work"]["repository_name"] = json!(FROZEN);
        assert_eq!(
            root,
            serde_json::from_slice::<Value>(&files["paper.json"]).unwrap()
        );
        let mut manifest: Value =
            serde_json::from_slice(&moved[".mathesis/generated.json"]).unwrap();
        assert_eq!(manifest["sha256"]["paper.json"], sha(&moved["paper.json"]));
        manifest["sha256"]["paper.json"] = json!(sha(&paper));
        assert_eq!(
            manifest,
            serde_json::from_slice::<Value>(&files[".mathesis/generated.json"]).unwrap()
        );
        let config = std::str::from_utf8(&moved["site.toml"]).unwrap();
        assert!(config.contains(&format!("repo = \"{ORG}/{WORK}\"")));
        assert!(config.contains(&format!(
            "base_url = \"{}/{CURRENT}/\"",
            crate::github::SITE
        )));
        assert!(std::str::from_utf8(&moved["README.md"])
            .unwrap()
            .contains(&format!("{}/{CURRENT}/", crate::github::SITE)));
        assert_eq!(adapt(&moved, ID, vec![original.clone()]).unwrap(), moved);
        assert!(adapt(&moved, ID + 1, vec![original.clone()])
            .unwrap_err()
            .to_string()
            .contains("did not resolve to the current paper repository"));
        // The exact original registration also survives a second pass. Once
        // root metadata uses CURRENT, its historical alias must still resolve
        // to the same live provider ID, rather than trusting its spelling.
        let frozen_marker = format!("<!-- tbook:{ORG}/{FROZEN}:{WORK}:main -->");
        let frozen_document = format!("{frozen_marker}\n{CLAUSE}");
        let mut frozen_registration = files.clone();
        frozen_registration.insert(
            "site.toml".into(),
            format!(
                "[site]\nrepo = \"{ORG}/{FROZEN}\"\nbase_url = \"{}/{WORK}/\"\n",
                crate::github::SITE
            )
            .into_bytes(),
        );
        let frozen_moved = adapt(&frozen_registration, ID, vec![frozen_document.clone()]).unwrap();
        assert_eq!(
            adapt(&frozen_moved, ID, vec![frozen_document.clone()]).unwrap(),
            frozen_moved
        );
        assert!(adapt(&frozen_moved, ID + 1, vec![frozen_document])
            .unwrap_err()
            .to_string()
            .contains("did not resolve to the current paper repository"));
        assert!(adapt(&files, ID + 1, vec![original])
            .unwrap_err()
            .to_string()
            .contains("did not resolve to the current paper repository"));
        assert!(adapt(&files, ID, vec![marker, CLAUSE.into()])
            .unwrap_err()
            .to_string()
            .contains("expected one complete admitted identity, found 0"));
    }
}
