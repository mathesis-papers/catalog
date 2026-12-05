use super::*;
use crate::paper_pipeline::{whole::publication::bank, Checkpoints};

const SOURCE: &str = "\\begin{theorem}\\label{t}For every $n$, $n+0=n$.\\end{theorem}\n";
const LEAN: &str = "import Mathlib\n\n-- source: Theorem t\ndef wishpool_target_prop : Prop :=\n  ∀ n : ℕ, n + 0 = n\n";

fn fields() -> Value {
    Value::Object(
        validate::FIELDS
            .iter()
            .map(|f| ((*f).to_owned(), json!(format!("{f} text"))))
            .collect(),
    )
}

fn reading(ids: &[&str], deps: &[(&str, &str)]) -> Value {
    let text =
        |t: &str| json!({"title":t,"statement":t,"motivation":t,"credit":t,"contribution":t});
    let mut entries = serde_json::Map::new();
    for id in ids {
        let d: Vec<&str> = deps
            .iter()
            .filter(|(a, _)| a == id)
            .map(|(_, b)| *b)
            .collect();
        entries.insert(
            (*id).to_owned(),
            json!({"reading":{"en":text("A sum"),"zh":text("一个和")},"priority":"start_here",
                "reason":{"en":"first","zh":"首先"},"dependencies":d}),
        );
    }
    json!({"schema":"mathesis.direct-batch-reading.v1","entries":entries})
}

fn put(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// A prepared work directory: c1 is faithful; c2 quotes text the source
/// does not contain; claim s3 is neither covered nor excluded.
fn work_dir(dir: &Path) {
    put(&dir.join("input/manuscript/note.tex"), SOURCE.as_bytes());
    save(
        &dir.join("input/claims.json"),
        &json!({"claims":[{"claim":"s1"},{"claim":"s2"},{"claim":"s3"}]}),
    )
    .unwrap();
    put(&dir.join("out/lean/c1.lean"), LEAN.as_bytes());
    put(
        &dir.join("out/lean/c2.lean"),
        LEAN.replace("n + 0", "0 + n").as_bytes(),
    );
    let quote = |q: &str| json!([{"member":"input/manuscript/note.tex","quote":q}]);
    save(
        &dir.join("out/candidates.json"),
        &json!({"candidates":[
            {"id":"c1","title":"Right identity","role":"main_result","claims":["s1"],
             "source":quote("For every $n$, $n+0=n$."),"fields":fields(),"lean_file":"out/lean/c1.lean"},
            {"id":"c2","title":"Left identity","role":"key_lemma","claims":["s2"],
             "source":quote("For every $n$, $0+n=n$."),"fields":fields(),"lean_file":"out/lean/c2.lean"}],
          "excluded":[]}),
    )
    .unwrap();
}

#[test]
fn mechanical_checks_find_inexact_quotes_bad_lean_and_uncovered_claims() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    work_dir(dir);
    let problems = validate::validate(dir).unwrap();
    assert!(!problems.contains_key("c1"), "{problems:?}");
    assert!(problems["c2"][0].starts_with("quote not an exact substring"));
    assert_eq!(
        problems["_coverage"],
        vec![r#"claims neither covered nor excluded: ["s3"]"#.to_owned()]
    );

    for (lean, expected) in [
        (
            "import Mathlib\ntheorem x : True := trivial\n",
            "no `def wishpool_target_prop : Prop`",
        ),
        (
            "import Mathlib\nimport Foo\ndef wishpool_target_prop : Prop := True\n",
            "lean must start",
        ),
        (
            "import Mathlib\naxiom h : False\ndef wishpool_target_prop : Prop := False\n",
            "forbidden",
        ),
    ] {
        assert!(
            validate::lean_problems(lean)
                .iter()
                .any(|p| p.starts_with(expected)),
            "{lean}"
        );
    }
    // Comments may mention forbidden words; code may not.
    assert!(validate::lean_problems(
        "import Mathlib\n/- no sorry here -/\n-- nor an axiom\ndef wishpool_target_prop : Prop := True\n"
    )
    .is_empty());

    // A quote naming a file outside the manuscript is refused.
    let mut out = read(&dir.join("out/candidates.json")).unwrap();
    out["candidates"][0]["source"][0]["member"] = json!("out/lean/c1.lean");
    save(&dir.join("out/candidates.json"), &out).unwrap();
    assert!(validate::validate(dir).unwrap()["c1"][0].contains("absent"));
}

#[test]
fn reading_needs_every_candidate_and_an_acyclic_order() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    work_dir(dir);
    save(
        &dir.join("out/reading.json"),
        &reading(&["c1", "c2"], &[("c1", "c2")]),
    )
    .unwrap();
    assert!(validate::validate_reading(dir).unwrap().is_empty());
    save(
        &dir.join("out/reading.json"),
        &reading(&["c1", "c2"], &[("c1", "c2"), ("c2", "c1")]),
    )
    .unwrap();
    assert_eq!(
        validate::validate_reading(dir).unwrap(),
        vec!["dependency cycle"]
    );
    save(&dir.join("out/reading.json"), &reading(&["c1"], &[])).unwrap();
    assert!(validate::validate_reading(dir).unwrap()[0].starts_with("entries"));
}

#[test]
fn only_blocking_findings_request_a_repair_round() {
    let minor = json!({"candidates":[{"verdict":"matches"}],
        "omissions":[{"severity":"minor"}],"exclusions":[{"verdict":"ok"}]});
    assert!(!needs_repair(&minor));
    for blocking in [
        json!({"candidates":[{"verdict":"gap"}]}),
        json!({"omissions":[{"severity":"blocking"}]}),
        json!({"exclusions":[{"verdict":"gap"}]}),
    ] {
        assert!(needs_repair(&blocking));
    }
}

struct Pending;
impl Checkpoints for Pending {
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

/// The paper repository clone, read at the bank's pinned revision.
struct PaperClone(PathBuf);
impl bank::Member for PaperClone {
    fn member(&self, _: &str, revision: &str, path: &str) -> Result<Option<Vec<u8>>> {
        let out = Command::new("git")
            .arg("-C")
            .arg(&self.0)
            .args(["show", &format!("{revision}:{path}")])
            .output()?;
        Ok(out.status.success().then_some(out.stdout))
    }
    fn repository_id(&self, _: &str) -> Result<u64> {
        Ok(7)
    }
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@invalid",
        ])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

#[test]
fn export_binds_checked_audited_entries_to_the_paper_and_the_bank_accepts_them() {
    let tmp = tempfile::tempdir().unwrap();
    let catalog = tmp.path().join("catalog");
    let state = tmp.path().join("state");
    let dir = state.join("work/fixture-work");
    work_dir(&dir);
    let archive = b"archive bytes".to_vec();
    let repo = state.join("papers/fixture-paper");
    put(&repo.join("source.archive"), &archive);
    put(&repo.join("manuscript/note.tex"), SOURCE.as_bytes());
    put(
        &repo.join("versions/v2/manuscript/note.tex"),
        SOURCE.as_bytes(),
    );
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "edition"]);

    let environment =
        json!({"lean_toolchain":"leanprover/lean4:v4.35.0","mathlib_revision":"5".repeat(40)});
    let passed = |file: &str| {
        let digest = sha(&fs::read(dir.join(file)).unwrap());
        json!({"state":"passed","target_sha256":digest,"environment":environment,
            "closed_prop_guard":true,"checked_at":"2026-12-05T00:00:00Z"})
    };
    save(
        &dir.join("out/checks.json"),
        &json!({"c1":passed("out/lean/c1.lean"),"c2":passed("out/lean/c2.lean")}),
    )
    .unwrap();
    save(
        &dir.join("out/audit.json"),
        &json!({"candidates":[{"id":"c1","verdict":"matches","argument":"Faithful."},
            {"id":"c2","verdict":"matches","argument":"Faithful."}]}),
    )
    .unwrap();
    save(
        &dir.join("out/reading.json"),
        &reading(&["c1", "c2"], &[("c1", "c2")]),
    )
    .unwrap();
    save(
        &dir.join("result.json"),
        &json!({"candidates":[{"id":"c1"},{"id":"c2"}],"excluded":[{"claims":["s3"],"reason":"supporting_only"}]}),
    )
    .unwrap();
    let work = json!({"work":"fixture-work","current_version":2,"repository":"fixture-paper",
        "authors":[{"name":"A. Author"}],"source":{"sha256":sha(&archive)},"doi":"10.1/x"});
    let cfg = Config {
        catalog: catalog.clone(),
        state: state.clone(),
        registry: PathBuf::new(),
        papers_origin: String::new(),
        workspace: PathBuf::new(),
        harness: PathBuf::new(),
        exe: PathBuf::from("/bin/false"),
        backend: Backend::Claude,
        agent_binary: PathBuf::new(),
        producer: String::new(),
        auditor: String::new(),
        reader: String::new(),
        budget: 0.0,
        repair: false,
        redo: false,
    };
    let report = export::export(&cfg, &work, &dir).unwrap();
    assert_eq!(report, json!({"state":"exported","entries":1,"withheld":1}));
    let banks = bank::load(&catalog).unwrap();
    assert_eq!(banks.len(), 1);
    let doc = &banks[0];
    assert_eq!(doc["withheld"][0]["candidate"], "c2");
    assert!(s(&doc["withheld"][0]["reasons"][0]).starts_with("mechanical:quote not an exact"));
    let entry = &doc["entries"][0];
    assert_eq!(entry["source"]["path"], "versions/v2/manuscript/note.tex");
    // c2 was withheld, so c1's dependency on it is dropped.
    assert_eq!(entry["selection"]["dependencies"], json!([]));
    assert_eq!(doc["excluded"][0]["claims"], json!(["s3"]));

    let rows = bank::project_bank(
        doc,
        &work,
        &json!({"fixture-work":"fixture-paper"}),
        "collected",
        &archive,
        &PaperClone(repo.clone()),
        &mut Pending,
        true,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].0["template"]["lean_check"],
        json!({"state":"pending"})
    );

    // A target edited after its check is withheld, never exported unchecked.
    put(
        &dir.join("out/lean/c1.lean"),
        format!("{LEAN}-- edited\n").as_bytes(),
    );
    export::export(&cfg, &work, &dir).unwrap();
    let doc = &bank::load(&catalog).unwrap()[0];
    assert!(arr(&doc["entries"]).is_empty());
    assert!(arr(&doc["withheld"][0]["reasons"])
        .iter()
        .any(|r| r == "lean_changed_after_check"));
}

#[test]
fn the_edition_archive_is_found_only_where_its_digest_matches() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    let edition = b"edition".to_vec();
    let work = json!({"current_version":3,"source":{"sha256":sha(&edition)}});
    assert!(edition_archive(repo, &work).is_none());
    put(&repo.join("source.archive"), b"older edition");
    assert!(edition_archive(repo, &work).is_none());
    put(
        &repo.join("versions/v3/publication/source.archive"),
        &edition,
    );
    assert_eq!(edition_archive(repo, &work), Some(edition.clone()));
    put(&repo.join("versions/v3/source.archive"), &edition);
    assert_eq!(edition_archive(repo, &work), Some(edition));
}

#[test]
fn a_new_accepted_version_supersedes_the_old_preparation() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().to_path_buf();
    let dir = state.join("work/w");
    save(
        &dir.join("input/paper.json"),
        &json!({"work":"w","current_version":2}),
    )
    .unwrap();
    save(&dir.join("result.json"), &json!({"candidates":[]})).unwrap();
    let cfg = Config {
        catalog: PathBuf::new(),
        state: state.clone(),
        registry: PathBuf::new(),
        papers_origin: String::new(),
        workspace: PathBuf::new(),
        harness: PathBuf::new(),
        exe: PathBuf::from("/bin/false"),
        backend: Backend::Claude,
        agent_binary: PathBuf::new(),
        producer: String::new(),
        auditor: String::new(),
        reader: String::new(),
        budget: 0.0,
        repair: false,
        redo: false,
    };
    supersede_stale(&cfg, &json!({"work":"w","current_version":2}), &dir).unwrap();
    assert!(dir.join("result.json").exists());
    supersede_stale(&cfg, &json!({"work":"w","current_version":3}), &dir).unwrap();
    assert!(!dir.exists());
    let kept: Vec<_> = fs::read_dir(state.join("superseded")).unwrap().collect();
    assert_eq!(kept.len(), 1);
}
