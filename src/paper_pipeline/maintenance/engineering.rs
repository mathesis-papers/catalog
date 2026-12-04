//! Operator-selected first installation in an existing paper repository.
use super::*;
use crate::{
    doi::Fetch,
    github::State,
    paper_harness::{actions_policy, foundation, protection},
};

const SCHEMA: &str = "mathesis.paper-engineering.v2";
const COLLECTION_SCHEMA: &str = "mathesis.paper-engineering.v3";
const HOST: &str = ".github/workflows/layer-mathesis-check.yml";
const NATIVE: &str = ".github/workflows/paper-proof.yml";
const PAGES: &str = ".github/workflows/pages.yml";

/// A collection has no book host to check. Authenticate its existing ownership
/// and Pages bytes instead; the installed native workflow remains mandatory.
/// This is never a fallback for an existing host or an earlier enrollment.
fn collection_host(
    api: &mut dyn Api,
    name: &str,
    base: &State,
    work: &Value,
    installed: &BTreeMap<String, Vec<u8>>,
) -> Result<Value> {
    ensure(
        base.entries.keys().all(|path| {
            let lower = path.to_ascii_lowercase();
            ![
                HOST,
                "site.toml",
                ".mathesis/book.json",
                ".mathesis/paper-harness-bootstrap.json",
                protection::MARKER,
                actions_policy::MARKER,
            ]
            .contains(&lower.as_str())
                && ![".chrono-harness", "books", "docs/layer-mathesis"]
                    .iter()
                    .any(|prefix| lower == *prefix || lower.starts_with(&format!("{prefix}/")))
                && (!(lower == "lean" || lower.starts_with("lean/"))
                    || installed.contains_key(path))
        }),
        "collection enrollment cannot replace an existing host, book or proof environment",
    )?;
    let marker_bytes = read_blob(api, name, base, crate::collection::MARKER)?;
    let marker: Value = serde_json::from_slice(&marker_bytes)?;
    ensure(
        marker["schema"] == crate::collection::SCHEMA
            && marker["work"] == work["work"]
            && marker["version"] == work["current_version"],
        "collection ownership differs from the selected public edition",
    )?;
    let paper: Value = serde_json::from_slice(&read_blob(api, name, base, "paper.json")?)?;
    let mut paths = vec!["paper.json".to_owned(), PAGES.to_owned()];
    for kind in ["pdf", "source"] {
        paths.push(
            paper["files"][kind]["original_path"]
                .as_str()
                .or_else(|| paper["files"][kind]["path"].as_str())
                .ok_or_else(|| Error::Invalid("collection asset path missing".into()))?
                .to_owned(),
        );
    }
    for path in paths {
        let bytes = read_blob(api, name, base, &path)?;
        ensure(
            marker["git_blobs"][&path] == blob_sha(&bytes)
                && marker["sha256"][&path] == sha(&bytes),
            "collection ownership does not bind its original paper and Pages workflow",
        )?;
    }
    Ok(json!({"marker_sha256":sha(&marker_bytes),"pages":base.entries[PAGES]}))
}

fn check_host(
    api: &mut dyn Api,
    name: &str,
    base: &State,
    state: &Value,
    installed: &BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let intent = &state["intent"];
    if state["schema"] == COLLECTION_SCHEMA {
        ensure(
            intent["host_kind"] == "collection"
                && intent["host_sha256"].is_null()
                && collection_host(api, name, base, &intent["work"], installed)?
                    == intent["collection_host"],
            "original collection host changed",
        )
    } else {
        ensure(
            state["schema"] == SCHEMA
                && sha(&read_blob(api, name, base, HOST)?) == intent["host_sha256"],
            "current owner host workflow differs from original admitted workflow",
        )
    }
}

fn original_files(
    api: &mut dyn Api,
    name: &str,
    base: &State,
    work: &Value,
    public: &dyn Fetch,
) -> Result<()> {
    let paper: Value = serde_json::from_slice(&read_blob(api, name, base, "paper.json")?)?;
    ensure(
        [
            "work",
            "current_version",
            "publication",
            "license",
            "authors",
            "title",
            "source",
            "pdf",
        ]
        .iter()
        .all(|field| paper["work"][*field] == work[*field]),
        "owner manuscript differs from selected public edition",
    )?;
    let (_, descriptor) = whole::publication::current_source(work, public)?.ok_or_else(|| {
        Error::Invalid("selected manuscript is no longer public and current".into())
    })?;
    let url = s(&descriptor["url"]);
    ensure(
        url.starts_with("/api/v1/") && !url.contains(".."),
        "invalid public archive URL",
    )?;
    let public_archive = public.fetch(
        &format!("{}{url}", crate::github::APP),
        crate::source_members::ARCHIVE_LIMIT,
    )?;
    ensure(
        sha(&public_archive) == descriptor["sha256"] && public_archive.len() == descriptor["bytes"],
        "public archive bytes differ",
    )?;
    for kind in ["source", "pdf"] {
        let descriptor = &paper["files"][kind];
        let path = descriptor["original_path"]
            .as_str()
            .or_else(|| descriptor["path"].as_str())
            .ok_or_else(|| Error::Invalid("published asset path missing".into()))?;
        let bytes = read_blob(api, name, base, path)?;
        ensure(
            sha(&bytes) == work[kind]["sha256"]
                && descriptor["sha256"] == work[kind]["sha256"]
                && bytes.len() == work[kind]["bytes"],
            "owner manuscript asset differs from public edition",
        )?;
        if kind == "source" {
            ensure(
                bytes == public_archive,
                "owner archive differs from exact public bytes",
            )?;
        }
    }
    Ok(())
}

fn read_blob(api: &mut dyn Api, name: &str, base: &State, path: &str) -> Result<Vec<u8>> {
    safe_path(path)?;
    let row = base
        .entries
        .get(path)
        .ok_or_else(|| Error::Invalid(format!("missing owner asset {path}")))?;
    ensure(
        row["type"] == "blob" && row["mode"] == "100644",
        "owner asset is not an ordinary file",
    )?;
    let bytes = api.blob(name, row)?;
    ensure(
        bytes.len() <= 32 * 1024 * 1024 && blob_sha(&bytes) == row["sha"],
        "owner asset size or Git digest differs",
    )?;
    Ok(bytes)
}

fn trusted_host(
    api: &mut dyn Api,
    name: &str,
    base: &State,
    template: &str,
    public: &dyn Fetch,
) -> Result<String> {
    full_sha(template)?;
    let expected = public.fetch(&format!("https://raw.githubusercontent.com/the-omega-institute/mathesis-paper-template/{template}/{HOST}"), 512*1024)?;
    ensure(
        !expected.is_empty() && read_blob(api, name, base, HOST)? == expected,
        "existing host workflow differs from the admitted template pin",
    )?;
    Ok(sha(&expected))
}

fn repository(api: &mut dyn Api, name: &str, id: u64) -> Result<Value> {
    let metadata = api
        .repo(name, false)?
        .ok_or_else(|| Error::Retryable("owner repository unavailable".into()))?;
    ensure(
        metadata["id"] == id
            && metadata["full_name"] == format!("{}/{name}", crate::github::ORG)
            && metadata["private"] == false
            && metadata["archived"] == false
            && metadata["default_branch"] == "main",
        "existing public owner repository identity changed",
    )?;
    Ok(metadata)
}

fn packet(files: &BTreeMap<String, Vec<u8>>) -> Value {
    json!(files
        .iter()
        .map(|(path, bytes)| (
            path.clone(),
            json!({"sha256":sha(bytes),"base64":b64(bytes)})
        ))
        .collect::<BTreeMap<_, _>>())
}

fn no_collisions(base: &State, files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    ensure(
        base.entries.keys().all(|path| {
            let normalized = path.to_ascii_lowercase();
            normalized != "lean"
                && !normalized.starts_with("lean/")
                && files.keys().all(|name| {
                    let name = name.to_ascii_lowercase();
                    normalized != name
                        && !normalized.starts_with(&format!("{name}/"))
                        && !name.starts_with(&format!("{normalized}/"))
                })
        }),
        "existing proof/Lean files or collisions require separate owner maintenance",
    )
}

pub(crate) fn run(
    root: &Path,
    work_id: &str,
    repository_id: u64,
    version: u64,
    action: &str,
    apply: bool,
    api: &mut dyn Api,
    public: &dyn Fetch,
) -> Result<Value> {
    ensure(
        repository_id > 0 && version > 0,
        "positive owner repository ID and edition required",
    )?;
    ensure(
        matches!(action, "prepare" | "propose" | "complete" | "status"),
        "unknown paper-engineering action",
    )?;
    ensure(
        action == "status" || apply,
        "paper engineering state and owner actions require --apply",
    )?;
    let mapping = read(&root.join("repositories.json"))?;
    let name = s(&mapping[work_id]);
    ensure(
        matches(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$", name),
        "selected work has no existing owner mapping",
    )?;
    let config = read(&root.join("publisher.json"))?;
    let allowed = read(&root.join("publish.json"))?;
    let works = read(&root.join("works.json"))?;
    let (works, eligible) = crate::publisher::select_works(&config, &allowed, &works["works"])?;
    ensure(
        eligible.iter().any(|id| id == work_id),
        "work is not in the selected publication scope",
    )?;
    let work = works
        .get(work_id)
        .ok_or_else(|| Error::Invalid("selected public work unavailable".into()))?;
    ensure(
        work["current_version"] == version
            && work["publication"] == "public"
            && work["license"] == "CC-BY-4.0",
        "selected edition is no longer eligible",
    )?;
    let checker = s(&config["mathesis_commit"]);
    full_sha(checker)?;
    let mut ledger = Ledger::new(api, "production-state")?;
    repository(ledger.api, name, repository_id)?;
    let mut state = match ledger.engineering(repository_id)? {
        Some(state) => state,
        None if action == "prepare" => {
            let base = ledger.api.state(name)?;
            ensure(base.branch == "main", "owner default branch differs")?;
            original_files(ledger.api, name, &base, work, public)?;
            let repo = format!("{}/{name}", crate::github::ORG);
            let files = foundation(&repo, checker)?;
            no_collisions(&base, &files)?;
            // New enrollment uses the host's admitted existing owner layout.
            // Existing registered hosts require their own additive registrations.
            let files = owner_files(ledger.api, name, &base, &config, files, public)?;
            let collection = if base.entries.contains_key(HOST) {
                None
            } else {
                Some(collection_host(
                    ledger.api,
                    name,
                    &base,
                    work,
                    &BTreeMap::new(),
                )?)
            };
            let host_sha256 = if collection.is_none() {
                Some(trusted_host(
                    ledger.api,
                    name,
                    &base,
                    s(&config["template_commit"]),
                    public,
                )?)
            } else {
                None
            };
            let actor = ledger.api.publisher_app_actor()?;
            ensure(actor > 0, "missing publisher App identity")?;
            let rules = protection::desired(actor);
            protection::existing(ledger.api, name, &rules)?;
            actions_policy::existing(ledger.api, name)?;
            let mut intent = json!({"work":work,"repository_id":repository_id,"repo":repo,"branch":"main",
                "base":base.parent,"tree":base.tree,"checker":checker,"template_commit":config["template_commit"],"files":packet(&files),"host_sha256":host_sha256,
                "app_actor":actor,"rules":rules,"actions":actions_policy::desired()});
            let schema = if let Some(binding) = collection {
                intent["host_kind"] = json!("collection");
                intent["collection_host"] = binding;
                COLLECTION_SCHEMA
            } else {
                SCHEMA
            };
            let state = json!({"schema":schema,"key":digest(&intent),"intent":intent,"phase":"prepared","proof_credit":false});
            ledger.save_engineering(repository_id, &state)?;
            state
        }
        None => {
            return Err(Error::Invalid(
                "original enrollment missing; prepare this selected work first".into(),
            ))
        }
    };
    let intent = state["intent"].clone();
    ensure(
        (state["schema"] == SCHEMA || state["schema"] == COLLECTION_SCHEMA)
            && state["key"] == digest(&intent)
            && state["proof_credit"] == false
            && intent["repository_id"] == repository_id
            && [
                "work",
                "current_version",
                "publication",
                "license",
                "authors",
                "title",
                "source",
                "pdf",
            ]
            .iter()
            .all(|field| intent["work"][*field] == work[*field])
            && intent["repo"] == format!("{}/{name}", crate::github::ORG)
            && intent["checker"] == checker
            && intent["template_commit"] == config["template_commit"],
        "original engineering intent differs from the selected work or admitted pin",
    )?;
    let repo = s(&intent["repo"]);
    let prefix = format!("/repos/{repo}");
    let base = s(&intent["base"]);
    let (base_tree, base_entries) = tree(ledger.api, &prefix, base)?;
    ensure(
        base_tree == intent["tree"],
        "owner original Git tree changed",
    )?;
    let native = foundation(repo, checker)?;
    let files: BTreeMap<_, _> = object(&intent["files"])?
        .iter()
        .map(|(path, entry)| {
            let bytes = unb64(s(&entry["base64"]))?;
            ensure(
                bytes.len() <= 8 * 1024 * 1024 && sha(&bytes) == entry["sha256"],
                "stored engineering file differs",
            )?;
            Ok((path.clone(), bytes))
        })
        .collect::<Result<_>>()?;
    ensure(
        native
            .iter()
            .all(|(path, bytes)| files.get(path) == Some(bytes)),
        "original installer bytes differ",
    )?;
    let original = state_at(base, &base_tree, &base_entries);
    no_collisions(&original, &native)?;
    ensure(
        owner_files(ledger.api, name, &original, &config, native.clone(), public)? == files,
        "original installation overlay differs from the admitted host ownership",
    )?;
    if state["schema"] == SCHEMA {
        ensure(
            trusted_host(
                ledger.api,
                name,
                &original,
                s(&intent["template_commit"]),
                public,
            )? == intent["host_sha256"],
            "original host workflow differs",
        )?;
    }
    check_host(ledger.api, name, &original, &state, &BTreeMap::new())?;
    let actor = intent["app_actor"]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or_else(|| Error::Invalid("saved App identity missing".into()))?;
    ensure(
        intent["rules"] == protection::desired(actor)
            && intent["actions"] == actions_policy::desired(),
        "saved settings intent differs",
    )?;
    if matches!(action, "prepare" | "status") || state["phase"] == "installed" {
        return Ok(state);
    }
    let reference = ledger.api.state(name)?;
    original_files(ledger.api, name, &reference, work, public)?;
    check_host(ledger.api, name, &reference, &state, &files)?;
    let branch = format!("mathesis/enroll-{}", &s(&state["key"])[..32]);
    let pulls_path = format!(
        "pulls?state=all&head={}:{}&per_page=100",
        crate::github::ORG,
        branch
    );
    let pulls = call(ledger.api, "GET", &prefix, &pulls_path, None, false)?
        .ok_or_else(|| Error::Retryable("owner PR inventory unavailable".into()))?;
    ensure(
        pulls.is_array() && arr(&pulls).len() <= 1,
        "ambiguous original owner installation PR",
    )?;
    if let Some(pr) = arr(&pulls).first() {
        check_pr(&state, pr, &branch, repo, repository_id)?;
        let head = s(&state["head"]);
        ensure(
            tree(ledger.api, &prefix, head)?.1 == expected(&base_entries, &files),
            "owner installation head changed",
        )?;
        if state["pull"].is_null() {
            state["pull"] = pr["number"].clone();
            ledger.save_engineering(repository_id, &state)?;
        }
        if action == "propose" || pr["state"] != "closed" {
            state["phase"] = json!(if pr["state"] == "open" {
                "awaiting_owner_merge"
            } else if pr["merged_at"].is_null() {
                "closed_unmerged"
            } else {
                "awaiting_owner_readback"
            });
            ledger.save_engineering(repository_id, &state)?;
            return Ok(state);
        }
        complete(
            &mut ledger,
            &mut state,
            &reference,
            &prefix,
            name,
            repository_id,
            &base_entries,
            &files,
        )?;
        return Ok(state);
    }
    ensure(
        action == "propose" && state["pull_attempted"] != true && state["pull"].is_null(),
        "original owner installation PR unavailable; recover the same handle",
    )?;
    ensure(
        reference.parent == base && reference.tree == base_tree,
        "owner base advanced; preserve original enrollment",
    )?;
    let checked = owner_files(ledger.api, name, &reference, &config, native, public)?;
    ensure(
        checked == files,
        "original installation overlay differs from checked ownership",
    )?;
    no_collisions(
        &reference,
        &files
            .iter()
            .filter(|(path, _)| !reference.entries.contains_key(*path))
            .map(|(path, bytes)| (path.clone(), bytes.clone()))
            .collect(),
    )?;
    let reference_path = format!("git/ref/heads/{branch}");
    if let Some(reference) = call(ledger.api, "GET", &prefix, &reference_path, None, true)? {
        ensure(
            state["branch_attempted"] == true && reference["object"]["sha"] == state["head"],
            "original owner enrollment branch differs",
        )?;
    } else {
        ensure(
            state["branch_attempted"] != true,
            "original owner branch creation remains uncertain",
        )?;
        let head = commit_files(
            ledger.api,
            &prefix,
            &[base],
            &base_tree,
            &files,
            "Install existing paper proof contribution harness",
        )?;
        ensure(
            tree(ledger.api, &prefix, &head)?.1 == expected(&base_entries, &files),
            "new owner installation tree differs",
        )?;
        state["head"] = json!(head);
        state["branch_attempted"] = json!(true);
        ledger.save_engineering(repository_id, &state)?;
        call(
            ledger.api,
            "POST",
            &prefix,
            "git/refs",
            Some(&json!({"ref":format!("refs/heads/{branch}"),"sha":head})),
            false,
        )?;
    }
    let head = s(&state["head"]);
    ensure(
        tree(ledger.api, &prefix, head)?.1 == expected(&base_entries, &files),
        "owner branch contains unrelated edits",
    )?;
    state["pull_attempted"] = json!(true);
    ledger.save_engineering(repository_id, &state)?;
    let admission = if state["schema"] == COLLECTION_SCHEMA {
        "The existing collection, original manuscript and Pages workflow remain unchanged. A human owner must merge this exact additive tree; completion then requires real native proof acceptance/rejection checks on the authenticated merge before establishing proof policies."
    } else {
        "The existing host consistency checks and human owner merge admit the engineering files."
    };
    let body = format!("Install the exact pinned empty paper proof environment. {admission} Owner completion will verify the exact protected default branch and native workflow execution, and establish the repository-local Mathesis proof and Actions policies.\n\n<!-- mathesis-paper-engineering:{} -->", s(&state["key"]));
    let pr = call(ledger.api,"POST",&prefix,"pulls",Some(&json!({"title":"Install the paper proof contribution harness","head":branch,"base":"main","draft":false,"body":body})),false)?
        .ok_or_else(||Error::Uncertain("owner installation PR response unavailable".into()))?;
    check_pr(&state, &pr, &branch, repo, repository_id)?;
    state["pull"] = pr["number"].clone();
    state["phase"] = json!("awaiting_owner_merge");
    ledger.save_engineering(repository_id, &state)?;
    Ok(state)
}

fn state_at(revision: &str, tree: &str, entries: &Entries) -> State {
    // Reuse the observed complete Git tree and its verified object IDs.
    let mut state = State {
        branch: "main".into(),
        parent: revision.into(),
        tree: tree.into(),
        entries: BTreeMap::new(),
    };
    for (path, (mode, sha)) in entries {
        state.entries.insert(
            path.clone(),
            json!({"type":if mode=="160000"{"commit"}else{"blob"},"mode":mode,"sha":sha}),
        );
    }
    state
}

fn owner_files(
    api: &mut dyn Api,
    name: &str,
    base: &State,
    config: &Value,
    mut files: BTreeMap<String, Vec<u8>>,
    public: &dyn Fetch,
) -> Result<BTreeMap<String, Vec<u8>>> {
    if let Some((path, bytes)) =
        crate::publisher::filemap::engineering(api, name, base, config, &files, public)?
    {
        files.insert(path, bytes);
    }
    Ok(files)
}

fn check_pr(state: &Value, pr: &Value, branch: &str, repo: &str, repository_id: u64) -> Result<()> {
    full_sha(s(&state["head"]))?;
    ensure(
        state["pull_attempted"] == true
            && state["branch_attempted"] == true
            && pr["number"].as_u64().is_some_and(|n| n > 0)
            && pr["html_url"] == format!("https://github.com/{repo}/pull/{}", pr["number"])
            && matches!(s(&pr["state"]), "open" | "closed")
            && (state["pull"].is_null() || state["pull"] == pr["number"])
            && pr["base"]["repo"]["id"] == repository_id
            && pr["head"]["repo"]["id"] == repository_id
            && pr["base"]["repo"]["full_name"] == repo
            && pr["head"]["repo"]["full_name"] == repo
            && pr["base"]["ref"] == "main"
            && pr["head"]["ref"] == branch
            && pr["head"]["sha"] == state["head"]
            && s(&pr["body"]).contains(&format!(
                "<!-- mathesis-paper-engineering:{} -->",
                s(&state["key"])
            )),
        "original installation PR identity differs",
    )
}

fn required(api: &mut dyn Api, prefix: &str, path: &str) -> Result<Value> {
    call(api, "GET", prefix, path, None, false)?
        .ok_or_else(|| Error::Retryable(format!("owner evidence unavailable: {path}")))
}

fn ci(
    api: &mut dyn Api,
    prefix: &str,
    repo_id: u64,
    workflow_path: &str,
    revision: &str,
    pr: Option<u64>,
) -> Result<(Value, Option<Value>, bool)> {
    let filename = workflow_path.rsplit('/').next().unwrap();
    let workflow = required(api, prefix, &format!("actions/workflows/{filename}"))?;
    ensure(
        workflow["path"] == workflow_path
            && workflow["state"] == "active"
            && workflow["id"].as_u64().is_some_and(|n| n > 0),
        "owner installed workflow unavailable",
    )?;
    let runs = required(
        api,
        prefix,
        &format!(
            "actions/workflows/{}/runs?head_sha={revision}&per_page=100",
            workflow["id"]
        ),
    )?;
    ensure(
        runs["total_count"].as_u64().is_some_and(|n| n <= 100)
            && runs["total_count"] == arr(&runs["workflow_runs"]).len(),
        "incomplete owner workflow run inventory",
    )?;
    let mut pending = false;
    for run in arr(&runs["workflow_runs"]) {
        if run["workflow_id"] != workflow["id"]
            || run["repository"]["id"] != repo_id
            || run["path"] != workflow_path
            || run["head_sha"] != revision
        {
            continue;
        }
        if let Some(number) = pr {
            if run["event"] != "pull_request"
                || !arr(&run["pull_requests"])
                    .iter()
                    .any(|p| p["number"] == number)
            {
                continue;
            }
        } else if !matches!(s(&run["event"]), "push" | "workflow_dispatch")
            || run["head_branch"] != "main"
        {
            continue;
        }
        if run["status"] != "completed" {
            pending = true;
            continue;
        }
        if run["conclusion"] != "success" {
            continue;
        }
        let id = run["id"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::Invalid("owner CI run ID missing".into()))?;
        let attempt = run["run_attempt"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::Invalid("owner CI attempt missing".into()))?;
        let exact = required(
            api,
            prefix,
            &format!("actions/runs/{id}/attempts/{attempt}"),
        )?;
        ensure(
            [
                "id",
                "run_attempt",
                "workflow_id",
                "head_sha",
                "head_branch",
                "event",
                "path",
                "status",
                "conclusion",
            ]
            .iter()
            .all(|field| exact[*field] == run[*field])
                && exact["repository"]["id"] == repo_id,
            "owner CI attempt differs",
        )?;
        let jobs = required(
            api,
            prefix,
            &format!("actions/runs/{id}/attempts/{attempt}/jobs?per_page=100"),
        )?;
        ensure(
            jobs["total_count"]
                .as_u64()
                .is_some_and(|n| n > 0 && n <= 100)
                && jobs["total_count"] == arr(&jobs["jobs"]).len(),
            "incomplete owner CI jobs",
        )?;
        if workflow_path == HOST {
            ensure(
                arr(&jobs["jobs"]).iter().any(|job| {
                    job["conclusion"] == "success"
                        && arr(&job["steps"]).iter().any(|step| {
                            step["name"]
                                == "Check four-zone layout, paper record and bilingual book mapping"
                                && step["conclusion"] == "success"
                        })
                        && arr(&job["steps"]).iter().any(|step| {
                            matches!(
                                s(&step["name"]),
                                "Check and test the native layer"
                                    | "Build the installed layout checker"
                            ) && step["conclusion"] == "success"
                        })
                }),
                "host CI skipped existing native/layout checks",
            )?;
        } else {
            ensure(
                arr(&jobs["jobs"]).iter().any(|job| {
                    job["name"] == "Paper contribution checks"
                        && job["conclusion"] == "success"
                        && [
                            "Exercise real proof acceptance and rejection in the sandbox",
                            "Extract target statements for maintenance validation",
                            "Preserve actual inputs and receipts",
                        ]
                        .iter()
                        .all(|name| {
                            arr(&job["steps"]).iter().any(|step| {
                                step["name"] == *name && step["conclusion"] == "success"
                            })
                        })
                }),
                "native owner CI skipped its real verification steps",
            )?;
        }
        return Ok((
            workflow,
            Some(
                json!({"run_id":id,"run_attempt":attempt,"revision":revision,"workflow":workflow_path,"jobs":jobs,
                    "event":exact["event"],"scope":if pr.is_some() {"installation_pr"} else if workflow_path==HOST {"post_merge_default_branch"} else {"native_default_branch"},
                    "head_branch":exact["head_branch"]}),
            ),
            pending,
        ));
    }
    Ok((workflow, None, pending))
}

fn complete(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    current: &State,
    prefix: &str,
    name: &str,
    id: u64,
    base_entries: &Entries,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    let intent = state["intent"].clone();
    let number = state["pull"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Invalid("original owner PR missing".into()))?;
    let pr = required(ledger.api, prefix, &format!("pulls/{number}"))?;
    let repo = s(&intent["repo"]);
    let branch = format!("mathesis/enroll-{}", &s(&state["key"])[..32]);
    check_pr(state, &pr, &branch, repo, id)?;
    ensure(
        pr["merged"] == true
            && pr["merged_at"].is_string()
            && pr["merged_by"]["type"] == "User"
            && pr["merged_by"]["id"].as_u64().is_some_and(|id| id > 0),
        "await actual human owner merge",
    )?;
    let login = s(&pr["merged_by"]["login"]);
    ensure(
        matches(r"^[A-Za-z0-9-]{1,100}$", login),
        "invalid owner merger",
    )?;
    let permission = required(
        ledger.api,
        prefix,
        &format!("collaborators/{login}/permission"),
    )?;
    ensure(
        permission["user"]["id"] == pr["merged_by"]["id"]
            && matches!(s(&permission["permission"]), "admin" | "maintain"),
        "merger lacks owner authority",
    )?;
    let merge = s(&pr["merge_commit_sha"]);
    let (merge_tree, merge_entries) = tree(ledger.api, prefix, merge)?;
    ensure(
        merge_entries == expected(base_entries, files),
        "merged owner installation differs from original overlay",
    )?;
    let merged = state_at(merge, &merge_tree, &merge_entries);
    check_host(ledger.api, name, &merged, state, files)?;
    check_host(ledger.api, name, current, state, files)?;
    let compare = required(
        ledger.api,
        prefix,
        &format!("compare/{merge}...{}", current.parent),
    )?;
    ensure(
        matches!(s(&compare["status"]), "ahead" | "identical")
            && compare["behind_by"] == 0
            && compare["merge_base_commit"]["sha"] == merge,
        "current default branch omits original owner merge",
    )?;
    for (path, bytes) in files {
        ensure(
            read_blob(ledger.api, name, current, path)? == *bytes,
            "installed owner overlay changed",
        )?;
    }
    let admission = if state["schema"] == COLLECTION_SCHEMA {
        let (workflow, native, pending) = ci(ledger.api, prefix, id, NATIVE, merge, None)?;
        let Some(native) = native else {
            await_native(ledger, state, id, repo, &workflow, merge, pending)?;
            return Ok(());
        };
        let current_native = if current.parent == merge {
            native.clone()
        } else {
            let (workflow, receipt, pending) =
                ci(ledger.api, prefix, id, NATIVE, &current.parent, None)?;
            let Some(receipt) = receipt else {
                await_native(ledger, state, id, repo, &workflow, &current.parent, pending)?;
                return Ok(());
            };
            receipt
        };
        json!({"pull":pr,"owner_permission":permission,"merge":merge,
            "host_kind":"collection","collection_host":intent["collection_host"],
            "host_ci":null,"native_ci":native,"current_native_ci":current_native})
    } else {
        let (_, host, _) = ci(
            ledger.api,
            prefix,
            id,
            HOST,
            s(&state["head"]),
            Some(number),
        )?;
        let host = match host {
            Some(receipt) => Some(receipt),
            // GitHub may clear a workflow run's PR associations after merge.
            // The independently authenticated installation merge has the exact
            // checked overlay tree. Verify the actual host run on that revision.
            None => ci(ledger.api, prefix, id, HOST, merge, None)?.1,
        };
        let host = host.ok_or_else(|| Error::Retryable("await exact successful host CI".into()))?;
        json!({"pull":pr,"owner_permission":permission,"merge":merge,"host_ci":host,"host_sha256":intent["host_sha256"]})
    };
    if state["admission"].is_null() {
        state["admission"] = admission;
        ledger.save_engineering(id, state)?;
    } else {
        ensure(
            state["admission"]["merge"] == merge
                && state["admission"]["pull"]["number"] == number
                && state["admission"]["pull"]["head"]["sha"] == state["head"],
            "saved owner admission differs",
        )?;
    }
    let actor = ledger.api.publisher_app_actor()?;
    ensure(
        intent["app_actor"] == actor
            && intent["rules"] == protection::desired(actor)
            && intent["actions"] == actions_policy::desired(),
        "original settings intent changed",
    )?;
    if protection::existing(ledger.api, name, &intent["rules"])?.is_none() {
        ensure(
            state["protection_attempted"] != true,
            "original protection creation remains uncertain",
        )?;
        let branch = required(ledger.api, prefix, "branches/main")?;
        ensure(
            branch["protected"] == false && branch["commit"]["sha"] == current.parent,
            "owner policy or base changed",
        )?;
        state["protection_attempted"] = json!(true);
        ledger.save_engineering(id, state)?;
        ensure(
            ledger.api.state(name)?.parent == current.parent,
            "owner advanced before protection",
        )?;
        repository(ledger.api, name, id)?;
        if protection::existing(ledger.api, name, &intent["rules"])?.is_none() {
            call(
                ledger.api,
                "POST",
                prefix,
                "rulesets",
                Some(&intent["rules"]),
                false,
            )?;
        }
    }
    protection::readback(ledger.api, name, current, &intent["rules"])?;
    if actions_policy::existing(ledger.api, name)?.is_none() {
        ensure(
            state["actions_attempted"] != true,
            "original Actions policy creation remains uncertain",
        )?;
        state["actions_attempted"] = json!(true);
        ledger.save_engineering(id, state)?;
        ensure(
            ledger.api.state(name)?.parent == current.parent,
            "owner advanced before Actions policy",
        )?;
        repository(ledger.api, name, id)?;
        if actions_policy::existing(ledger.api, name)?.is_none() {
            call(
                ledger.api,
                "POST",
                prefix,
                "actions/policies",
                Some(&intent["actions"]),
                false,
            )?;
        }
    }
    let actions = actions_policy::existing(ledger.api, name)?
        .ok_or_else(|| Error::Retryable("owner Actions policy not visible".into()))?;
    let (workflow, native, pending) = ci(ledger.api, prefix, id, NATIVE, &current.parent, None)?;
    let Some(native) = native else {
        await_native(ledger, state, id, repo, &workflow, &current.parent, pending)?;
        return Ok(());
    };
    protection::readback(ledger.api, name, current, &intent["rules"])?;
    repository(ledger.api, name, id)?;
    let final_state = ledger.api.state(name)?;
    ensure(
        final_state.parent == current.parent,
        "owner advanced during native verification",
    )?;
    check_host(ledger.api, name, &final_state, state, files)?;
    state["completion"] =
        json!({"native_ci":native,"actions_policy":actions,"revision":current.parent});
    state["phase"] = json!("installed");
    ledger.save_engineering(id, state)
}

fn await_native(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    id: u64,
    repo: &str,
    workflow: &Value,
    revision: &str,
    pending: bool,
) -> Result<()> {
    let observation = json!({"workflow_id":workflow["id"],"revision":revision,"branch":"main",
        "url":format!("https://github.com/{repo}/actions/workflows/paper-proof.yml"),"run_pending":pending});
    if state["native_verification"] != observation || state["phase"] != "awaiting_native_ci" {
        state["native_verification"] = observation;
        state["phase"] = json!("awaiting_native_ci");
        ledger.save_engineering(id, state)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enrollment_refuses_case_path_and_existing_lean_collisions() {
        let files = BTreeMap::from([(NATIVE.to_owned(), b"fixed".to_vec())]);
        let mut base = State {
            branch: "main".into(),
            parent: "a".repeat(40),
            tree: "b".repeat(40),
            entries: BTreeMap::new(),
        };
        base.entries
            .insert("paper.json".into(), json!({"mode":"100644"}));
        assert!(no_collisions(&base, &files).is_ok());
        for path in [
            "LEAN/owner.lean",
            ".github/workflows/PAPER-PROOF.YML",
            ".github/workflows",
        ] {
            base.entries.insert(path.into(), json!({"mode":"100644"}));
            assert!(no_collisions(&base, &files).is_err());
            base.entries.remove(path);
        }
    }

    #[test]
    fn observed_installation_requires_original_saved_attempt_and_pr() {
        let repository = "mathesis-papers/example";
        let branch = "mathesis/enroll-example";
        let mut state = json!({"key":"example","head":"a".repeat(40),"pull":7,
            "pull_attempted":true,"branch_attempted":true});
        let pr = json!({"number":7,"state":"open","html_url":"https://github.com/mathesis-papers/example/pull/7","body":"<!-- mathesis-paper-engineering:example -->",
            "base":{"repo":{"id":11,"full_name":repository},"ref":"main"},
            "head":{"repo":{"id":11,"full_name":repository},"ref":branch,"sha":state["head"]}});
        assert!(check_pr(&state, &pr, branch, repository, 11).is_ok());
        for (pointer, value) in [
            ("/number", json!(9)),
            ("/head/repo/id", json!(12)),
            ("/head/sha", json!("b".repeat(40))),
            ("/body", json!("unrelated")),
        ] {
            let mut wrong = pr.clone();
            *wrong.pointer_mut(pointer).unwrap() = value;
            assert!(check_pr(&state, &wrong, branch, repository, 11).is_err());
        }
        state["pull_attempted"] = json!(false);
        assert!(check_pr(&state, &pr, branch, repository, 11).is_err());
    }

    #[test]
    fn host_ci_rejects_skipped_checks() {
        struct Facts(BTreeMap<String, Value>);
        impl Api for Facts {
            fn call(
                &mut self,
                method: &str,
                path: &str,
                _: Option<&Value>,
                _: bool,
            ) -> Result<Option<Value>> {
                assert_eq!(method, "GET");
                Ok(self
                    .0
                    .get(
                        path.strip_prefix("/repos/mathesis-papers/example/")
                            .unwrap(),
                    )
                    .cloned())
            }
        }
        let prefix = "/repos/mathesis-papers/example";
        let revision = "a".repeat(40);
        let run = json!({"id":1,"run_attempt":1,"workflow_id":2,"head_sha":revision,"event":"pull_request",
            "path":HOST,"status":"completed","conclusion":"success","repository":{"id":11},"pull_requests":[{"number":7}]});
        let jobs = json!({"total_count":1,"jobs":[{"name":"check","conclusion":"success","steps":[
            {"name":"Check and test the native layer","conclusion":"success"},
            {"name":"Check four-zone layout, paper record and bilingual book mapping","conclusion":"skipped"}]}]});
        let jobs_path = "actions/runs/1/attempts/1/jobs?per_page=100";
        let mut facts = Facts(BTreeMap::from([
            (
                "actions/workflows/layer-mathesis-check.yml".into(),
                json!({"id":2,"state":"active","path":HOST}),
            ),
            (
                format!("actions/workflows/2/runs?head_sha={revision}&per_page=100"),
                json!({"total_count":1,"workflow_runs":[run]}),
            ),
            ("actions/runs/1/attempts/1".into(), run),
            (jobs_path.into(), jobs),
        ]));
        assert!(ci(&mut facts, prefix, 11, HOST, &revision, Some(7)).is_err());
        facts.0.get_mut(jobs_path).unwrap()["jobs"][0]["steps"][1]["conclusion"] = json!("success");
        assert!(ci(&mut facts, prefix, 11, HOST, &revision, Some(7))
            .unwrap()
            .1
            .is_some());
    }
}
