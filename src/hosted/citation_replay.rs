//! Read-only replay of the first ordinary versioned archive after a saved book.
//! This supplies a baseline to the unchanged publisher and full-tree validator.
use super::*;

const HISTORY: &str = ".mathesis/collection-history.json";

pub(super) fn baseline(
    original: &content::Tree,
    projection: &Path,
) -> Result<Option<content::Tree>> {
    let (metadata, citation) = crate::publisher::citation_publication_metadata(projection)?;
    let Some(citation) = citation else {
        return Ok(None);
    };
    let (history_bytes, history_mode) = original
        .get(HISTORY)
        .ok_or_else(|| Error::Invalid("saved citation history is missing".into()))?;
    let binding = &citation["immutable_publication"];
    if binding["history_sha256"] == sha(history_bytes) {
        return Ok(None);
    }
    let mut history: Value = serde_json::from_slice(history_bytes)?;
    ensure(
        history_mode == "100644"
            && history["schema"] == "mathesis.collection-history.v1"
            && history["work"] == citation["work"]
            && history["sha256"].is_object(),
        "saved citation history identity differs",
    )?;
    let version = citation["version"]
        .as_u64()
        .filter(|version| *version > 0)
        .ok_or_else(|| Error::Invalid("saved citation version is missing".into()))?;
    let mut replay = original.clone();
    for (name, bytes) in [
        ("paper.json", metadata),
        ("paper.pdf", fs::read(projection.join("paper.pdf"))?),
        (
            "source.archive",
            fs::read(projection.join("source.archive"))?,
        ),
    ] {
        let path = format!("versions/v{version}/publication/{name}");
        ensure(
            !original.contains_key(&path) && history["sha256"][&path].is_null(),
            "saved citation replay requires an entirely absent three-file archive",
        )?;
        history["sha256"][&path] = json!(sha(&bytes));
        replay.insert(path, (bytes, "100644".into()));
    }
    let expected_history = packed(&history);
    ensure(
        binding["history_sha256"] == sha(&expected_history),
        "saved citation history is not the sealed three-file archive extension",
    )?;
    replay.insert(HISTORY.into(), (expected_history, history_mode.clone()));
    Ok(Some(replay))
}

#[cfg(test)]
mod tests;
