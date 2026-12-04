//! Initial paper-owned proof infrastructure. The publisher installs it only
//! for a new mapping; subsequent collection refreshes never own this namespace.
use crate::{
    common::*,
    github::{Api, State, ORG},
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path};

pub const MARKER: &str = ".mathesis/paper-harness-bootstrap.json";
const SCHEMA: &str = "mathesis.paper-harness-bootstrap.v1";
pub(crate) mod actions_policy;
pub(crate) mod protection;
pub use protection::MARKER as PROTECTION_MARKER;
const PATHS: [&str; 10] = [
    ".github/workflows/paper-proof.yml",
    ".github/workflows/paper-publish.yml",
    "lean/.gitignore",
    "lean/README.md",
    "lean/PROPOSITION.md",
    "lean/PROOF_SUBMISSION.md",
    "lean/environment/lean-toolchain",
    "lean/environment/lakefile.toml",
    "lean/environment/lake-manifest.json",
    "lean/targets.json",
];

pub struct Bootstrap {
    record: Value,
    bundle: BTreeMap<String, Vec<u8>>,
}

fn file_digest(path: &Path) -> Result<String> {
    ensure(
        fs::symlink_metadata(path)?.is_file(),
        "manuscript asset must be an ordinary file",
    )?;
    let mut input = fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let length = input.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hash.update(&buffer[..length]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(crate) fn foundation(repository: &str, revision: &str) -> Result<BTreeMap<String, Vec<u8>>> {
    full_sha(revision)?;
    ensure(
        repository
            .strip_prefix(&format!("{ORG}/"))
            .is_some_and(|repo| matches(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$", repo)),
        "invalid new paper repository identity",
    )?;
    let output = tempfile::tempdir()?;
    let destination = output.path().join("paper");
    let binary = crate::paper_targets::harness()?;
    run(
        &[
            binary.to_string_lossy().into_owned(),
            "paper-init".into(),
            destination.to_string_lossy().into_owned(),
            repository.into(),
            "main".into(),
            revision.into(),
            "mathlib".into(),
        ],
        None,
    )?;
    let bundle = files(&destination, &[])?;
    ensure(
        bundle.len() == PATHS.len()
            && PATHS.iter().all(|path| {
                bundle.contains_key(*path)
                    && mode(&destination.join(path)).is_ok_and(|m| m == "100644")
            }),
        "native paper installer produced an unsupported initial bundle",
    )?;
    let registry: Value = serde_json::from_slice(&bundle["lean/targets.json"])?;
    preparation("paper-registry", json!({"registry":registry}))?;
    ensure(
        registry["repository"] == repository
            && registry["branch"] == "main"
            && registry["harness_revision"] == revision
            && registry["primary"].is_null()
            && registry["auto_merge"] == false
            && registry["targets"]
                .as_object()
                .is_some_and(|m| m.is_empty())
            && registry["environment"]["libraries"]
                .as_array()
                .is_none_or(|libraries| libraries.is_empty()),
        "new paper harness must be an empty pinned Mathlib registry",
    )?;
    Ok(bundle)
}

fn manuscript(root: &Path, work: &str, repository: &str) -> Result<Value> {
    let paper = read(&root.join("paper.json"))?;
    ensure(
        paper["work"]["work"] == work
            && format!("{ORG}/{}", s(&paper["work"]["repository_name"])) == repository
            && paper["work"]["publication"] == "public"
            && paper["work"]["license"] == "CC-BY-4.0"
            && paper["work"]["current_version"]
                .as_u64()
                .is_some_and(|version| version > 0),
        "new paper harness differs from the public manuscript identity",
    )?;
    let mut hashes = json!({});
    for kind in ["pdf", "source"] {
        let file = &paper["files"][kind];
        if file.is_null() && kind == "source" {
            continue;
        }
        let path = file["original_path"]
            .as_str()
            .or_else(|| file["path"].as_str())
            .ok_or_else(|| Error::Invalid(format!("new paper lacks {kind} file identity")))?;
        ensure(
            matches(r"^[a-f0-9]{64}$", s(&file["sha256"]))
                && file_digest(&confined(root, path)?)? == file["sha256"],
            format!("new paper {kind} bytes differ from the frozen manuscript"),
        )?;
        hashes[kind] = file["sha256"].clone();
    }
    Ok(
        json!({"work":work,"repository":repository,"version":paper["work"]["current_version"],"sha256":hashes}),
    )
}

impl Bootstrap {
    fn at(root: &Path, work: &str, repository: &str, revision: &str) -> Result<Self> {
        Self::for_manuscript(manuscript(root, work, repository)?, repository, revision)
    }

    fn for_manuscript(manuscript: Value, repository: &str, revision: &str) -> Result<Self> {
        let bundle = foundation(repository, revision)?;
        let record = json!({"schema":SCHEMA,"manuscript":manuscript,
            "harness_revision":revision,"profile":"mathlib","initial_files":bundle.iter().map(|(path,bytes)|(path.clone(),json!({"sha256":sha(bytes),"mode":"100644"}))).collect::<serde_json::Map<String,Value>>()});
        Ok(Self { record, bundle })
    }

    fn validate_installed(&self, root: &Path) -> Result<()> {
        ensure(
            read(&confined(root, MARKER)?)? == self.record && mode(&root.join(MARKER))? == "100644",
            "new paper harness bootstrap receipt changed",
        )?;
        for (path, bytes) in &self.bundle {
            let file = confined(root, path)?;
            ensure(
                fs::read(&file)? == *bytes && mode(&file)? == "100644",
                format!("new paper harness differs from the pinned native installer: {path}"),
            )?;
        }
        Ok(())
    }

    fn install(&self, root: &Path) -> Result<()> {
        // Inspect every collision before installing any part of the overlay.
        for (path, bytes) in self
            .bundle
            .iter()
            .map(|(p, b)| (p.as_str(), b.clone()))
            .chain(std::iter::once((MARKER, packed(&self.record))))
        {
            let file = confined(root, path)?;
            if let Ok(metadata) = fs::symlink_metadata(&file) {
                ensure(
                    metadata.is_file()
                        && fs::read(&file)? == bytes
                        && mode(&file)? == "100644",
                    format!("preserving existing paper harness path; explicit owner maintenance required: {path}"),
                )?;
            }
        }
        for (path, bytes) in &self.bundle {
            atomic(&confined(root, path)?, bytes)?;
        }
        write(&confined(root, MARKER)?, &self.record)?;
        self.validate_installed(root)
    }

    /// Only a receipt from the exact original bootstrap permits completion of
    /// a lost catalog-mapping checkpoint. Paper-owned contributions survive.
    pub fn preserve_remote(
        &self,
        api: &mut dyn Api,
        repo: &str,
        remote: &State,
        info: &Value,
        created: bool,
    ) -> Result<bool> {
        if let Some(marker) = remote.entries.get(MARKER) {
            ensure(
                marker["type"] == "blob"
                    && marker["mode"] == "100644"
                    && api.blob(repo, marker)? == packed(&self.record)
                    && remote.entries.contains_key("paper.json"),
                "existing paper has a different initial harness receipt; retain owner files",
            )?;
            for (path, bytes) in &self.bundle {
                let entry = remote.entries.get(path).ok_or_else(|| {
                    Error::Conflict(format!("initial paper harness path disappeared: {path}"))
                })?;
                ensure(
                    entry["type"] == "blob" && entry["mode"] == "100644",
                    "initial paper harness file mode changed",
                )?;
                let actual = api.blob(repo, entry)?;
                if path == "lean/targets.json" {
                    let registry: Value = serde_json::from_slice(&actual)?;
                    let initial: Value = serde_json::from_slice(bytes)?;
                    preparation("paper-registry", json!({"registry":registry}))?;
                    ensure(
                        ["schema", "repository", "branch", "harness_revision", "environment"]
                            .iter()
                            .all(|key| registry[key] == initial[key]),
                        "paper registry changed its bootstrap identity or environment; owner maintenance required",
                    )?;
                } else if path.starts_with(".github/") || path.starts_with("lean/environment/") {
                    ensure(
                        actual == *bytes,
                        "paper harness policy or environment changed; owner maintenance required",
                    )?;
                }
            }
            return Ok(true);
        }
        ensure(
            !remote.entries.contains_key("paper.json")
                && !remote.entries.contains_key(".mathesis/book.json")
                && !remote.entries.contains_key("lean/targets.json")
                && (created
                    || crate::github::routing::same_navigation(
                        s(&info["template_repository"]["full_name"]),
                        &format!("{ORG}/paper-template"),
                    )),
            "new mapping cannot initialize an existing paper; use explicit owner maintenance",
        )?;
        ensure(
            remote.entries.keys().all(|path| {
                !path.starts_with("lean/") || self.bundle.contains_key(path)
            }),
            "existing template contains independently owned Lean files; retain them for owner maintenance",
        )?;
        for (path, bytes) in &self.bundle {
            if let Some(entry) = remote.entries.get(path) {
                ensure(
                    entry["type"] == "blob"
                        && entry["mode"] == "100644"
                        && api.blob(repo, entry)? == *bytes,
                    format!("existing template harness path conflicts: {path}"),
                )?;
            }
        }
        Ok(false)
    }

    pub fn omit_owned(&self, local: &mut BTreeMap<String, Vec<u8>>) {
        for path in self.bundle.keys().map(String::as_str).chain([MARKER]) {
            local.remove(path);
        }
    }
}

/// Called by the ordinary publisher before sealing. A new empty registry is
/// infrastructure only; no statement, elaboration receipt or credit is made.
pub fn stage_new(stage: &Path, plan: &Value) -> Result<()> {
    for work in arr(&plan["new_works"]) {
        let work = s(work);
        ensure(
            plan["original_mapping"][work].is_null(),
            "paper harness bootstrap is only for a new mapping",
        )?;
        let repo = s(&plan["mapping"][work]);
        let root = confined(&stage.join("papers"), repo)?;
        Bootstrap::at(
            &root,
            work,
            &format!("{ORG}/{repo}"),
            s(&plan["config"]["mathesis_commit"]),
        )?
        .install(&root)?;
    }
    Ok(())
}

/// Rebuild the native initial bundle and check it before repository mutation.
pub fn checked_new(stage: &Path, plan: &Value) -> Result<BTreeMap<String, Bootstrap>> {
    let mut bootstraps = BTreeMap::new();
    for work in arr(&plan["new_works"]) {
        let work = s(work);
        ensure(
            plan["original_mapping"][work].is_null(),
            "new paper bootstrap cannot be applied to an existing mapping",
        )?;
        let repo = s(&plan["mapping"][work]);
        let root = confined(&stage.join("papers"), repo)?;
        let bootstrap = Bootstrap::at(
            &root,
            work,
            &format!("{ORG}/{repo}"),
            s(&plan["config"]["mathesis_commit"]),
        )?;
        bootstrap.validate_installed(&root)?;
        ensure(
            bootstraps.insert(work.into(), bootstrap).is_none(),
            "duplicate new paper bootstrap",
        )?;
    }
    Ok(bootstraps)
}

#[cfg(test)]
mod tests;
