//! Ordinary whole-source selection from the existing sealed publisher facts.
//! No target brief, new enrollment record, extraction or mathematical validator.
use super::*;
use crate::{paper_pipeline::reconcile::Sources, provider, whole_paper};

pub(crate) struct PublishedSources {
    stage: PathBuf,
    config: Value,
    http: Http,
    checkouts: BTreeMap<String, (tempfile::TempDir, PathBuf)>,
    source_first: bool,
}

impl PublishedSources {
    pub(crate) fn new(stage: &Path, config: Value, http: Http) -> Result<Self> {
        Ok(Self {
            stage: stage.into(),
            config,
            http: http.paper_source_reader()?,
            checkouts: BTreeMap::new(),
            source_first: false,
        })
    }

    pub(crate) fn prepare_sources(mut self) -> Self {
        self.source_first = true;
        self
    }

    fn plan_source_first(
        &mut self,
        staged: Option<(&Value, &Path)>,
        direct_root: Option<&Path>,
        requested: &str,
    ) -> Result<Value> {
        let info = location::source_repository(&self.http, requested)?;
        let current = s(&info["full_name"]);
        let branch = s(&info["default_branch"]);
        ensure(
            repository(current)
                && info["private"] == false
                && info["archived"] == false
                && info["id"].as_u64().is_some_and(|id| id > 0)
                && matches(r"^[A-Za-z0-9._/-]{1,100}$", branch)
                && !branch.starts_with('-')
                && !branch.contains(".."),
            "source preparation requires a public active repository and exact provider identity",
        )?;
        let reference = api(
            &self.http,
            current,
            &format!("branches/{}", urlpart(branch)),
        )?;
        let head = s(&reference["commit"]["sha"]);
        full_sha(head)?;
        let checkout = self.checkout(current, head)?;
        let tree = cmd(
            &["git", "rev-parse", &format!("{head}^{{tree}}")],
            Some(&checkout),
        )?;
        full_sha(&tree)?;
        ensure(
            reference["commit"]["commit"]["tree"]["sha"] == tree,
            "Git tree differs from authenticated provider branch",
        )?;
        let installed = cmd(&["git", "ls-tree", head, "--", REGISTRY], Some(&checkout))?;
        let mut targets = BTreeMap::new();
        let (origin, registry) = if installed.is_empty() {
            (RepositoryOrigin::strict(current), None)
        } else {
            let bytes = whole_paper::blob(&checkout, head, REGISTRY, CAP)?;
            let manifest: Value = serde_json::from_slice(&bytes)?;
            let continuity = raw(&self.http, current, head, CONTINUITY_PATH)?;
            let origin = location::authenticate_repository_origin_using(
                &self.http,
                requested,
                &manifest,
                &info,
                head,
                continuity.as_deref(),
            )?;
            ensure(
                object(&manifest["targets"])?.len() <= 128,
                "existing target inventory exceeds bound",
            )?;
            for id in object(&manifest["targets"])?.keys() {
                ensure(
                    matches(r"^[A-Za-z0-9_-]{1,100}$", id),
                    "invalid existing target ID",
                )?;
                targets.insert(
                    id.clone(),
                    whole_paper::blob(
                        &checkout,
                        head,
                        &format!("lean/targets/{id}/Target.lean"),
                        whole_paper::SOURCE_LIMIT,
                    )?,
                );
            }
            (
                origin,
                Some(
                    String::from_utf8(bytes)
                        .map_err(|_| Error::Invalid("registry is not UTF-8".into()))?,
                ),
            )
        };
        let direct_record;
        let direct_archive;
        let (candidate, archive_bytes) = match staged {
            Some((candidate, archive)) => (
                candidate,
                read_cap(archive, crate::source_members::ARCHIVE_LIMIT)?,
            ),
            None => {
                let paper: Value = serde_json::from_slice(&whole_paper::blob(
                    &checkout,
                    head,
                    "paper.json",
                    CAP,
                )?)?;
                let root = direct_root
                    .ok_or_else(|| Error::Invalid("published catalog root required".into()))?;
                let mapping = read(&root.join("repositories.json"))?;
                let document = read(&root.join("works.json"))?;
                let matching: Vec<_> = arr(&document["works"])
                    .iter()
                    .filter(|work| {
                        work["publication"] == "public"
                            && discovered_repository(work, &mapping)
                                .is_some_and(|repo| repo == current || repo == requested)
                    })
                    .collect();
                ensure(
                    matching.len() == 1,
                    "existing publication mapping does not uniquely bind the requested repository",
                )?;
                direct_record = matching[0].clone();
                let candidate = &direct_record;
                ensure(
                    [
                        "work",
                        "current_version",
                        "publication",
                        "license",
                        "source",
                        "authors",
                        "title",
                    ]
                    .iter()
                    .all(|field| candidate[*field] == paper["work"][*field]),
                    "Git repository record differs from existing Mathesis catalog work",
                )?;
                let (lane, detail) = crate::hosted::public_detail(
                    s(&self.config["api_base"]),
                    candidate,
                    &self.http,
                )?;
                if lane == "collection" {
                    ensure(
                        detail["authors"] == candidate["authors"]
                            && detail["source"] == candidate["source"]
                            && detail["title"] == candidate["title"]
                            && detail["lean"] == candidate["lean_source"],
                        "live Mathesis collection authors or source differs from catalog",
                    )?;
                } else {
                    ensure(
                        detail["summary"]["record"] == candidate["record"]
                            && detail["summary"]["authors"] == candidate["authors"]
                            && detail["summary"]["title"] == candidate["title"]
                            && detail["archive"]["marker"] == "public-archive-2026-11-12"
                            && detail["archive"]["licence"] == candidate["license"]
                            && detail["archive"]["source"] == candidate["source"],
                        "live public paper archive consent, authors or source differs from catalog",
                    )?;
                }
                crate::paper_pipeline::reconcile::source_identity(candidate)?;
                let version = candidate["current_version"].as_u64().unwrap();
                let (_, archive) = whole_paper::published_edition(&checkout, head, version)?;
                direct_archive = archive;
                let url = s(&candidate["source"]["url"]);
                ensure(
                    self.config["api_base"] == crate::github::APP
                        && url.starts_with("/api/v1/")
                        && !url.contains(".."),
                    "invalid published source URL",
                )?;
                ensure(
                    self.http.get(
                        &format!("{}{url}", crate::github::APP),
                        crate::source_members::ARCHIVE_LIMIT,
                    )? == direct_archive,
                    "current public archive differs from its immutable Git copy",
                )?;
                (candidate, direct_archive)
            }
        };
        ensure(
            candidate["source"]["sha256"] == sha(&archive_bytes)
                && candidate["source"]["bytes"] == archive_bytes.len(),
            "published source archive digest and length differ",
        )?;
        // Staged and direct work both require the immutable, already-published
        // edition in the actual owning Git tree.
        let edition = candidate["current_version"]
            .as_u64()
            .ok_or_else(|| Error::Invalid("published edition missing".into()))?;
        let (published_bytes, pinned_archive) =
            whole_paper::published_edition(&checkout, head, edition)?;
        let published: Value = serde_json::from_slice(&published_bytes)?;
        ensure(
            [
                "work",
                "current_version",
                "publication",
                "license",
                "source",
                "authors",
                "title",
            ]
            .iter()
            .all(|field| candidate[*field] == published["work"][*field]),
            "Git versioned publication record differs from selected edition",
        )?;
        ensure(
            pinned_archive == archive_bytes,
            "Git published archive differs from selected source archive",
        )?;
        let package = crate::source_members::parse(&archive_bytes).ok();
        let version = candidate["current_version"]
            .as_u64()
            .ok_or_else(|| Error::Invalid("published edition missing".into()))?;
        let mut members = BTreeMap::new();
        let mut sources = BTreeMap::new();
        let mut pdf_reading = None;
        if let Some(package) = &package {
            for (name, bytes) in &package.members {
                let relative = edition_relative(name, version)?;
                let mut paths = vec![
                    crate::source_members::published_path(name, version)?,
                    format!("versions/v{version}/manuscript/{relative}"),
                    format!("manuscript/{relative}"),
                    name.clone(),
                ];
                if package.format == "tex" {
                    let legacy = crate::source_members::LEGACY_TEX_MEMBER;
                    paths.extend([
                        crate::source_members::published_path(legacy, version)?,
                        format!("manuscript/{legacy}"),
                        legacy.into(),
                    ]);
                }
                let path = paths.into_iter().find(|path| whole_paper::blob(&checkout, head, path, whole_paper::SOURCE_LIMIT).is_ok_and(|actual| &actual == bytes)).ok_or_else(|| Error::Dependency(format!("complete published archive member {name} lacks an exact immutable Git manuscript binding")))?;
                ensure(
                    sources.insert(path.clone(), bytes.clone()).is_none(),
                    "duplicate manuscript member Git binding",
                )?;
                members.insert(
                    name.clone(),
                    whole_paper::Member {
                        revision: head.into(),
                        path,
                        sha256: sha(bytes),
                    },
                );
            }
        } else {
            let (reading, text) = crate::source_reading::official(
                &self.http,
                s(&self.config["api_base"]),
                candidate,
                &checkout,
                head,
            )?;
            sources.insert(reading.text_member.path.clone(), text);
            pdf_reading = Some(reading);
        }
        let mut prior_credit = json!({"work":candidate["work"], "version":candidate["current_version"], "authors":candidate["authors"], "doi":candidate["doi"], "concept_doi":candidate["concept_doi"],"license":candidate["license"], "source":candidate["source"]});
        if let Some(reading) = &pdf_reading {
            prior_credit["derived_pdf_reading"] = json!({"protocol":crate::source_reading::PROTOCOL,"basis":"published_pdf_text","receipt_sha256":reading.receipt_sha256,"pdf":reading.pdf_member,"pdf_url":reading.receipt["pdf_url"],"limitations":reading.receipt["limitations"]});
        }
        let input = whole_paper::Input {
            schema: whole_paper::INPUT_SCHEMA.into(),
            repository: origin.origin().into(),
            branch: branch.into(),
            base_revision: head.into(),
            members: pdf_reading.as_ref().map_or_else(
                || members.values().cloned().collect(),
                |reading| vec![reading.text_member.clone()],
            ),
            authors: arr(&candidate["authors"])
                .iter()
                .map(|a| s(&a["name"]).into())
                .collect(),
            prior_credit: serde_json::to_string(&prior_credit)?,
        };
        let mut prior_index = Vec::new();
        let mut prior_targets = Vec::new();
        let mut prior_gaps = Vec::new();
        let feed_document = if staged.is_some() {
            for path in glob::glob(&format!(
                "{}/output/formalization/index/papers/*.json",
                self.stage.display()
            ))
            .map_err(|e| Error::Invalid(e.to_string()))?
            {
                let row = read(&path.map_err(|e| Error::Invalid(e.to_string()))?)?;
                if row["work"] == candidate["work"] {
                    prior_index.push(row);
                }
            }
            Some(feed::read(&self.stage.join("output/site").join(FEED))?)
        } else {
            let public_snapshot = self.http.json(
                &format!("{}/api/v1/formalization-requests", crate::github::APP),
                feed::MAX_BYTES,
            );
            match public_snapshot {
                Ok(snapshot) if snapshot["requests"].is_array() => prior_index.extend(arr(&snapshot["requests"]).iter().filter(|row|row["work"] == candidate["work"] || row["source_work"] == candidate["work"]).cloned()),
                Ok(_) => prior_gaps.push("Current public formalization request snapshot has no request inventory"),
                Err(_) => prior_gaps.push("Current public formalization request snapshot unavailable within the read bound"),
            }
            match self.http.json(
                &format!("{}/{}", crate::github::SITE, FEED),
                feed::MAX_BYTES,
            ) {
                Ok(document) => Some(document),
                Err(_) => {
                    prior_gaps
                        .push("Current public paper target feed unavailable within the read bound");
                    None
                }
            }
        };
        if let Some(document) = &feed_document {
            let published_feed = feed::Feed::new(document)?;
            for row in published_feed.rows() {
                if row["repository_url"] == format!("https://github.com/{current}")
                    || s(&row["identity"]).starts_with(&format!("{}/", origin.origin()))
                {
                    prior_targets.push(
                        published_feed
                            .target(s(&row["identity"]))?
                            .expect("selected row exists"),
                    );
                }
            }
        }
        let reported_lean = match candidate["lean_source"].is_object() {
            true => match reported_lean_source(&self.http, &candidate["lean_source"]) {
                Ok(evidence) => evidence,
                Err(_) => {
                    prior_gaps.push("Published Lean source link could not be read at its reported immutable revision");
                    Value::Null
                }
            },
            false => Value::Null,
        };
        let profile_name = match registry.as_deref() {
            Some(registry)
                if !arr(&serde_json::from_str::<Value>(registry)?["environment"]["libraries"])
                    .is_empty() =>
            {
                "trureturing"
            }
            _ => "mathlib",
        };
        let profile = preparation("paper-preparation-profile", json!({"profile":profile_name}))?;
        let context = whole_paper::SourcePreparation {
            work: candidate.clone(),
            repository_id: info["id"].as_u64().unwrap(),
            current_repository: current.into(),
            tree,
            archive_format: package.as_ref().map_or_else(
                || {
                    if archive_bytes.starts_with(b"%PDF-") {
                        "pdf"
                    } else {
                        "opaque"
                    }
                    .into()
                },
                |package| package.format.into(),
            ),
            member_kinds: if let Some(reading) = &pdf_reading {
                BTreeMap::from([(
                    reading.text_member.path.clone(),
                    "published_pdf_text".into(),
                )])
            } else {
                members
                    .keys()
                    .map(|name| (name.clone(), whole_paper::member_kind(name).into()))
                    .collect()
            },
            pdf_reading,
            archive_members: members,
            registry_original_utf8: registry,
            profile,
            prior_formalization: json!({"coverage":"unknown", "published_index":prior_index,"published_targets":prior_targets,"coverage_gaps":prior_gaps,"lean_source":candidate["lean_source"],"reported_lean_source":reported_lean}),
        };
        let mut run = crate::paper_pipeline::whole::start(whole_paper::source_first_plan(
            &input,
            &sources,
            &targets,
            context,
            &crate::paper_pipeline::resources(),
        )?)?;
        run["published_source"] = crate::paper_pipeline::reconcile::source_identity(candidate)?;
        Ok(run)
    }

    pub(crate) fn direct_plan(root: &Path, config: Value, requested: &str) -> Result<Value> {
        Self::new(Path::new(""), config, Http::new()?)?.plan_source_first(
            None,
            Some(root),
            requested,
        )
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
        let names = if self.source_first {
            // A binary/opaque package can proceed only through Core's official
            // cached PDF derivative in plan_source_first, never local extraction.
            crate::source_members::read(&archive)
                .map(|package| package.members.into_keys().collect())
                .unwrap_or_default()
        } else {
            archive_members(&archive)?
        };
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

/// Read the exact reported public Lean source as untrusted mathematical evidence.
/// No compilation, correspondence certificate or credit is inferred.
fn reported_lean_source(http: &Http, descriptor: &Value) -> Result<Value> {
    let url = url::Url::parse(s(&descriptor["url"]))
        .map_err(|_| Error::Invalid("invalid reported Lean URL".into()))?;
    ensure(
        url.scheme() == "https"
            && url.host_str() == Some("github.com")
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && url.query().is_none(),
        "unsupported reported Lean URL",
    )?;
    let segments: Vec<_> = url
        .path_segments()
        .ok_or_else(|| Error::Invalid("missing reported Lean path".into()))?
        .collect();
    ensure(
        segments.len() >= 5 && segments[2] == "blob" && segments[3] == s(&descriptor["revision"]),
        "reported Lean URL differs from its revision",
    )?;
    full_sha(segments[3])?;
    let repo = format!("{}/{}", segments[0], segments[1]);
    let path = segments[4..].join("/");
    ensure(
        repository(&repo) && path.ends_with(".lean"),
        "invalid reported Lean repository or file",
    )?;
    safe_path(&path)?;
    let bytes = public_get(
        http,
        &format!(
            "https://raw.githubusercontent.com/{repo}/{}/{}",
            segments[3],
            path_url(&path)
        ),
        whole_paper::SOURCE_LIMIT,
    )?
    .ok_or_else(|| Error::Dependency("reported Lean source absent".into()))?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| Error::Invalid("reported Lean source is not UTF-8".into()))?;
    Ok(
        json!({"descriptor":descriptor,"repository":repo,"revision":segments[3],"path":path,"sha256":sha(&bytes),"bytes":bytes.len(),"text":text,"scope":"source_reported_not_independently_verified","proof_credit":false}),
    )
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

/// Read the original scope without relying on current HEAD/policy. A legacy
/// subset reserves the edition against reauthoring; it does not gain coverage.
fn source_input(run: &Value) -> &Value {
    if run["kind"] == crate::paper_pipeline::whole::KIND {
        &run["plan"]["input"]
    } else if run["kind"] == crate::paper_pipeline::OPERATION {
        &run["identity"]["input"]
    } else {
        &run["identity"]["intake"]
    }
}

/// Reserve the exact edition for legacy jobs even when a renamed origin or
/// partial package cannot support a newly generated source-first key.
pub(crate) fn reserved_by(planned: &Value, original: &Value) -> Result<bool> {
    if original["published_source"].is_object() {
        return Ok(original["published_source"] == planned["published_source"]);
    }
    if !matches!(
        s(&original["kind"]),
        crate::paper_pipeline::KIND
            | crate::paper_pipeline::whole::KIND
            | crate::paper_pipeline::OPERATION
    ) {
        return Ok(false);
    }
    let original_repository = s(&source_input(original)["repository"]);
    if original_repository != s(&planned["plan"]["input"]["repository"])
        && original_repository != s(&planned["plan"]["source_preparation"]["current_repository"])
    {
        return Ok(false);
    }
    let context = &planned["plan"]["source_preparation"];
    let version = planned["published_source"]["version"]
        .as_u64()
        .ok_or_else(|| Error::Invalid("published version missing".into()))?;
    let members = object(&context["archive_members"])?;
    let originals = original_members(original)?;
    Ok(!originals.is_empty()
        && originals.iter().all(|member| {
            edition_relative(s(&member["path"]), version).is_ok_and(|relative| {
                members.iter().any(|(name, known)| {
                    edition_relative(name, version).is_ok_and(|path| {
                        crate::source_members::same_member_name(
                            s(&context["archive_format"]),
                            path,
                            relative,
                        )
                    }) && member["sha256"] == known["sha256"]
                })
            })
        }))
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
    ensure(!members.is_empty(), "original source scope missing")?;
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

fn legacy_source_match(
    candidate: &Value,
    run: &Value,
    origin: &RepositoryOrigin,
    archive: &Path,
    names: &[String],
) -> Result<bool> {
    if !archive_matches_original(candidate, run, origin, archive, names)? {
        return Ok(false);
    }
    let count = original_members(run)?.len();
    ensure(count == names.len(), format!(
        "Original scoped job {} matches this immutable published edition but covers {count} of {} archive members. Retain its original key/input/policy/backend/workspace/requests/receipts; the saved scope cannot be extended by replanning. Complete package coverage remains a gap; no replacement author is admitted.",
        s(&run["key"]), names.len()))?;
    Ok(true)
}

impl Sources for PublishedSources {
    fn source_first(&self) -> bool {
        self.source_first
    }
    fn owner_preparation_history(
        &self,
        prepared: &Value,
        admitted: &Value,
        metadata: &Value,
        required_head: Option<&str>,
    ) -> Result<Option<String>> {
        source_admission::preceding_preparation(
            &self.http,
            prepared,
            admitted,
            metadata,
            required_head,
        )
    }

    fn owner_base(&mut self, requested: &str) -> Result<crate::paper_pipeline::OwnerBase> {
        // Independent owner-staging uses the current strict owner route. A
        // renamed or incomplete policy needs the existing owner maintenance.
        let (origin, registry, revision) = self.installed(requested, true)?;
        let current = origin.current();
        ensure(
            current == requested,
            "owner handoff requires the current authenticated source repository",
        )?;
        let info = location::source_repository(&self.http, current)?;
        let branch = s(&registry["branch"]);
        let reference = api(
            &self.http,
            current,
            &format!("branches/{}", urlpart(branch)),
        )?;
        let provider_id = info["id"]
            .as_u64()
            .filter(|id| *id > 0)
            .ok_or_else(|| Error::Invalid("owner repository provider ID missing".into()))?;
        let tree = s(&reference["commit"]["commit"]["tree"]["sha"]);
        full_sha(tree)?;
        ensure(
            info["full_name"] == current
                && info["private"] == false
                && info["archived"] == false
                && reference["protected"] == true
                && reference["commit"]["sha"] == revision,
            "owner protected repository changed during validation",
        )?;
        let work = tempfile::tempdir()?;
        let checkout = work.path().join("owner");
        crate::content::checkout(current, &checkout, Some(&revision))?;
        run(
            &[
                "git".into(),
                "checkout".into(),
                "-B".into(),
                branch.into(),
                revision.clone(),
            ],
            Some(&checkout),
        )?;
        let checker = s(&registry["harness_revision"]).to_owned();
        self.checkouts.insert(
            format!("owner:{current}@{revision}"),
            (work, checkout.clone()),
        );
        Ok(crate::paper_pipeline::OwnerBase {
            checkout,
            provider_id,
            revision,
            tree: tree.into(),
            checker,
        })
    }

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
        if self.source_first {
            let package = crate::source_members::read(&archive)?;
            let version = candidate["current_version"].as_u64().unwrap_or(0);
            let members = original_members(run)?;
            if members.is_empty()
                || members.iter().any(|member| {
                    let relative = edition_relative(s(&member["path"]), version);
                    !relative.is_ok_and(|relative| {
                        package.members.iter().any(|(name, bytes)| {
                            edition_relative(name, version).is_ok_and(|path| {
                                crate::source_members::same_member_name(
                                    package.format,
                                    path,
                                    relative,
                                )
                            }) && member["sha256"] == sha(bytes)
                        })
                    })
                })
            {
                return Ok(false);
            }
            // Potential legacy matches are rare. Preserve their scope before
            // any new paid intent, including old partial source selections.
            let requested = candidates.first().ok_or_else(|| {
                Error::Dependency("published repository association missing".into())
            })?;
            let info = location::source_repository(&self.http, requested)?;
            let original = s(&source_input(run)["repository"]);
            if original != requested && original != s(&info["full_name"]) {
                let (origin, _, _) = self.installed(requested, false)?;
                if !origin.contains(original) {
                    return Ok(false);
                }
            }
            ensure(members.len() == names.len(), format!("Original job {} already reserves this edition and audited {} of {} archive members; retain its immutable evidence and record partial coverage.",s(&run["key"]),members.len(),names.len()))?;
            return Ok(true);
        }
        let (origin, _, _) = self.installed(
            candidates.first().ok_or_else(|| {
                Error::Dependency("published repository association missing".into())
            })?,
            false,
        )?;
        legacy_source_match(candidate, run, &origin, &archive, &names)
    }

    fn plan(&mut self, candidate: &Value) -> Result<Value> {
        let (archive, names) = self.package(candidate)?;
        let requested = discovered_repository(
            candidate,
            &json!({(s(&candidate["work"])):candidate["repository_name"]}),
        )
        .ok_or_else(|| Error::Dependency("published repository association missing".into()))?;
        if self.source_first {
            return self.plan_source_first(Some((candidate, &archive)), None, &requested);
        }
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
        let input = published_input(
            &checkout, candidate, &origin, &registry, &head, &archive, &names,
        )?;
        // Existing validator rejects binary/UTF-8/size failures before effects.
        let run = crate::paper_pipeline::whole::plan(&checkout, &input)?;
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

fn published_input(
    checkout: &Path,
    candidate: &Value,
    origin: &RepositoryOrigin,
    registry: &Value,
    head: &str,
    archive: &Path,
    names: &[String],
) -> Result<whole_paper::Input> {
    let version = candidate["current_version"].as_u64().unwrap_or(0);
    ensure(version > 0, "current published edition missing")?;
    let mut members = Vec::new();
    for name in names {
        let relative = edition_relative(name, version)?;
        let paths = [
            crate::source_members::published_path(name, version)?,
            format!("versions/v{version}/manuscript/{relative}"),
            format!("manuscript/{relative}"),
            name.clone(),
        ];
        let mut found = None;
        for path in paths {
            if let Ok(bytes) = whole_paper::blob(checkout, head, &path, whole_paper::SOURCE_LIMIT) {
                let member = whole_paper::Member {
                    revision: head.into(),
                    path,
                    sha256: sha(&bytes),
                };
                if source_in_archive(
                    archive,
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
        base_revision: head.into(),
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
    Ok(input)
}

#[cfg(test)]
pub(crate) mod published_tests;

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
            source_first: false,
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
