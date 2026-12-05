//! Directly prepared bank entries (`prepared-batch/<work>.json`) projected
//! into the same public prepared rows as ledger-prepared children.
//!
//! A bank file is reviewed repository content: the producer, auditor and
//! reading digests it carries are its provenance. Nothing in it is trusted for
//! the source binding: the archive, the pinned source member and every quoted
//! byte span are re-read and re-hashed here, and the statement check comes only
//! from the independent `prepared-checks/` record of the Lean check lane.
use super::*;
use std::path::Path;

pub const DIR: &str = "prepared-batch";
pub const SCHEMA: &str = "mathesis.direct-prepared-batch.v1";
const MAX_SOURCE: usize = 4 * 1024 * 1024;

/// Every bank file under `root/prepared-batch`, sorted by name.
pub fn load(root: &Path) -> Result<Vec<Value>> {
    let dir = root.join(DIR);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut names: Vec<_> = fs::read_dir(&dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<_>>()?;
    names.sort();
    let mut banks = Vec::new();
    for path in names {
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let bank = read(&path)?;
        ensure(
            bank["schema"] == SCHEMA
                && path.file_stem().and_then(|s| s.to_str()) == Some(s(&bank["work"])),
            "prepared bank file differs from its schema or work",
        )?;
        banks.push(bank);
    }
    Ok(banks)
}

/// Statements of every bank entry, for the independent Lean check lane.
pub fn statements(banks: &[Value]) -> Result<Vec<lean_check::Statement>> {
    let mut found = BTreeMap::new();
    for bank in banks {
        for entry in arr(&bank["entries"]) {
            let lean = s(&entry["lean"]).to_owned();
            let digest = s(&entry["target_sha256"]).to_owned();
            ensure(
                !lean.is_empty() && sha(lean.as_bytes()) == digest,
                "prepared bank Lean differs from its target digest",
            )?;
            let environment = entry["environment"].clone();
            let key = lean_check::key(&digest, &environment);
            found.entry(key.clone()).or_insert(lean_check::Statement {
                key,
                target_sha256: digest,
                lean,
                environment,
            });
        }
    }
    Ok(found.into_values().collect())
}

/// The exact source member at the bank's pinned revision, fetched publicly.
pub trait Member {
    fn member(&self, repository: &str, revision: &str, path: &str) -> Result<Option<Vec<u8>>>;
    fn repository_id(&self, repository: &str) -> Result<u64>;
}

impl Member for Http {
    fn member(&self, repository: &str, revision: &str, path: &str) -> Result<Option<Vec<u8>>> {
        crate::paper_targets::raw(self, repository, revision, path)
    }
    fn repository_id(&self, repository: &str) -> Result<u64> {
        let info = crate::paper_targets::location::source_repository(self, repository)?;
        ensure(
            info["full_name"] == repository && info["private"] == false,
            "prepared bank repository is not the current public paper repository",
        )?;
        info["id"]
            .as_u64()
            .ok_or_else(|| Error::Invalid("paper repository id missing".into()))
    }
}

fn span_locator(source: &[u8], locator: &str) -> Result<()> {
    ensure(public_text(locator, 4000), "prepared bank locator bounds")?;
    for part in locator.split("; ") {
        let caps =
            regex::Regex::new(r"^[a-z0-9_]{1,40}: bytes (\d+)\.\.(\d+) sha256 ([a-f0-9]{64})$")
                .unwrap()
                .captures(part)
                .ok_or_else(|| Error::Invalid("prepared bank locator format".into()))?;
        let start: usize = caps[1].parse().map_err(|_| Error::Invalid("span".into()))?;
        let end: usize = caps[2].parse().map_err(|_| Error::Invalid("span".into()))?;
        ensure(
            start < end && end <= source.len() && sha(&source[start..end]) == caps[3],
            "prepared bank quote differs from the exact pinned source bytes",
        )?;
    }
    Ok(())
}

/// Rows of one bank file whose work is still the current public edition.
#[allow(clippy::too_many_arguments)]
pub fn project_bank(
    bank: &Value,
    work: &Value,
    mapping: &Value,
    kind: &str,
    archive: &[u8],
    member: &dyn Member,
    store: &mut dyn Checkpoints,
    with_template: bool,
) -> Result<Vec<(Value, String, Vec<u8>)>> {
    let repository = s(&bank["repository"]["name"]);
    let revision = s(&bank["repository"]["revision"]);
    let tree = s(&bank["repository"]["tree"]);
    let mapped = mapping[s(&work["work"])]
        .as_str()
        .map(|name| format!("{}/{name}", crate::github::ORG));
    let authors: Vec<_> = arr(&work["authors"])
        .iter()
        .map(|author| s(&author["name"]))
        .collect();
    ensure(
        bank["work"] == work["work"]
            && bank["version"] == work["current_version"]
            && bank["archive_sha256"] == work["source"]["sha256"]
            && work["source"]["sha256"] == sha(archive)
            && mapped.as_deref() == Some(repository)
            && matches(r"^[a-f0-9]{40}$", revision)
            && matches(r"^[a-f0-9]{40}$", tree)
            && bank["authors"] == json!(authors)
            && !authors.is_empty()
            && authors.len() <= 200
            && authors.iter().all(|name| public_text(name, 500))
            && public_text(s(&bank["prior_credit"]), 20_000),
        "prepared bank differs from the current public edition",
    )?;
    let repository_id = member.repository_id(repository)?;
    let mut sources: BTreeMap<String, String> = BTreeMap::new();
    let mut rows = Vec::new();
    for entry in arr(&bank["entries"]) {
        let path = s(&entry["source"]["path"]);
        ensure(
            !path.is_empty()
                && path.len() <= 2048
                && !path.contains(['\\', '\0', '\r', '\n', '?', '#'])
                && path.split('/').all(|p| !matches!(p, "" | "." | "..")),
            "prepared bank source path",
        )?;
        if !sources.contains_key(path) {
            let bytes = member
                .member(repository, revision, path)?
                .ok_or_else(|| Error::Dependency("prepared bank source member missing".into()))?;
            ensure(
                bytes.len() <= MAX_SOURCE,
                "prepared bank source exceeds bound",
            )?;
            sources.insert(
                path.to_owned(),
                String::from_utf8(bytes)
                    .map_err(|_| Error::Invalid("prepared bank source is not UTF-8".into()))?,
            );
        }
        let source_utf8 = &sources[path];
        let target_id = s(&entry["id"]);
        let lean = s(&entry["lean"]);
        let digest = s(&entry["target_sha256"]);
        ensure(
            entry["source"]["sha256"] == sha(source_utf8.as_bytes())
                && entry["source"]["bytes"] == source_utf8.len()
                && matches(r"^direct-[a-f0-9]{24}$", target_id)
                && matches(r"^(written-result|open-question)$", s(&entry["kind"]))
                && public_text(lean, 256 * 1024)
                && sha(lean.as_bytes()) == digest,
            "prepared bank entry differs from its pinned source or statement",
        )?;
        span_locator(source_utf8.as_bytes(), s(&entry["source"]["locator"]))?;
        let mut reading = json!({});
        for locale in ["en", "zh"] {
            for (field, limit) in [
                ("title", 2_000),
                ("statement", 60_000),
                ("motivation", 20_000),
                ("credit", 20_000),
                ("contribution", 20_000),
            ] {
                let value = s(&entry["reading"][locale][field]);
                ensure(
                    public_text(value, limit),
                    "incomplete public mathematical reading",
                )?;
                reading[locale][field] = json!(value);
            }
            ensure(
                public_text(s(&entry["selection"]["reason"][locale]), 20_000),
                "prepared bank selection reason",
            )?;
        }
        let priority = s(&entry["selection"]["priority"]);
        ensure(
            matches!(priority, "start_here" | "next" | "deep"),
            "prepared bank priority",
        )?;
        let identity = format!("{repository}/{target_id}");
        let dependencies: Vec<_> = arr(&entry["selection"]["dependencies"])
            .iter()
            .map(|d| {
                json!({"entry_id":d["entry_id"],
                "target_identity":format!("{repository}/{}", s(&d["target_identity"]))})
            })
            .collect();
        let provenance = &entry["provenance"];
        ensure(
            [
                "whole_key",
                "child_key",
                "whole_proposal_sha256",
                "whole_audit_sha256",
                "proposal_sha256",
                "audit_sha256",
            ]
            .iter()
            .all(|field| matches(r"^[a-f0-9]{64}$", s(&provenance[*field])))
                && provenance.as_object().is_some_and(|p| p.len() == 6),
            "prepared bank provenance",
        )?;
        let encoded = path.split('/').map(urlpart).collect::<Vec<_>>().join("/");
        let source = json!({"kind":kind,"url":format!("https://github.com/{repository}/blob/{revision}/{encoded}"),
            "path":path,"revision":revision,"sha256":sha(source_utf8.as_bytes()),"bytes":source_utf8.len(),
            "locator":entry["source"]["locator"],"authors":authors,"prior_credit":bank["prior_credit"]});
        let target = json!({"id":target_id,"kind":entry["kind"],"sha256":digest,"lean":lean,
            "environment":entry["environment"],"reading":reading});
        let saved = store.prepared_check(&lean_check::key(digest, &entry["environment"]))?;
        let Some(check) = lean_check::projection(saved.as_ref(), digest) else {
            eprintln!("prepared target {identity} withheld: its exact statement failed pinned Lean elaboration");
            continue;
        };
        let mut row = json!({"identity":identity,"status":"prepared","work":work["work"],"version":work["current_version"],
            "archive_sha256":work["source"]["sha256"],
            "repository":{"id":repository_id,"origin":repository,"current":repository,"revision":revision,"tree":tree},
            "source":source,"target":target,
            "selection":{"priority":priority,"reason":entry["selection"]["reason"],"dependencies":dependencies},
            "provenance":provenance});
        if with_template {
            let role = s(&entry["template"]["role"]);
            let status = match (s(&entry["kind"]), role) {
                ("open-question", "open_question") => "open",
                ("written-result", "main_result" | "key_lemma" | "other_result") => {
                    "awaiting_formalization"
                }
                _ => {
                    return Err(Error::Invalid(
                        "prepared bank role differs from target kind".into(),
                    ))
                }
            };
            let mut fields = serde_json::Map::new();
            for name in [
                "definitions",
                "domains",
                "quantifiers",
                "assumptions",
                "conclusions",
                "boundaries",
                "nonvacuity",
                "why_useful",
                "prerequisites",
            ] {
                let value = s(&entry["template"]["fields"][name]);
                ensure(public_text(value, 20_000), "prepared bank template field")?;
                fields.insert(name.into(), json!(value));
            }
            row["template"] = json!({"schema":"mathesis.formalization-target-template.v1","role":role,
                "status":status,"fields":fields,
                "coverage":{"state":"new","checked":["paper_repository_targets"],"external":"not_checked"},
                "lean_check":check});
        }
        let path = format!("{PACKAGE_PREFIX}{}.json", sha(identity.as_bytes()));
        let bytes = packed(
            &json!({"schema":"mathesis.prepared-paper-target-package.v1","identity":row["identity"],"work":row["work"],
            "version":row["version"],"archive_sha256":row["archive_sha256"],"repository":row["repository"],
            "source":row["source"],"target":row["target"],"source_utf8":source_utf8}),
        );
        ensure(
            bytes.len() <= MAX_BYTES,
            "prepared public source package exceeds bound",
        )?;
        row["package"] = json!({"path":path,"sha256":sha(&bytes)});
        rows.push((row, path, bytes));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Checks(Option<Value>);
    impl Checkpoints for Checks {
        fn get(&mut self, _: &str) -> Result<Option<Value>> {
            unreachable!()
        }
        fn jobs(&mut self) -> Result<Vec<Value>> {
            unreachable!()
        }
        fn create(&mut self, _: &Value) -> Result<()> {
            unreachable!()
        }
        fn save(&mut self, _: &Value) -> Result<()> {
            unreachable!()
        }
        fn bytes(&mut self, _: &str) -> Result<Option<Vec<u8>>> {
            unreachable!()
        }
        fn preserve(&mut self, _: &Value, _: &str, _: &[u8]) -> Result<()> {
            unreachable!()
        }
        fn prepared_check(&mut self, _: &str) -> Result<Option<Value>> {
            Ok(self.0.clone())
        }
    }

    struct Repo(&'static str);
    impl Member for Repo {
        fn member(&self, repository: &str, revision: &str, path: &str) -> Result<Option<Vec<u8>>> {
            assert_eq!(
                (repository, revision, path),
                (REPO, REV, "versions/v2/manuscript/note.tex")
            );
            Ok(Some(self.0.as_bytes().to_vec()))
        }
        fn repository_id(&self, _: &str) -> Result<u64> {
            Ok(77)
        }
    }

    const REPO: &str = "mathesis-papers/fixture-paper";
    const REV: &str = "1111111111111111111111111111111111111111";
    const SOURCE: &str = "\\begin{theorem}For every $n$, $n+0=n$.\\end{theorem}";
    const LEAN: &str = "import Mathlib\ndef wishpool_target_prop : Prop := ∀ n : ℕ, n + 0 = n\n";

    fn fixture() -> (Value, Value, Vec<u8>) {
        let archive = b"archive bytes".to_vec();
        let quote = "For every $n$, $n+0=n$.";
        let start = SOURCE.find(quote).unwrap();
        let locator = format!(
            "quote_1: bytes {start}..{} sha256 {}",
            start + quote.len(),
            sha(quote.as_bytes())
        );
        let text =
            |t: &str| json!({"title":t,"statement":t,"motivation":t,"credit":t,"contribution":t});
        let fields: serde_json::Map<String, Value> = [
            "definitions",
            "domains",
            "quantifiers",
            "assumptions",
            "conclusions",
            "boundaries",
            "nonvacuity",
            "why_useful",
            "prerequisites",
        ]
        .iter()
        .map(|f| ((*f).to_owned(), json!(format!("{f} text"))))
        .collect();
        let digest = sha(LEAN.as_bytes());
        let entry = json!({"id":"direct-abcdefabcdefabcdefabcdef","candidate":"c1","kind":"written-result",
            "source":{"path":"versions/v2/manuscript/note.tex","sha256":sha(SOURCE.as_bytes()),"bytes":SOURCE.len(),"locator":locator},
            "lean":LEAN,"target_sha256":digest,
            "environment":{"lean_toolchain":"leanprover/lean4:v4.35.0","mathlib_revision":"5".repeat(40)},
            "template":{"role":"main_result","status":"awaiting_formalization","fields":fields},
            "reading":{"en":text("A sum"),"zh":text("一个和")},
            "selection":{"priority":"start_here","reason":{"en":"first","zh":"首先"},"dependencies":[]},
            "provenance":{"whole_key":"a".repeat(64),"child_key":"b".repeat(64),"whole_proposal_sha256":"c".repeat(64),
                "whole_audit_sha256":"d".repeat(64),"proposal_sha256":"e".repeat(64),"audit_sha256":"f".repeat(64)}});
        let bank = json!({"schema":SCHEMA,"work":"fixture-work","version":2,
            "repository":{"name":REPO,"revision":REV,"tree":"2".repeat(40)},
            "archive_sha256":sha(&archive),"authors":["A. Author"],"prior_credit":"{\"work\":\"fixture-work\"}",
            "entries":[entry]});
        let work = json!({"work":"fixture-work","current_version":2,"authors":[{"name":"A. Author"}],
            "source":{"sha256":sha(&archive)}});
        (bank, work, archive)
    }

    #[test]
    fn bank_entries_become_source_bound_rows_with_the_independent_check() {
        let (bank, work, archive) = fixture();
        let mapping = json!({"fixture-work":"fixture-paper"});
        let rows = project_bank(
            &bank,
            &work,
            &mapping,
            "collected",
            &archive,
            &Repo(SOURCE),
            &mut Checks(None),
            true,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        let (row, path, _) = &rows[0];
        assert_eq!(
            row["identity"],
            format!("{REPO}/direct-abcdefabcdefabcdefabcdef")
        );
        assert_eq!(row["repository"]["id"], 77);
        assert_eq!(
            row["source"]["url"],
            format!("https://github.com/{REPO}/blob/{REV}/versions/v2/manuscript/note.tex")
        );
        assert_eq!(row["template"]["lean_check"], json!({"state":"pending"}));
        assert_eq!(row["template"]["status"], "awaiting_formalization");
        assert_eq!(
            path,
            &format!(
                "{PACKAGE_PREFIX}{}.json",
                sha(s(&row["identity"]).as_bytes())
            )
        );

        // A failed independent statement check withholds the row.
        let failed = json!({"state":"failed","target_sha256":sha(LEAN.as_bytes())});
        assert!(project_bank(
            &bank,
            &work,
            &mapping,
            "collected",
            &archive,
            &Repo(SOURCE),
            &mut Checks(Some(failed)),
            true
        )
        .unwrap()
        .is_empty());

        // Quotes are re-hashed against the exact pinned source bytes.
        let edited = SOURCE.replace("n+0=n", "n+1=n");
        let leaked: &'static str = Box::leak(edited.into_boxed_str());
        let mut changed = bank.clone();
        changed["entries"][0]["source"]["sha256"] = json!(sha(leaked.as_bytes()));
        assert!(project_bank(
            &changed,
            &work,
            &mapping,
            "collected",
            &archive,
            &Repo(leaked),
            &mut Checks(None),
            true
        )
        .is_err());

        // A bank for an older edition is not projected.
        let mut newer = work.clone();
        newer["current_version"] = json!(3);
        assert!(project_bank(
            &bank,
            &newer,
            &mapping,
            "collected",
            &archive,
            &Repo(SOURCE),
            &mut Checks(None),
            true
        )
        .is_err());

        // The Lean check lane receives the bank statement exactly once.
        let found = statements(&[bank.clone(), bank]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].target_sha256, sha(LEAN.as_bytes()));
    }
}

/// Projects a real bank file against local clones, for consumer validation.
/// Run with `--ignored` and MATHESIS_BANK_FILE, MATHESIS_BANK_REPO (a clone at
/// the bank revision), MATHESIS_BANK_WORKS (works.json), MATHESIS_BANK_OUT.
#[cfg(test)]
mod real_tests {
    use super::*;

    struct Local(std::path::PathBuf);
    impl Member for Local {
        fn member(&self, _: &str, _: &str, path: &str) -> Result<Option<Vec<u8>>> {
            Ok(Some(fs::read(self.0.join(path))?))
        }
        fn repository_id(&self, _: &str) -> Result<u64> {
            Ok(1)
        }
    }
    struct Passed;
    impl Checkpoints for Passed {
        fn get(&mut self, _: &str) -> Result<Option<Value>> {
            unreachable!()
        }
        fn jobs(&mut self) -> Result<Vec<Value>> {
            unreachable!()
        }
        fn create(&mut self, _: &Value) -> Result<()> {
            unreachable!()
        }
        fn save(&mut self, _: &Value) -> Result<()> {
            unreachable!()
        }
        fn bytes(&mut self, _: &str) -> Result<Option<Vec<u8>>> {
            unreachable!()
        }
        fn preserve(&mut self, _: &Value, _: &str, _: &[u8]) -> Result<()> {
            unreachable!()
        }
        fn prepared_check(&mut self, _: &str) -> Result<Option<Value>> {
            Ok(None)
        }
    }

    #[test]
    #[ignore]
    fn real_bank_projects_rows() {
        let var = |n: &str| std::env::var(n).unwrap();
        let bank = read(Path::new(&var("MATHESIS_BANK_FILE"))).unwrap();
        let works = read(Path::new(&var("MATHESIS_BANK_WORKS"))).unwrap();
        let work = arr(&works["works"])
            .iter()
            .find(|w| w["work"] == bank["work"])
            .unwrap()
            .clone();
        let repo = std::path::PathBuf::from(var("MATHESIS_BANK_REPO"));
        let archive = fs::read(repo.join("source.archive")).unwrap();
        let name = s(&bank["repository"]["name"])
            .rsplit('/')
            .next()
            .unwrap()
            .to_owned();
        let mapping = json!({ s(&work["work"]): name });
        let rows = project_bank(
            &bank,
            &work,
            &mapping,
            "collected",
            &archive,
            &Local(repo),
            &mut Passed,
            true,
        )
        .unwrap();
        let targets: Vec<_> = rows.iter().map(|(row, _, _)| row.clone()).collect();
        fs::write(
            var("MATHESIS_BANK_OUT"),
            packed(&json!({"schema":"mathesis.prepared-paper-targets-index.v1","generated_at":"2026-12-05T00:00:00Z","targets":targets})),
        )
        .unwrap();
    }
}
