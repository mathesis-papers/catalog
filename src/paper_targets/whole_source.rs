//! Ordinary whole-source selection from the existing sealed publisher facts.
//! No target brief, new enrollment record, extraction or mathematical validator.
use super::*;
use crate::{paper_pipeline::reconcile::Sources, provider, whole_paper};

pub(crate) struct PublishedSources {
    stage: PathBuf,
    config: Value,
    http: Http,
    checkouts: BTreeMap<String, (tempfile::TempDir, PathBuf)>,
}

impl PublishedSources {
    pub(crate) fn new(stage: &Path, config: Value, http: Http) -> Result<Self> {
        Ok(Self {
            stage: stage.into(),
            config,
            http: http.paper_source_reader()?,
            checkouts: BTreeMap::new(),
        })
    }

    fn projection(&self, candidate: &Value) -> Result<PathBuf> {
        confined(
            &self.stage.join("output/papers"),
            s(&candidate["repository_name"]),
        )
    }

    fn package(&self, candidate: &Value) -> Result<(PathBuf, Vec<String>)> {
        let projection = self.projection(candidate)?;
        // Reuse the frozen files/hash loader, including original credit/metadata.
        provider::projection_packet(&projection, s(&self.config["api_base"]))?;
        let paper = read(&projection.join("paper.json"))?;
        ensure(paper["work"] == *candidate, "frozen current work differs")?;
        let descriptor = &paper["files"]["source"];
        let path = descriptor["original_path"]
            .as_str()
            .or_else(|| descriptor["path"].as_str())
            .ok_or_else(|| Error::Dependency("published complete source path missing".into()))?;
        let archive = confined(&projection, path)?;
        let bytes = read_cap(&archive, CAP)?;
        ensure(
            hash(&candidate["source"]["sha256"])
                && descriptor["sha256"] == candidate["source"]["sha256"]
                && sha(&bytes) == s(&candidate["source"]["sha256"])
                && candidate["source"]["bytes"].as_u64() == Some(bytes.len() as u64),
            "published source archive/hash/length differs",
        )?;
        // Existing source_in_archive supports ZIP. Other extraction formats
        // remain explicit gaps. Enumerate ALL members; never truncate/filter a
        // manuscript to the first TeX file or omit an appendix/binary member.
        let names = archive_members(&archive)?;
        Ok((archive, names))
    }

    fn installed(
        &self,
        requested: &str,
        capability: bool,
    ) -> Result<(RepositoryOrigin, Value, String)> {
        // Existing scoped metadata navigation resolves a renamed address. It
        // remains a hint until the installed continuity is authenticated below.
        let info = location::source_repository(&self.http, requested)?;
        let current = s(&info["full_name"]);
        ensure(repository(current), "invalid current paper repository")?;
        let observed = raw(&self.http, current, "HEAD", REGISTRY)?
            .ok_or_else(|| Error::Dependency("owner-installed paper registry missing".into()))?;
        let manifest: Value = serde_json::from_slice(&observed)?;
        let branch = s(&manifest["branch"]);
        ensure(
            repository(s(&info["full_name"]))
                && info["private"] == false
                && info["archived"] == false
                && info["default_branch"] == branch
                && !branch.is_empty()
                && branch.len() <= 100
                && matches(r"^[A-Za-z0-9._/-]+$", branch)
                && !branch.contains(".."),
            "paper capability requires its public active default branch",
        )?;
        let reference = api(
            &self.http,
            current,
            &format!("branches/{}", urlpart(branch)),
        )?;
        let head = s(&reference["commit"]["sha"]);
        full_sha(head)?;
        ensure(
            raw(&self.http, current, head, REGISTRY)?.as_deref() == Some(observed.as_slice()),
            "installed registry advanced during selection",
        )?;
        let continuity = raw(&self.http, current, head, CONTINUITY_PATH)?;
        // Existing owning API authenticates continuity/current navigation.
        let origin = location::authenticate_repository_origin_using(
            &self.http,
            requested,
            &manifest,
            &info,
            head,
            continuity.as_deref(),
        )?;
        if capability {
            protected_preparation_policy(
                &self.http,
                origin.current(),
                head,
                &manifest,
                &reference,
                &self.config,
            )?;
        }
        Ok((origin, manifest, head.into()))
    }

    fn checkout(&mut self, repo: &str, revision: &str) -> Result<PathBuf> {
        full_sha(revision)?;
        let key = format!("{repo}@{revision}");
        if let Some((_, path)) = self.checkouts.get(&key) {
            return Ok(path.clone());
        }
        let (temp, checkout) = immutable_repository(repo, revision)?;
        self.checkouts.insert(key, (temp, checkout.clone()));
        Ok(checkout)
    }
}

fn archive_members(archive: &Path) -> Result<Vec<String>> {
    let mut child = Command::new("unzip")
        .arg("-Z1")
        .arg(archive)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(65537)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > 65536 {
        let _ = child.kill();
        let _ = child.wait();
        read?;
        return Err(Error::Invalid(
            "complete source archive inventory exceeds bound".into(),
        ));
    }
    ensure(
        child.wait()?.success(),
        "complete published ZIP source inventory unavailable; extraction capability missing",
    )?;
    let listing = String::from_utf8(bytes)
        .map_err(|_| Error::Invalid("source archive names are not UTF-8".into()))?;
    let mut files = BTreeSet::new();
    for name in listing.lines() {
        safe_path(name.trim_end_matches('/'))?;
        ensure(
            !name.starts_with('-') && !name.contains(['*', '?', '[', ']']),
            "unsupported complete source archive member",
        )?;
        if !name.ends_with('/') {
            ensure(files.insert(name.to_owned()), "duplicate archive member")?;
        }
    }
    ensure(
        !files.is_empty() && files.len() <= 16,
        "complete archive package missing or exceeds whole-source member bound",
    )?;
    Ok(files.into_iter().collect())
}

fn edition_relative<'a>(path: &'a str, version: u64) -> Result<&'a str> {
    let prefix = format!("versions/v{version}/manuscript/");
    if path.starts_with("versions/") {
        return path
            .strip_prefix(&prefix)
            .ok_or_else(|| Error::Invalid("source belongs to another published edition".into()));
    }
    Ok(path.strip_prefix("manuscript/").unwrap_or(path))
}

/// Match exact archive member coverage, without relying on current HEAD/policy.
/// A legacy child can conservatively reserve its original source, but cannot
/// attest completeness or cause another whole author for that same edition.
fn source_input(run: &Value) -> &Value {
    if run["kind"] == crate::paper_pipeline::whole::KIND {
        &run["plan"]["input"]
    } else if run["kind"] == crate::paper_pipeline::OPERATION {
        &run["identity"]["input"]
    } else {
        &run["identity"]["intake"]
    }
}

fn original_members(run: &Value) -> Result<Vec<Value>> {
    let input = source_input(run);
    if input["members"].is_array() {
        Ok(serde_json::from_value::<whole_paper::Input>(input.clone())?
            .members
            .into_iter()
            .map(|m| serde_json::to_value(m).unwrap())
            .collect())
    } else {
        Ok(vec![input["source"].clone()])
    }
}

fn archive_matches_original(
    candidate: &Value,
    run: &Value,
    origin: &RepositoryOrigin,
    archive: &Path,
    names: &[String],
) -> Result<bool> {
    let input = source_input(run);
    let version = candidate["current_version"].as_u64().unwrap_or(0);
    if !origin.contains(s(&input["repository"])) {
        return Ok(false);
    }
    let members = original_members(run)?;
    if input["members"].is_array() && members.len() != names.len() {
        return Ok(false);
    }
    for member in members {
        let Ok(relative) = edition_relative(s(&member["path"]), version) else {
            return Ok(false);
        };
        if !names
            .iter()
            .any(|n| edition_relative(n, version).is_ok_and(|p| p == relative))
            || !source_in_archive(archive, &candidate["source"]["sha256"], version, &member)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Sources for PublishedSources {
    fn candidates(&mut self) -> Result<Vec<Value>> {
        ensure(
            read(&self.stage.join("seal.json"))? == crate::publisher::seal_files(&self.stage)?,
            "ordinary source selection requires the unchanged sealed publisher stage",
        )?;
        let plan = read(&self.stage.join("plan.json"))?;
        let works = read(&self.stage.join("output/catalog/works.json"))?;
        let (selected, eligible) =
            crate::publisher::select_works(&plan["config"], &plan["allow_list"], &works["works"])?;
        let mut rows = Vec::new();
        for work in eligible {
            let mut row = selected[&work].clone();
            row["repository_name"] = plan["mapping"][&work].clone();
            if row["publication"] == "public" {
                rows.push(row);
            }
        }
        Ok(rows)
    }

    fn same_source(&mut self, candidate: &Value, run: &Value) -> Result<bool> {
        if run["published_source"].is_object() {
            return Ok(run["published_source"]
                == crate::paper_pipeline::reconcile::source_identity(candidate)?);
        }
        let (archive, names) = self.package(candidate)?;
        let candidates = discovery_candidates(
            candidate,
            &json!({(s(&candidate["work"])):candidate["repository_name"]}),
        );
        let (origin, _, _) = self.installed(
            candidates.first().ok_or_else(|| {
                Error::Dependency("published repository association missing".into())
            })?,
            false,
        )?;
        archive_matches_original(candidate, run, &origin, &archive, &names)
    }

    fn plan(&mut self, candidate: &Value) -> Result<Value> {
        let (archive, names) = self.package(candidate)?;
        ensure(names.len() == 1, "complete cross-member manuscript is outside the current ordinary single-member preparation capability; no partial source selected")?;
        let requested = discovered_repository(
            candidate,
            &json!({(s(&candidate["work"])):candidate["repository_name"]}),
        )
        .ok_or_else(|| Error::Dependency("published repository association missing".into()))?;
        let (origin, registry, head) = self.installed(&requested, true)?;
        let checkout = self.checkout(origin.current(), &head)?;
        // The existing native installed-target check validates the fixed
        // registry/environment files even with zero target rows. It plans/checks
        // installed bytes; it does not elaborate Lean or grant source admission.
        let checked = tempfile::tempdir()?;
        harness_call(
            &harness()?,
            &[
                "paper-targets",
                local_path(&checkout)?,
                &head,
                local_path(&checked.path().join("targets"))?,
            ],
        )?;
        let version = candidate["current_version"].as_u64().unwrap_or(0);
        ensure(version > 0, "current published edition missing")?;
        let mut members = Vec::new();
        for name in &names {
            let relative = edition_relative(name, version)?;
            let paths = [
                format!("versions/v{version}/manuscript/{relative}"),
                format!("manuscript/{relative}"),
                name.clone(),
            ];
            let mut found = None;
            for path in paths {
                if let Ok(bytes) =
                    whole_paper::blob(&checkout, &head, &path, whole_paper::SOURCE_LIMIT)
                {
                    let member = whole_paper::Member {
                        revision: head.clone(),
                        path,
                        sha256: sha(&bytes),
                    };
                    if source_in_archive(
                        &archive,
                        &candidate["source"]["sha256"],
                        version,
                        &serde_json::to_value(&member)?,
                    )? {
                        found = Some(member);
                        break;
                    }
                }
            }
            members.push(found.ok_or_else(|| Error::Dependency(format!(
                "complete published archive member {name} lacks an exact immutable Git manuscript binding")))?);
        }
        let input = whole_paper::Input {
            schema: whole_paper::INPUT_SCHEMA.into(),
            repository: origin.origin().into(),
            branch: s(&registry["branch"]).into(),
            base_revision: head,
            members,
            authors: arr(&candidate["authors"])
                .iter()
                .map(|a| s(&a["name"]).into())
                .collect(),
            prior_credit: serde_json::to_string(&json!({"work":candidate["work"],
                "version":candidate["current_version"],"authors":candidate["authors"],
                "doi":candidate["doi"],"concept_doi":candidate["concept_doi"],
                "license":candidate["license"],"source":candidate["source"]}))?,
        };
        // Existing validator rejects binary/UTF-8/size failures before effects.
        let run = crate::paper_pipeline::whole::plan(&checkout, &input)?;
        standalone_package(&run)?;
        Ok(run)
    }

    fn repository(&mut self, run: &Value) -> Result<PathBuf> {
        let input = &run["plan"]["input"];
        let (origin, _, _) = self.installed(s(&input["repository"]), false)?;
        // Original base/member pins stay in the run; current policy is never
        // replanned. Whole::advance alone selects subsequent published bases.
        self.checkout(origin.current(), s(&input["base_revision"]))
    }
}

/// Conservative adapter coverage, not a mathematical/source-admission rule.
/// Whole::plan already checks raw bytes/UTF-8/bounds. File-loading manuscripts
/// need a supported complete extraction/closure contract before paid selection.
pub(crate) fn standalone_package(run: &Value) -> Result<()> {
    let plan: whole_paper::Plan = serde_json::from_value(run["plan"].clone())?;
    ensure(
        plan.sources.len() == 1,
        "complete cross-member source capability missing",
    )?;
    let member = &plan.sources[0];
    let extension = Path::new(&member.member.path)
        .extension()
        .and_then(|s| s.to_str());
    ensure(
        matches!(extension, Some("tex" | "md" | "txt")),
        "readable complete manuscript format unsupported; extraction capability missing",
    )?;
    ensure(
        !matches(
            r"\\(?:input|include|subfile|import|includegraphics|bibliography|addbibresource)\b",
            &member.text,
        ) && !matches(r"!\[[^\]]*\]\([^)]*\)", &member.text),
        "complete manuscript loads other members; published dependency closure capability missing",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_registry_still_requires_protected_checker_and_both_exact_installed_workflows() {
        let revision = "a".repeat(40);
        let manifest = json!({"targets":{},"harness_revision":revision});
        let config = json!({"mathesis_repository":"fixture/core"});
        for broken in [
            "none",
            "unprotected",
            "checker",
            "missing-proof",
            "foreign-publish",
        ] {
            let mut reads = Vec::new();
            let result = protected_preparation_policy_using(
                "fixture/paper",
                "head",
                &manifest,
                &json!({"protected":broken != "unprotected"}),
                &config,
                |_| Ok(broken != "checker"),
                |repo, _, path| {
                    reads.push((repo.to_owned(), path.to_owned()));
                    if repo == "fixture/core" {
                        return Ok(Some(b"trusted __HARNESS_REVISION__".to_vec()));
                    }
                    if broken == "missing-proof" && path == WORKFLOW {
                        return Ok(None);
                    }
                    if broken == "foreign-publish" && path.ends_with("paper-publish.yml") {
                        return Ok(Some(b"foreign bytes".to_vec()));
                    }
                    Ok(Some(format!("trusted {revision}").into_bytes()))
                },
            );
            assert_eq!(result.is_ok(), broken == "none", "{broken}");
            if broken == "none" {
                assert_eq!(reads.len(), 4);
            }
            if broken == "unprotected" || broken == "checker" {
                assert!(reads.is_empty());
            }
        }
    }

    fn projection(root: &Path) -> (PublishedSources, Value) {
        let projection = root.join("output/papers/paper");
        fs::create_dir_all(&projection).unwrap();
        atomic(
            &projection.join("paper.txt"),
            b"Entire synthetic source including its proof. No research credit.",
        )
        .unwrap();
        // ZIP is the existing source archive tool boundary, not a new parser.
        assert!(Command::new("zip")
            .args(["-q", "source.archive", "paper.txt"])
            .current_dir(&projection)
            .status()
            .unwrap()
            .success());
        fs::remove_file(projection.join("paper.txt")).unwrap();
        let bytes = fs::read(projection.join("source.archive")).unwrap();
        let work = json!({"work":"fixture-work","record":"fixture-work","publication":"public",
            "license":"CC-BY-4.0","current_version":1,"repository_name":"paper",
            "authors":[{"name":"Fixture author"}],"source":{"bytes":bytes.len(),"sha256":sha(&bytes),
                "url":"/api/v1/collected-papers/fixture-work/files/source?version=1"}});
        let paper =
            json!({"work":work,"files":{"source":{"path":"source.archive","sha256":sha(&bytes)}}});
        write(&projection.join("paper.json"), &paper).unwrap();
        write(&projection.join(".mathesis/generated.json"),&json!({"generated_paths":["paper.json","source.archive"],
            "sha256":{"paper.json":sha(&fs::read(projection.join("paper.json")).unwrap()),"source.archive":sha(&bytes)}})).unwrap();
        let source = PublishedSources {
            stage: root.into(),
            config: json!({"api_base":crate::github::APP}),
            http: Http::new().unwrap(),
            checkouts: BTreeMap::new(),
        };
        (source, work)
    }

    #[test]
    fn complete_archive_facts_are_bound_to_current_work_exact_hash_length_and_all_members() {
        let temp = tempfile::tempdir().unwrap();
        let (source, work) = projection(temp.path());
        let (archive, names) = source.package(&work).unwrap();
        assert_eq!(names, vec!["paper.txt"]);
        let member = json!({"path":"versions/v1/manuscript/paper.txt",
            "sha256":sha(b"Entire synthetic source including its proof. No research credit.")});
        assert!(source_in_archive(&archive, &work["source"]["sha256"], 1, &member).unwrap());
        let mut foreign = work.clone();
        foreign["work"] = json!("foreign-work");
        assert!(source.package(&foreign).is_err());
        let mut stale = work.clone();
        stale["current_version"] = json!(2);
        assert!(source.package(&stale).is_err());
        let mut changed = work.clone();
        changed["source"]["sha256"] = json!("0".repeat(64));
        assert!(source.package(&changed).is_err());
        fs::remove_file(&archive).unwrap();
        assert!(source.package(&work).is_err());
        assert!(edition_relative("versions/v2/manuscript/proof.txt", 1).is_err());
    }

    #[test]
    fn missing_complete_proof_and_multiple_members_are_honest_preparation_gaps() {
        let plan = crate::whole_paper::tests::fixture();
        let mut run = crate::paper_pipeline::whole::start(plan.clone()).unwrap();
        assert!(standalone_package(&run).is_ok());
        run["plan"]["sources"][0]["text"] = json!("Main statement. \\input{missing-proof}");
        assert!(standalone_package(&run).is_err());
        run["plan"]["sources"] = json!([plan.sources[0], plan.sources[0]]);
        assert!(standalone_package(&run).is_err());
    }

    #[test]
    fn legacy_whole_child_and_orphan_intent_match_actual_archive_members_without_new_head_policy() {
        let temp = tempfile::tempdir().unwrap();
        let (source, work) = projection(temp.path());
        let (archive, names) = source.package(&work).unwrap();
        let mut input = crate::whole_paper::tests::fixture().input;
        input.members[0].path = "versions/v1/manuscript/paper.txt".into();
        input.members[0].sha256 =
            sha(b"Entire synthetic source including its proof. No research credit.");
        let origin = RepositoryOrigin::strict(&input.repository);
        let whole = json!({"kind":crate::paper_pipeline::whole::KIND,"plan":{"input":input}});
        let child = json!({"kind":crate::paper_pipeline::KIND,"identity":{"intake":{
            "repository":input.repository,"source":input.members[0]}}});
        let orphan = json!({"kind":crate::paper_pipeline::OPERATION,"identity":{"input":input}});
        for original in [whole.clone(), child, orphan] {
            assert!(archive_matches_original(&work, &original, &origin, &archive, &names).unwrap());
            assert!(!archive_matches_original(
                &work,
                &original,
                &RepositoryOrigin::strict("foreign/paper"),
                &archive,
                &names
            )
            .unwrap());
        }
        let mut changed = whole;
        changed["plan"]["input"]["members"][0]["sha256"] = json!("0".repeat(64));
        assert!(!archive_matches_original(&work, &changed, &origin, &archive, &names).unwrap());
        changed["plan"]["input"]["members"][0]["path"] = json!("versions/v2/manuscript/paper.txt");
        assert!(!archive_matches_original(&work, &changed, &origin, &archive, &names).unwrap());
    }
}
