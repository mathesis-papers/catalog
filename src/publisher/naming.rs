//! Allocation policy only. Existing mappings, aliases and relocation own address
//! continuity; this module neither renames repositories nor changes identities.
use crate::common::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub(super) const EVIDENCE: &str = "repository_naming_evidence";

/// An unavailable new DOI delays that work alone. Existing mappings retain their
/// identity and other eligible papers continue through the ordinary factory.
pub fn split_doi_publications(
    mapping: &Value,
    requested: &[String],
    selected: &BTreeMap<String, Value>,
) -> Result<(Vec<String>, Vec<Value>)> {
    object(mapping)?;
    let mut admitted = Vec::new();
    let mut deferred = Vec::new();
    for work in requested {
        let row = selected
            .get(work)
            .ok_or_else(|| Error::Invalid("publication selection lost a source work".into()))?;
        if !mapping[work].is_null() {
            admitted.push(work.clone());
            continue;
        }
        match doi_title(work,row) {
            Ok(_)=>admitted.push(work.clone()),
            Err(error)=>deferred.push(json!({"work":work,"version":row["current_version"],"status":"awaiting_verified_doi","responsibility":if s(&row["record"]).starts_with("WP-") && row["record"]==row["work"] {"mathesis_accepted_archive"} else {"upstream_publication"},"reason":error.to_string(),"evidence":row[EVIDENCE]})),
        }
    }
    Ok((admitted, deferred))
}

pub(super) fn doi_title(work: &str, row: &Value) -> Result<String> {
    let evidence = &row[EVIDENCE];
    let gap = format!("{work}: doi-title-v1 requires an exact-version verified Zenodo concept identity; retain an existing mapping or resolve the upstream DOI gap");
    ensure(
        evidence["schema"] == "mathesis.paper-doi-discovery.v1"
            && evidence["status"] == "verified"
            && evidence["work"] == work
            && evidence["title"] == row["title"]
            && evidence["version"] == row["current_version"]
            && row["current_version"].as_u64().is_some_and(|n| n > 0)
            && evidence["catalog_doi"] == row["doi"],
        &gap,
    )?;
    let pattern = regex::Regex::new(r"^10\.5281/zenodo\.([1-9][0-9]*)$").unwrap();
    let concept = s(&evidence["concept_doi"]);
    let captures = pattern
        .captures(concept)
        .ok_or_else(|| Error::Invalid(gap.clone()))?;
    ensure(
        pattern.is_match(s(&evidence["version_doi"]))
            && evidence["version_doi"] != evidence["concept_doi"]
            && (row["concept_doi"].is_null() || row["concept_doi"] == concept),
        &gap,
    )?;
    for kind in ["pdf", "source"] {
        ensure(
            matches(r"^[a-f0-9]{64}$", s(&row[kind]["sha256"]))
                && row[kind]["bytes"].as_u64().is_some_and(|n| n > 0)
                && evidence["files"][kind]["sha256"] == row[kind]["sha256"]
                && evidence["files"][kind]["bytes"] == row[kind]["bytes"],
            &gap,
        )?;
    }
    let title = row["title"]
        .as_str()
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| Error::Invalid(format!("{work}: missing repository title")))?;
    // GitHub's existing ASCII name contract: retain Latin letters/digits,
    // decompose accents, and separate punctuation/other scripts with hyphens.
    let mut words = String::new();
    for c in title.nfkd().filter(|c| !is_combining_mark(*c)) {
        if c.is_ascii_alphanumeric() {
            words.push(c.to_ascii_lowercase());
        } else if !words.is_empty() && !words.ends_with('-') {
            words.push('-');
        }
    }
    let prefix = format!("10.5281-zenodo.{}-", &captures[1]);
    ensure(prefix.len() < 100, "Zenodo repository prefix too long")?;
    let budget = 100 - prefix.len();
    let words = words.trim_end_matches('-');
    let title = if words.len() > budget {
        let cut = words[..budget]
            .rfind('-')
            .filter(|n| *n > 0)
            .unwrap_or(budget);
        &words[..cut]
    } else {
        words
    };
    ensure(
        !title.is_empty(),
        format!("{work}: title has no supported readable repository words; retain its mapping pending an admitted Latin title"),
    )?;
    Ok(format!("{prefix}{title}"))
}
