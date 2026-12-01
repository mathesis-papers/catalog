//! Exact public source data and Git objects, reconstructed only in a disposable
//! fixture object store. No network, authoring, Lean or owner admission.
use super::*;
use base64::Engine;
use std::io::Write;

const ROOT: &str = "tests/fixtures/whole-paper/mccormack-v2";
const REVISION: &str = "14c425f4467ab23e052018488a4cfe482674c1f8";

pub(crate) struct PublishedFixture {
    _temp: tempfile::TempDir,
    pub(crate) repo: PathBuf,
    pub(crate) archive: PathBuf,
    pub(crate) names: Vec<String>,
    pub(crate) work: Value,
    pub(crate) registry: Value,
    pub(crate) provenance: Value,
}

impl PublishedFixture {
    pub(crate) fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(ROOT);
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("fixture.git");
        cmd(
            &["git", "init", "--bare", "-q", local_path(&repo).unwrap()],
            None,
        )
        .unwrap();
        let objects = read(&root.join("git-metadata.json")).unwrap();
        for (oid, object) in objects.as_object().unwrap() {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(s(&object["base64"]))
                .unwrap();
            assert_eq!(store(&repo, s(&object["kind"]), &bytes), *oid);
        }
        // The exact published commit is the fixture's shallow boundary; no
        // unrelated history or original provider workspace is copied.
        atomic(&repo.join("shallow"), format!("{REVISION}\n").as_bytes()).unwrap();
        let provenance = read(&root.join("provenance.json")).unwrap();
        assert_eq!(provenance["revision"], REVISION);
        let archive = temp.path().join("source.archive");
        for (name, info) in provenance["artifacts"].as_object().unwrap() {
            let bytes = fs::read(root.join(name)).unwrap();
            assert_eq!(sha(&bytes), s(&info["sha256"]));
            assert_eq!(bytes.len() as u64, info["bytes"].as_u64().unwrap());
            if name == "source.archive" {
                atomic(&archive, &bytes).unwrap();
            } else {
                store(&repo, "blob", &bytes);
            }
        }
        let names = archive_members(&archive).unwrap();
        for name in &names {
            let output = Command::new("unzip")
                .args(["-p", local_path(&archive).unwrap(), name])
                .output()
                .unwrap();
            assert!(output.status.success());
            store(&repo, "blob", &output.stdout);
        }
        let work = read(&root.join("paper.json")).unwrap()["work"].clone();
        let projection = temp
            .path()
            .join("output/papers")
            .join(s(&work["repository_name"]));
        fs::create_dir_all(&projection).unwrap();
        for name in ["source.archive", "paper.json"] {
            atomic(&projection.join(name), &fs::read(root.join(name)).unwrap()).unwrap();
        }
        write(
            &projection.join(".mathesis/generated.json"),
            &json!({
            "generated_paths":["source.archive","paper.json"],
            "sha256":{
                "source.archive":provenance["artifacts"]["source.archive"]["sha256"],
                "paper.json":provenance["artifacts"]["paper.json"]["sha256"]}}),
        )
        .unwrap();
        Self {
            _temp: temp,
            repo,
            archive,
            names,
            work,
            registry: read(&root.join("targets.json")).unwrap(),
            provenance,
        }
    }

    pub(crate) fn input(&self) -> Result<whole_paper::Input> {
        let source = PublishedSources {
            stage: self._temp.path().into(),
            config: json!({"api_base":crate::github::APP}),
            http: Http::new()?,
            checkouts: BTreeMap::new(),
        };
        let (archive, names) = source.package(&self.work)?;
        ensure(names == self.names, "complete fixture inventory differs")?;
        published_input(
            &self.repo,
            &self.work,
            &RepositoryOrigin::strict(s(&self.provenance["repository"])),
            &self.registry,
            REVISION,
            &archive,
            &names,
        )
    }

    // Tests of the existing planner independently of adapter acquisition.
    fn declared_input(&self) -> whole_paper::Input {
        let mut input = crate::whole_paper::tests::fixture().input;
        input.repository = s(&self.provenance["repository"]).into();
        input.base_revision = REVISION.into();
        input.members = serde_json::from_value(self.provenance["members"].clone()).unwrap();
        input.authors = vec!["Haobo Ma".into(), "Wenlin Zhang".into()];
        input.prior_credit = serde_json::to_string(&self.work).unwrap();
        input
    }

    pub(crate) fn run(&self, input: &whole_paper::Input) -> Value {
        crate::paper_pipeline::whole::start(
            whole_paper::plan(&self.repo, input, &crate::paper_pipeline::resources()).unwrap(),
        )
        .unwrap()
    }

    pub(crate) fn matches(&self, run: &Value) -> bool {
        archive_matches_original(
            &self.work,
            run,
            &RepositoryOrigin::strict(s(&self.provenance["repository"])),
            &self.archive,
            &self.names,
        )
        .unwrap()
    }

    pub(crate) fn same_source(&self, candidate: &Value, run: &Value) -> Result<bool> {
        legacy_source_match(
            candidate,
            run,
            &RepositoryOrigin::strict(s(&self.provenance["repository"])),
            &self.archive,
            &self.names,
        )
    }

    pub(crate) fn scoped_input(&self) -> whole_paper::Input {
        let mut input = self.declared_input();
        input.members.retain(|m| m.path.ends_with("/note.tex"));
        input
    }
}

fn store(repo: &Path, kind: &str, bytes: &[u8]) -> String {
    let mut child = Command::new("git")
        .args(["hash-object", "-w", "-t", kind, "--stdin"])
        .current_dir(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

#[test]
fn published_five_member_archive_binds_all_original_git_bytes_credit_and_whole_input() {
    let fixture = PublishedFixture::new();
    assert_eq!(fs::metadata(&fixture.archive).unwrap().len(), 8765);
    assert_eq!(
        fixture.names,
        [
            "README.md",
            "metadata.json",
            "note.tex",
            "verification.txt",
            "verify.py"
        ]
    );
    let input = fixture.input().unwrap();
    assert_eq!(
        serde_json::to_value(&input.members).unwrap(),
        fixture.provenance["members"]
    );
    assert_eq!(input.authors, ["Haobo Ma", "Wenlin Zhang"]);
    let credit: Value = serde_json::from_str(&input.prior_credit).unwrap();
    for field in ["work", "authors", "doi", "concept_doi", "license", "source"] {
        assert_eq!(credit[field], fixture.work[field], "{field}");
    }
    assert_eq!(credit["version"], 2);
    let run = fixture.run(&input);
    let plan: whole_paper::Plan = serde_json::from_value(run["plan"].clone()).unwrap();
    assert_eq!(plan.input, input);
    assert_eq!(plan.sources.len(), 5);
    assert_eq!(plan.registry, fixture.registry);
    assert_eq!(
        plan.existing_targets["sharp-start-exclusions"].as_bytes(),
        fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(ROOT)
                .join("Target.lean")
        )
        .unwrap()
    );
    for source in &plan.sources {
        assert_eq!(source.member.sha256, sha(source.text.as_bytes()));
        let covered: usize = plan
            .blocks
            .iter()
            .filter(|b| b.member == source.member.path)
            .map(|b| b.end - b.start)
            .sum();
        assert_eq!(covered, source.text.len());
    }
    let op = whole_paper::operation(
        &plan,
        whole_paper::Stage::Proposal,
        None,
        "cma",
        "fixture-no-dispatch",
        crate::provider::ORIGIN,
    )
    .unwrap();
    assert_eq!(
        op["identity"]["input"],
        serde_json::to_value(&input).unwrap()
    );
    let prompt = s(&op["request"]["initial_message"]);
    for source in &plan.sources {
        assert!(prompt.contains(&source.member.sha256));
    }
    assert_eq!(run["phase"], "awaiting_preparation");
    assert_eq!(run["proof_credit"], false);
}

#[test]
fn published_ancillary_context_is_in_existing_whole_domain() {
    let fixture = PublishedFixture::new();
    let run = fixture.run(&fixture.declared_input());
    whole_paper::validate_plan(&serde_json::from_value(run["plan"].clone()).unwrap()).unwrap();
}

#[test]
fn legacy_scoped_whole_child_and_orphans_reserve_the_equal_five_member_edition() {
    let fixture = PublishedFixture::new();
    let input = fixture.scoped_input();
    let whole = fixture.run(&input);
    let child = json!({"kind":crate::paper_pipeline::KIND,"identity":{"intake":{
        "repository":input.repository,"source":input.members[0]}}});
    let orphan = json!({"kind":crate::paper_pipeline::OPERATION,"identity":{"input":input}});
    let child_orphan = json!({"kind":crate::paper_pipeline::OPERATION,"identity":{"input":{
        "repository":input.repository,"source":input.members[0]}}});
    for original in [whole, child, orphan, child_orphan] {
        let before = original.clone();
        assert!(fixture.matches(&original));
        let gap = fixture
            .same_source(&fixture.work, &original)
            .unwrap_err()
            .to_string();
        assert!(gap.contains("covers 1 of 5"));
        assert!(gap.contains("no replacement author"));
        assert_eq!(original, before);
        let mut foreign = fixture.work.clone();
        foreign["current_version"] = json!(3);
        assert!(!archive_matches_original(
            &foreign,
            &original,
            &RepositoryOrigin::strict(&input.repository),
            &fixture.archive,
            &fixture.names
        )
        .unwrap());
    }
}

#[test]
fn real_package_partial_binary_utf8_foreign_and_bound_variants_use_native_rejection() {
    let fixture = PublishedFixture::new();
    let input = fixture.input().unwrap();
    let run = fixture.run(&input);
    let plan: whole_paper::Plan = serde_json::from_value(run["plan"].clone()).unwrap();
    for case in ["partial", "binary", "utf8", "bound", "hash", "foreign"] {
        let mut input = input.clone();
        let mut sources: BTreeMap<_, _> = plan
            .sources
            .iter()
            .map(|s| (s.member.path.clone(), s.text.as_bytes().to_vec()))
            .collect();
        let mut registry = plan.registry.clone();
        let path = input.members[4].path.clone(); // verification code is required context too
        match case {
            "partial" => {
                sources.remove(&path);
            }
            "binary" | "utf8" | "bound" => {
                let bytes = match case {
                    "binary" => b"PK\x03\x04binary fixture".to_vec(),
                    "utf8" => vec![0xff, 0xfe],
                    _ => vec![b'x'; whole_paper::SOURCE_LIMIT + 1],
                };
                input.members[4].sha256 = sha(&bytes);
                sources.insert(path, bytes);
            }
            "hash" => input.members[4].sha256 = "0".repeat(64),
            "foreign" => registry["repository"] = json!("foreign/copied-paper"),
            _ => unreachable!(),
        }
        let targets = plan
            .existing_targets
            .iter()
            .map(|(id, text)| (id.clone(), text.as_bytes().to_vec()))
            .collect();
        assert!(
            whole_paper::plan_from_bytes(
                &input,
                &sources,
                &packed(&registry),
                &targets,
                &crate::paper_pipeline::resources()
            )
            .is_err(),
            "{case}"
        );
    }
    let mut missing = fixture.names.clone();
    missing.push("missing-appendix.tex".into());
    assert!(published_input(
        &fixture.repo,
        &fixture.work,
        &RepositoryOrigin::strict(&input.repository),
        &fixture.registry,
        REVISION,
        &fixture.archive,
        &missing
    )
    .is_err());
    let mut original = fixture.run(&fixture.scoped_input());
    original["plan"]["input"]["members"][0]["sha256"] = json!("0".repeat(64));
    assert!(!fixture.matches(&original));
    original["plan"]["input"]["repository"] = json!("foreign/copied-paper");
    assert!(!fixture.matches(&original));
}
