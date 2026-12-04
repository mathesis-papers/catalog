//! Register Catalog-owned edition snapshots using the admitted host contract.
use crate::{
    common::*,
    github::{Api, State},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const CONFIG: &str = ".chrono-harness/config.json";
const HISTORY: &str = ".mathesis/collection-history.json";
const MAX_REGISTRY: usize = 8 * 1024 * 1024;

fn registry_path(bytes: &[u8]) -> Result<String> {
    let config: Value = serde_json::from_slice(bytes)?;
    let path = s(&config["registries"]["filemap"]);
    safe_path(path)?;
    Ok(path.into())
}

fn admitted_path(template: &Path) -> Result<Option<String>> {
    let config = confined(template, CONFIG)?;
    if !config.exists() {
        return Ok(None);
    }
    registry_path(&read_cap(&config, MAX_REGISTRY)?).map(Some)
}

fn publication_path(path: &str) -> bool {
    matches(
        r"^versions/v[1-9][0-9]*/publication/(paper\.json|paper\.pdf|source\.archive)$",
        path,
    )
}

fn register(registry: &[u8], snapshot: &BTreeMap<String, Vec<u8>>) -> Result<Option<Vec<u8>>> {
    let history: Value = serde_json::from_slice(
        snapshot
            .get(HISTORY)
            .ok_or_else(|| Error::Invalid("missing checked publication history".into()))?,
    )?;
    let mut paths: BTreeSet<_> = object(&history["sha256"])?
        .keys()
        .filter(|p| publication_path(p))
        .cloned()
        .collect();
    paths.insert(HISTORY.into());
    paths.extend(
        snapshot
            .keys()
            .filter(|path| crate::source_reading::managed_path(path))
            .cloned(),
    );
    paths.extend(
        snapshot
            .keys()
            .filter(|p| p.strip_prefix("site/").is_some_and(publication_path))
            .cloned(),
    );
    if snapshot.contains_key(crate::collection::MARKER) {
        paths.insert(crate::collection::MARKER.into());
    }
    register_paths(registry, paths)
}

fn register_paths(registry: &[u8], paths: BTreeSet<String>) -> Result<Option<Vec<u8>>> {
    ensure(
        registry.len() <= MAX_REGISTRY,
        "publication FILEMAP exceeds size limit",
    )?;
    let mut value: Value = serde_json::from_slice(registry)?;
    ensure(
        value["schema_version"] == 2,
        "unsupported publication FILEMAP",
    )?;
    let plans = object(&value["execution_plans"])?.clone();
    let rows = value["files"]
        .as_array_mut()
        .ok_or_else(|| Error::Invalid("publication FILEMAP requires rows".into()))?;
    let mut existing = BTreeSet::new();
    for row in rows.iter() {
        let path = s(&row["path"]);
        safe_path(path)?;
        ensure(
            existing.insert(path.to_owned()),
            "duplicate publication FILEMAP path",
        )?;
    }
    let site = rows
        .iter()
        .find(|row| row["path"] == "site.toml")
        .ok_or_else(|| Error::Invalid("publication FILEMAP omits site.toml".into()))?;
    let owner = s(&site["owner"]).to_owned();
    ensure(!owner.is_empty(), "publication FILEMAP lacks owner")?;
    let checks: Vec<_> = arr(&site["edges"])
        .iter()
        .filter(|edge| edge["kind"] == "test-execution")
        .cloned()
        .collect();
    ensure(
        !checks.is_empty() && checks.iter().all(|edge| plans.contains_key(s(&edge["to"]))),
        "publication FILEMAP lacks registered checks",
    )?;

    let before = rows.len();
    for path in paths {
        if existing.insert(path.clone()) {
            rows.push(json!({"path":path,"owner":owner,"surface":"product","cost":"unmeasured","edges":checks,"verification":{"role":"data","roots":[]}}));
        }
    }
    if rows.len() == before {
        return Ok(None);
    }
    rows.sort_by(|a, b| s(&a["path"]).cmp(s(&b["path"])));
    let bytes = packed(&value);
    ensure(
        bytes.len() <= MAX_REGISTRY,
        "publication FILEMAP exceeds size limit",
    )?;
    Ok(Some(bytes))
}

/// Enrollment registers only the already checked native installer paths in a
/// host's published ownership registry, when that registered host exists.
pub(crate) fn engineering(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    config: &Value,
    files: &BTreeMap<String, Vec<u8>>,
    public: &dyn crate::doi::Fetch,
) -> Result<Option<(String, Vec<u8>)>> {
    let Some(entry) = remote.entries.get(CONFIG) else {
        return Ok(None);
    };
    let revision = s(&config["template_commit"]);
    full_sha(revision)?;
    let address = format!(
        "https://raw.githubusercontent.com/the-omega-institute/mathesis-paper-template/{revision}/{CONFIG}"
    );
    let bytes = public.fetch(&address, MAX_REGISTRY)?;
    let path = registry_path(&bytes)?;
    let current = api.blob(repo, entry)?;
    ensure(
        entry["type"] == "blob"
            && entry["mode"] == "100644"
            && blob_sha(&current) == entry["sha"]
            && registry_path(&current)? == path,
        "host registration address differs from admitted template",
    )?;
    let entry = remote
        .entries
        .get(&path)
        .ok_or_else(|| Error::Invalid("host FILEMAP missing".into()))?;
    ensure(
        entry["type"] == "blob" && entry["mode"] == "100644",
        "invalid host FILEMAP mode",
    )?;
    let old = api.blob(repo, entry)?;
    ensure(blob_sha(&old) == entry["sha"], "host FILEMAP blob differs")?;
    let value: Value = serde_json::from_slice(&old)?;
    ensure(
        arr(&value["files"])
            .iter()
            .all(|row| !files.contains_key(s(&row["path"]))),
        "existing registered Lean paths require explicit owner maintenance",
    )?;
    Ok(register_paths(&old, files.keys().cloned().collect())?.map(|bytes| (path, bytes)))
}

pub(super) fn initial(
    template: &Path,
    files: &mut BTreeMap<String, Vec<u8>>,
    snapshot: &BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let Some(path) = admitted_path(template)? else {
        return Ok(());
    };
    let config = files.get(CONFIG).ok_or_else(|| {
        Error::Invalid("staged publication has no host registration config".into())
    })?;
    ensure(
        registry_path(config)? == path,
        "staged publication FILEMAP address differs from template",
    )?;
    let registry = files
        .get(&path)
        .ok_or_else(|| Error::Invalid("staged publication omits configured FILEMAP".into()))?;
    if let Some(bytes) = register(registry, snapshot)? {
        files.insert(path, bytes);
    }
    Ok(())
}

pub(super) fn update(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    template: &Path,
    snapshot: &BTreeMap<String, Vec<u8>>,
) -> Result<Option<(String, Vec<u8>)>> {
    let Some(path) = admitted_path(template)? else {
        return Ok(None);
    };
    let Some(config) = remote.entries.get(CONFIG) else {
        return Ok(None);
    };
    let read = |api: &mut dyn Api, entry: &Value| -> Result<Vec<u8>> {
        ensure(
            entry["type"] == "blob" && entry["mode"] == "100644",
            "invalid host registration file mode",
        )?;
        let bytes = api.blob(repo, entry)?;
        ensure(
            bytes.len() <= MAX_REGISTRY && entry["sha"] == blob_sha(&bytes),
            "host registration blob differs",
        )?;
        Ok(bytes)
    };
    ensure(
        registry_path(&read(api, config)?)? == path,
        "host FILEMAP address differs from admitted template",
    )?;
    let entry = remote
        .entries
        .get(&path)
        .ok_or_else(|| Error::Invalid("host omits configured FILEMAP".into()))?;
    Ok(register(&read(api, entry)?, snapshot)?.map(|bytes| (path, bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTRY: &str = ".chrono-harness/FILEMAP.json";

    fn original() -> Value {
        json!({"schema_version":2,"require_new_file_classification":true,"execution_plans":{"test:tbook":{"custom":true}},"files":[
            {"path":"site.toml","owner":"publication","edges":[{"kind":"test-execution","to":"test:tbook"}]},
            {"path":"versions/v1/publication/paper.pdf","owner":"custom","edges":[],"verification":{"role":"data","roots":[]}}
        ]})
    }

    fn snapshot() -> BTreeMap<String, Vec<u8>> {
        let paths = [
            "versions/v1/publication/paper.pdf",
            "versions/v2/publication/paper.pdf",
            "versions/v2/publication/paper.json",
            "versions/v2/publication/source.archive",
            "versions/v1/manuscript/research.lean",
        ];
        let mut files: BTreeMap<_, _> = paths
            .into_iter()
            .map(|path| (path.to_owned(), path.as_bytes().to_vec()))
            .collect();
        files.insert(HISTORY.into(), packed(&json!({"sha256": files.iter().map(|(path, bytes)| (path.clone(), json!(sha(bytes)))).collect::<serde_json::Map<String, Value>>()})));
        files
    }

    fn config() -> Vec<u8> {
        packed(&json!({"registries":{"filemap":REGISTRY}}))
    }

    #[test]
    fn register_checked_history_preserves_existing_rows_and_checks() {
        let original = original();
        let files = snapshot();
        let result = register(&packed(&original), &files).unwrap().unwrap();
        let parsed: Value = serde_json::from_slice(&result).unwrap();
        assert_eq!(parsed["execution_plans"], original["execution_plans"]);
        for row in arr(&original["files"]) {
            assert!(arr(&parsed["files"]).contains(row));
        }
        assert_eq!(arr(&parsed["files"]).len(), 6);
        let added = arr(&parsed["files"])
            .iter()
            .find(|row| row["path"] == "versions/v2/publication/paper.pdf")
            .unwrap();
        assert_eq!(added["edges"], original["files"][0]["edges"]);
        assert!(!arr(&parsed["files"])
            .iter()
            .any(|row| row["path"] == "versions/v1/manuscript/research.lean"));
        assert!(register(&result, &files).unwrap().is_none());
        let mut duplicate = original.clone();
        duplicate["files"]
            .as_array_mut()
            .unwrap()
            .push(original["files"][0].clone());
        assert!(register(&packed(&duplicate), &files).is_err());
    }

    struct ReadOnly(BTreeMap<String, Vec<u8>>);
    impl Api for ReadOnly {
        fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
            panic!("registration must only read pinned Git blobs")
        }
        fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
            Ok(self.0[s(&entry["sha"])].clone())
        }
    }

    #[test]
    fn engineering_reads_registered_host_config_from_public_template_pin() {
        struct Public;
        impl crate::doi::Fetch for Public {
            fn fetch(&self, url: &str, _: usize) -> Result<Vec<u8>> {
                assert_eq!(url, format!(
                    "https://raw.githubusercontent.com/the-omega-institute/mathesis-paper-template/{}/{CONFIG}",
                    "a".repeat(40)
                ));
                Ok(config())
            }
        }
        let original = original();
        let files = BTreeMap::from([
            (CONFIG.to_owned(), config()),
            (REGISTRY.to_owned(), packed(&original)),
        ]);
        let remote = State {
            branch: "main".into(),
            parent: "b".repeat(40),
            tree: "c".repeat(40),
            entries: files
                .iter()
                .map(|(path, bytes)| {
                    (
                        path.clone(),
                        json!({"type":"blob","mode":"100644","sha":blob_sha(bytes)}),
                    )
                })
                .collect(),
        };
        let mut api = ReadOnly(
            files
                .values()
                .map(|bytes| (blob_sha(bytes), bytes.clone()))
                .collect(),
        );
        let native = BTreeMap::from([
            ("lean/targets.json".into(), b"exact registry".to_vec()),
            (
                ".github/workflows/paper-proof.yml".into(),
                b"exact workflow".to_vec(),
            ),
        ]);
        let (path, bytes) = engineering(
            &mut api,
            "paper",
            &remote,
            &json!({"template_commit":"a".repeat(40)}),
            &native,
            &Public,
        )
        .unwrap()
        .unwrap();
        assert_eq!(path, REGISTRY);
        let result: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(result["execution_plans"], original["execution_plans"]);
        for row in arr(&original["files"]) {
            assert!(arr(&result["files"]).contains(row));
        }
        for path in native.keys() {
            let added = arr(&result["files"])
                .iter()
                .find(|entry| entry["path"] == path.as_str())
                .unwrap();
            assert_eq!(added["edges"], original["files"][0]["edges"]);
        }
        assert_eq!(
            arr(&result["files"]).len(),
            arr(&original["files"]).len() + native.len()
        );
    }

    #[test]
    fn same_checked_snapshot_uses_initial_or_remote_host_registry_but_old_pin_is_inert() {
        let template = tempfile::tempdir().unwrap();
        let original: BTreeMap<String, Vec<u8>> = BTreeMap::from([
            (CONFIG.into(), config()),
            (REGISTRY.into(), packed(&original())),
        ]);
        let files = snapshot();
        let remote = State {
            branch: "main".into(),
            parent: "a".repeat(40),
            tree: "b".repeat(40),
            entries: original
                .iter()
                .map(|(path, bytes)| {
                    (
                        path.clone(),
                        json!({"type":"blob","mode":"100644","sha":blob_sha(bytes)}),
                    )
                })
                .collect(),
        };
        let mut api = ReadOnly(
            original
                .values()
                .map(|bytes| (blob_sha(bytes), bytes.clone()))
                .collect(),
        );
        let mut local = original.clone();
        initial(template.path(), &mut local, &files).unwrap();
        assert_eq!(local, original);
        assert!(update(&mut api, "paper", &remote, template.path(), &files)
            .unwrap()
            .is_none());
        atomic(&template.path().join(CONFIG), &config()).unwrap();
        initial(template.path(), &mut local, &files).unwrap();
        let (path, bytes) = update(&mut api, "paper", &remote, template.path(), &files)
            .unwrap()
            .unwrap();
        assert_eq!(path, REGISTRY);
        assert_eq!(local[REGISTRY], bytes);
        assert_eq!(local[CONFIG], original[CONFIG]);
    }
}
