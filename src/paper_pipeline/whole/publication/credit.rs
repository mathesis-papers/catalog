//! Apply source-cited credit corrections reviewed in the Catalog repository.
use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Correction {
    identity: String,
    work: String,
    version: u64,
    archive_sha256: String,
    member_path: String,
    member_revision: String,
    member_sha256: String,
    proposal_sha256: String,
    audit_sha256: String,
    original_credit_sha256: String,
    corrected_credit_sha256: String,
    source_citation: String,
    original_clause: String,
    corrected_clause: String,
}

pub(super) fn load() -> Result<BTreeMap<String, Correction>> {
    parse(include_str!("credit-corrections.json"))
}

fn parse(data: &str) -> Result<BTreeMap<String, Correction>> {
    let entries: Vec<Correction> = serde_json::from_str(data)?;
    let mut corrections = BTreeMap::new();
    for entry in entries {
        ensure(
            corrections.insert(entry.identity.clone(), entry).is_none(),
            "duplicate prepared target credit correction",
        )?;
    }
    Ok(corrections)
}

impl Correction {
    pub(super) fn apply(&self, row: &mut Value) -> Result<()> {
        ensure(
            row["status"] == "prepared"
                && row["identity"] == self.identity
                && row["work"] == self.work
                && row["version"] == self.version
                && row["archive_sha256"] == self.archive_sha256
                && row["source"]["path"] == self.member_path
                && row["source"]["revision"] == self.member_revision
                && row["source"]["sha256"] == self.member_sha256
                && row["provenance"]["proposal_sha256"] == self.proposal_sha256
                && row["provenance"]["audit_sha256"] == self.audit_sha256,
            "prepared target credit correction differs from its reviewed source and evidence",
        )?;
        let source_url = s(&row["source"]["url"]);
        ensure(
            !source_url.is_empty()
                && self
                    .source_citation
                    .strip_prefix(source_url)
                    .is_some_and(|anchor| matches(r"^#L[1-9][0-9]*-L[1-9][0-9]*$", anchor)),
            "prepared target credit correction must cite the immutable manuscript member",
        )?;
        let original = s(&row["target"]["reading"]["zh"]["credit"]);
        ensure(
            public_text(&self.original_clause, 2_000)
                && public_text(&self.corrected_clause, 2_000)
                && self.original_clause != self.corrected_clause
                && sha(original.as_bytes()) == self.original_credit_sha256
                && original.matches(self.original_clause.as_str()).count() == 1,
            "prepared target credit correction differs from its original Chinese reading",
        )?;
        let corrected = original.replacen(self.original_clause.as_str(), &self.corrected_clause, 1);
        ensure(
            public_text(&corrected, 20_000)
                && sha(corrected.as_bytes()) == self.corrected_credit_sha256,
            "prepared target credit correction differs from the reviewed replacement",
        )?;
        row["target"]["reading"]["zh"]["credit"] = json!(corrected);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shevelev() -> Value {
        serde_json::from_str(include_str!(
            "../../../../tests/fixtures/whole-paper/shevelev-credit-row.json"
        ))
        .unwrap()
    }

    #[test]
    fn corrects_only_the_original_shevelev_zh_credit() {
        let original = shevelev();
        let corrections = load().unwrap();
        let correction = &corrections[s(&original["identity"])];
        let mut row = original.clone();
        correction.apply(&mut row).unwrap();
        let corrected = row["target"]["reading"]["zh"]["credit"].as_str().unwrap();
        assert!(corrected.contains("这里采用 Shevelev（2012）文中的定义 1 和 3。"));
        assert!(corrected.contains("Sondow（2009）也使用了对所有实数自变量成立的永久阈值表述。"));
        assert_ne!(
            row["target"]["reading"]["zh"]["credit"],
            original["target"]["reading"]["zh"]["credit"]
        );
        row["target"]["reading"]["zh"]["credit"] =
            original["target"]["reading"]["zh"]["credit"].clone();
        assert_eq!(row, original);
    }

    #[test]
    fn rejects_duplicate_and_mismatched_credit_corrections() {
        let original = shevelev();
        let corrections = load().unwrap();
        let correction = &corrections[s(&original["identity"])];
        for path in [
            "/identity",
            "/work",
            "/version",
            "/archive_sha256",
            "/source/path",
            "/source/revision",
            "/source/sha256",
            "/source/url",
            "/provenance/proposal_sha256",
            "/provenance/audit_sha256",
            "/target/reading/zh/credit",
        ] {
            let mut changed = original.clone();
            *changed.pointer_mut(path).unwrap() = json!("different");
            let before = changed.clone();
            assert!(correction.apply(&mut changed).is_err(), "{path}");
            assert_eq!(changed, before, "{path}");
        }
        let entries: Vec<Value> =
            serde_json::from_str(include_str!("credit-corrections.json")).unwrap();
        assert!(parse(&json!([entries[0], entries[0]]).to_string()).is_err());
    }
}
