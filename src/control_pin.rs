//! Retain a paper's immutable Pages client when only catalog outputs changed.
//! GitHub's complete Git objects authenticate equality; a paper cannot assert it.
use crate::{
    common::*,
    github::{Api, State, ORG},
};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

pub const LOCK: &str = ".mathesis/catalog-control.lock.json";
const ENTRY_LIMIT: usize = 20_000;
const TEXT_LIMIT: usize = 4 * 1024 * 1024;
const CACHE_OLD: usize = 3;
type Identity = BTreeMap<String, (String, String, String)>;

fn pin(bytes: &[u8]) -> Result<String> {
    ensure(bytes.len() <= 4096, "Pages control lock exceeds bound")?;
    let value: Value = serde_json::from_slice(bytes)?;
    ensure(
        value.as_object().is_some_and(|v| v.len() == 3)
            && value["schema"] == "mathesis.catalog-control-pin.v1"
            && value["repository"] == "mathesis-papers/catalog",
        "unsupported Pages control lock",
    )?;
    let revision = s(&value["revision"]);
    full_sha(revision)?;
    Ok(revision.into())
}

fn tree_hash(children: &[(String, String, String, String)]) -> Result<String> {
    let mut children = children.to_vec();
    children.sort_by_cached_key(|(name, kind, _, _)| {
        let mut name = name.as_bytes().to_vec();
        name.push(if kind == "tree" { b'/' } else { 0 });
        name
    });
    let mut bytes = Vec::new();
    for (name, kind, mode, sha) in children {
        bytes.extend_from_slice(if kind == "tree" {
            b"40000"
        } else {
            mode.as_bytes()
        });
        bytes.push(b' ');
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        for index in (0..40).step_by(2) {
            bytes.push(
                u8::from_str_radix(&sha[index..index + 2], 16)
                    .map_err(|_| Error::Invalid("invalid Git tree object identity".into()))?,
            );
        }
    }
    let mut hash = Sha1::new();
    hash.update(format!("tree {}\0", bytes.len()).as_bytes());
    hash.update(&bytes);
    Ok(format!("{:x}", hash.finalize()))
}

fn identity(value: &Value, expected: &str) -> Result<Identity> {
    ensure(
        value["sha"] == expected && value["truncated"] == false,
        "catalog control tree is incomplete or has another identity",
    )?;
    let rows = value["tree"]
        .as_array()
        .ok_or_else(|| Error::Invalid("catalog control tree entries missing".into()))?;
    ensure(
        rows.len() <= ENTRY_LIMIT,
        "catalog control tree exceeds bound",
    )?;
    let mut size = 0;
    let mut nodes: Identity = BTreeMap::new();
    for row in rows {
        let path = s(&row["path"]);
        safe_path(path)?;
        size += path.len();
        ensure(
            path.len() <= 4096 && size <= TEXT_LIMIT && !path.chars().any(char::is_control),
            "catalog control tree paths exceed bound",
        )?;
        let kind = s(&row["type"]);
        let mode = s(&row["mode"]);
        ensure(
            matches!(
                (kind, mode),
                ("tree", "040000")
                    | ("blob", "100644" | "100755" | "120000")
                    | ("commit", "160000")
            ),
            "unsupported catalog Git entry type/mode",
        )?;
        full_sha(s(&row["sha"]))?;
        ensure(
            nodes
                .insert(
                    path.into(),
                    (kind.into(), mode.into(), s(&row["sha"]).into()),
                )
                .is_none(),
            "duplicate catalog control tree path",
        )?;
    }
    // Verify the recursive inventory against the actual Git Merkle roots as
    // well as the provider's truncation flag. Omitted entries cannot look equal.
    let mut children = BTreeMap::<String, Vec<(String, String, String, String)>>::new();
    for (path, (kind, mode, sha)) in &nodes {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        ensure(
            parent.is_empty() || nodes.get(parent).is_some_and(|n| n.0 == "tree"),
            "catalog recursive inventory omits a parent tree",
        )?;
        children.entry(parent.into()).or_default().push((
            name.into(),
            kind.clone(),
            mode.clone(),
            sha.clone(),
        ));
    }
    for (path, (kind, _, sha)) in &nodes {
        if kind == "tree" {
            ensure(
                tree_hash(children.get(path).map(Vec::as_slice).unwrap_or(&[]))? == *sha,
                "catalog recursive inventory differs from its Git subtree",
            )?;
        }
    }
    ensure(
        tree_hash(children.get("").map(Vec::as_slice).unwrap_or(&[]))? == expected,
        "catalog recursive inventory differs from its Git root",
    )?;
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "src/lib.rs",
        "src/main.rs",
        "src/common.rs",
        "src/github.rs",
        "src/pages.rs",
        "controls/collection-pages.yml",
    ] {
        ensure(
            nodes
                .get(path)
                .is_some_and(|n| n.0 == "blob" && n.1 == "100644"),
            "catalog control source is incomplete",
        )?;
    }
    Ok(nodes
        .into_iter()
        .filter(|(path, node)| node.0 != "tree" && !crate::publisher::catalog_managed(path))
        .collect())
}

fn read_identity(api: &mut dyn Api, revision: &str) -> Result<Identity> {
    full_sha(revision)?;
    let base = format!("/repos/{ORG}/catalog/git");
    let commit = api
        .call("GET", &format!("{base}/commits/{revision}"), None, false)?
        .ok_or_else(|| Error::Invalid("catalog control commit missing".into()))?;
    ensure(
        commit["sha"] == revision,
        "catalog control commit identity differs",
    )?;
    let tree = s(&commit["tree"]["sha"]);
    full_sha(tree)?;
    let data = api
        .call(
            "GET",
            &format!("{base}/trees/{tree}?recursive=1"),
            None,
            false,
        )?
        .ok_or_else(|| Error::Invalid("catalog control tree missing".into()))?;
    identity(&data, tree)
}

#[derive(Default)]
pub struct Retention {
    compiled: Option<Arc<Identity>>,
    old: BTreeMap<String, Arc<Identity>>,
    order: VecDeque<String>,
}

impl Retention {
    /// Optional optimization: malformed/absent old locks use the current pin.
    /// Immutable source read/identity failures propagate before publication;
    /// they never authorize retaining an unverified executable revision.
    pub fn preserve(
        &mut self,
        api: &mut dyn Api,
        repo: &str,
        remote: &State,
        files: &mut BTreeMap<String, Vec<u8>>,
    ) -> Result<bool> {
        self.preserve_compiled(
            api,
            repo,
            remote,
            files,
            env!("MATHESIS_CATALOG_CONTROL_REVISION"),
        )
    }

    fn preserve_compiled(
        &mut self,
        api: &mut dyn Api,
        repo: &str,
        remote: &State,
        files: &mut BTreeMap<String, Vec<u8>>,
        compiled: &str,
    ) -> Result<bool> {
        let Some(current_bytes) = files.get(LOCK) else {
            return Ok(false);
        };
        let requested = pin(current_bytes)?;
        // Saved sealed stages keep their original admitted target, even when
        // recovery is executed by a newer binary. Do not rewrite or optimize it.
        if requested != compiled {
            return Ok(false);
        }
        let Some(entry) = remote.entries.get(LOCK) else {
            return Ok(false);
        };
        if entry["type"] != "blob" || entry["mode"] != "100644" {
            return Ok(false);
        }
        let bytes = api.blob(repo, entry)?;
        let Ok(previous) = pin(&bytes) else {
            return Ok(false);
        };
        let same = if previous == compiled {
            true
        } else {
            if self.compiled.is_none() {
                self.compiled = Some(Arc::new(read_identity(api, compiled)?));
            }
            let previous_source = if let Some(value) = self.old.get(&previous) {
                value.clone()
            } else {
                let value = Arc::new(read_identity(api, &previous)?);
                if self.old.len() == CACHE_OLD {
                    if let Some(oldest) = self.order.pop_front() {
                        self.old.remove(&oldest);
                    }
                }
                self.order.push_back(previous.clone());
                self.old.insert(previous, value.clone());
                value
            };
            self.compiled.as_deref() == Some(previous_source.as_ref())
        };
        if same {
            files.insert(LOCK.into(), bytes);
        }
        Ok(same)
    }
}

#[cfg(test)]
mod tests;
