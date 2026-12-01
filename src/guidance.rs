//! Operational guide maintenance, deliberately separate from manuscript versions.
use crate::{
    collection,
    common::*,
    content,
    github::{Api, State},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub const CONTRIBUTING: &[u8] = include_bytes!("../controls/guidance/CONTRIBUTING.md");
pub const SECTION: &str = include_str!("../controls/guidance/readme-section.md");
const LEGACY: &str = include_str!("../controls/guidance/legacy-readme-section.md");
const MARKER: &str = ".mathesis/generated.json";

fn prefix(data: &[u8]) -> &[u8] {
    collection::front_prefix(data).unwrap_or(data)
}
fn section_start(text: &str) -> Result<usize> {
    let positions: Vec<_> = [
        "\n## Contributions\n",
        "\n## Prove a result from this paper\n",
    ]
    .iter()
    .flat_map(|heading| text.match_indices(heading).map(|(i, _)| i))
    .collect();
    ensure(
        positions.len() == 1,
        "unknown or ambiguous catalog contribution section",
    )?;
    Ok(positions[0])
}

/// Current output must match the reviewed producer's exact operational bytes.
/// Scientific content in this projection is never copied into the root README.
pub fn checked_projection(projection: &Path) -> Result<()> {
    let contributing = fs::read(projection.join("CONTRIBUTING.md"))?;
    let readme = fs::read(projection.join("README.md"))?;
    let text = std::str::from_utf8(&readme)
        .map_err(|_| Error::Invalid("non-UTF8 projected README".into()))?;
    let marker = read(&projection.join(MARKER))?;
    ensure(
        contributing == CONTRIBUTING && &text[section_start(text)?..] == SECTION,
        "guidance differs from reviewed current SDK producer; admit producer output first",
    )?;
    for (name, data) in [
        ("README.md", readme.as_slice()),
        ("CONTRIBUTING.md", contributing.as_slice()),
    ] {
        ensure(
            marker["sha256"][name] == sha(data)
                && arr(&marker["generated_paths"]).contains(&json!(name)),
            "projected guide inventory differs",
        )?;
    }
    Ok(())
}

/// GET-only checked transition. The caller uses the ordinary Git transaction.
pub fn plan(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    projection: &Path,
) -> Result<BTreeMap<String, Vec<u8>>> {
    checked_projection(projection)?;
    let entry = remote
        .entries
        .get(MARKER)
        .ok_or_else(|| Error::Invalid("missing publisher guide ownership".into()))?;
    ensure(
        entry["mode"] == "100644" && entry["type"] == "blob",
        "invalid publisher ownership mode",
    )?;
    let mut marker: Value = serde_json::from_slice(&api.blob(repo, entry)?)?;
    let hashes = object(&marker["sha256"])?;
    let paths: BTreeSet<_> = arr(&marker["generated_paths"]).iter().map(s).collect();
    ensure(
        paths.len() == arr(&marker["generated_paths"]).len()
            && paths == hashes.keys().map(String::as_str).collect(),
        "publisher guide inventory differs",
    )?;
    ensure(
        paths.contains("README.md")
            && paths.contains("CONTRIBUTING.md")
            && paths.contains("paper.json"),
        "publisher guide ownership incomplete",
    )?;
    let mut owned = BTreeMap::new();
    for (name, hash) in hashes {
        safe_path(name)?;
        ensure(name != MARKER, "recursive publisher ownership")?;
        let entry = remote
            .entries
            .get(name)
            .ok_or_else(|| Error::Invalid(format!("owned input missing: {name}")))?;
        ensure(
            entry["type"] == "blob"
                && (entry["mode"] == "100644"
                    || (name != "README.md"
                        && name != "CONTRIBUTING.md"
                        && entry["mode"] == "100755")),
            format!("owned input mode differs: {name}"),
        )?;
        let data = api.blob(repo, entry)?;
        ensure(
            entry["sha"] == blob_sha(&data)
                && *hash
                    == sha(if name == "README.md" {
                        prefix(&data)
                    } else {
                        &data
                    }),
            format!("publisher-owned input edited: {repo}/{name}"),
        )?;
        owned.insert(name.clone(), data);
    }
    let paper: Value = serde_json::from_slice(&owned["paper.json"])?;
    let current = read(&projection.join("paper.json"))?;
    ensure(
        paper["work"]["work"] == current["work"]["work"]
            && current["work"]["repository_name"] == repo,
        "guidance work/repository differs",
    )?;
    if let Some(book) = remote.entries.get(".mathesis/book.json") {
        let book: Value = serde_json::from_slice(&api.blob(repo, book)?)?;
        ensure(
            book["work"] == paper["work"]["work"]
                && book["version"] == paper["work"]["current_version"],
            "owned book identity differs",
        )?;
    }
    let readme = &owned["README.md"];
    ensure(
        sha(&owned["CONTRIBUTING.md"])
            == "fafd66e63160b2a88f433af56d2af2b0f7bf6ed2fd417d46b54446ce07c627ff"
            || owned["CONTRIBUTING.md"] == CONTRIBUTING,
        "unknown owned CONTRIBUTING policy; owner reconciliation required",
    )?;
    let front = prefix(readme);
    let text =
        std::str::from_utf8(front).map_err(|_| Error::Invalid("non-UTF8 owned README".into()))?;
    let start = section_start(text)?;
    ensure(
        &text[start..] == LEGACY || &text[start..] == SECTION,
        "unknown owned contribution policy; owner reconciliation required",
    )?;
    let mut next_front = text.as_bytes()[..start].to_vec();
    next_front.extend_from_slice(SECTION.as_bytes());
    let mut next_readme = next_front.clone();
    next_readme.extend_from_slice(&readme[front.len()..]);
    let mut updates = BTreeMap::new();
    for (name, data, hash) in [
        ("README.md", next_readme, sha(&next_front)),
        ("CONTRIBUTING.md", CONTRIBUTING.to_vec(), sha(CONTRIBUTING)),
    ] {
        if owned[name] != data {
            marker["sha256"][name] = json!(hash);
            updates.insert(name.into(), data);
        }
    }
    if !updates.is_empty() {
        // Only the two verified, owned operational guide hashes advance.
        marker["snapshot_identity"] = json!(compact_digest(&marker["sha256"]));
        updates.insert(MARKER.into(), packed(&marker));
    }
    Ok(updates)
}

/// Produce a reviewable patch from a clean owner checkout without changing it.
/// Publication/commit remains with the existing owner, using the recorded base.
pub fn owner_plan(root: &Path, projection: Option<&Path>, output: &Path) -> Result<Value> {
    let root = root.canonicalize()?;
    ensure(
        !output.exists() && !output.starts_with(&root),
        "guidance output must be new and outside owner checkout",
    )?;
    let tree = content::tracked_tree(&root)?;
    let paper: Value = serde_json::from_slice(
        &tree
            .get("paper.json")
            .ok_or_else(|| Error::Invalid("missing paper".into()))?
            .0,
    )?;
    let repo = s(&paper["work"]["repository_name"]);
    // Owner maintenance consumes the already admitted producer output without
    // source acquisition, manuscript rendering or a paid authoring operation.
    let prepared = tempfile::tempdir()?;
    let projection = if let Some(projection) = projection {
        projection
    } else {
        let readme = format!("# Operational guidance reference\n{SECTION}");
        atomic(&prepared.path().join("README.md"), readme.as_bytes())?;
        atomic(&prepared.path().join("CONTRIBUTING.md"), CONTRIBUTING)?;
        write(&prepared.path().join("paper.json"), &paper)?;
        write(
            &prepared.path().join(MARKER),
            &json!({"generated_paths":["README.md","CONTRIBUTING.md"],"sha256":{"README.md":sha(readme.as_bytes()),"CONTRIBUTING.md":sha(CONTRIBUTING)}}),
        )?;
        prepared.path()
    };
    let base = cmd(&["git", "rev-parse", "HEAD"], Some(&root))?;
    let state = State {
        branch: String::new(),
        parent: base.clone(),
        tree: String::new(),
        entries: tree
            .iter()
            .map(|(n, (b, m))| {
                (
                    n.clone(),
                    json!({"path":n,"type":"blob","mode":m,"sha":blob_sha(b)}),
                )
            })
            .collect(),
    };
    struct Local<'a>(&'a content::Tree);
    impl Api for Local<'_> {
        fn call(&mut self, _: &str, _: &str, _: Option<&Value>, _: bool) -> Result<Option<Value>> {
            Err(Error::Invalid("owner plan cannot call remote".into()))
        }
        fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
            Ok(self.0[s(&entry["path"])].0.clone())
        }
    }
    let updates = plan(&mut Local(&tree), repo, &state, projection)?;
    let report = json!({"repository":repo,"base":base,"producer":serde_json::from_str::<Value>(include_str!("../controls/guidance/producer.json"))?,"changes":updates.iter().map(|(n,b)|(n.clone(),json!({"before_git_blob":state.entries[n]["sha"],"after_sha256":sha(b),"mode":"100644"}))).collect::<serde_json::Map<_,_>>()});
    for (name, bytes) in updates {
        atomic(&output.join("files").join(name), &bytes)?;
    }
    write(&output.join("plan.json"), &report)?;
    Ok(report)
}
