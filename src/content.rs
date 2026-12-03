use crate::{
    collection,
    common::*,
    doi,
    github::{Http, ORG, SITE},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use wait_timeout::ChildExt;
pub type Tree = BTreeMap<String, (Vec<u8>, String)>;
pub fn paper_args(repo: &Path, args: &[&str]) -> Result<Vec<String>> {
    paper_args_at(repo, args, None)
}
/// A prepared run already owns a pinned template checkout. Reuse its native
/// control for legacy assets without changing the saved paper's content.
pub fn paper_args_at(repo: &Path, args: &[&str], template: Option<&Path>) -> Result<Vec<String>> {
    let installed = repo.join("docs/layer-mathesis/mathesis");
    let legacy = !installed.is_file();
    let adapter = if legacy {
        if let Some(control) = template
            .map(|p| p.join("docs/layer-mathesis/mathesis"))
            .filter(|p| p.is_file())
        {
            control
        } else {
            PathBuf::from(std::env::var("MATHESIS_LAYER_CONTROL").map_err(|_|Error::Dependency("legacy saved template requires the admitted native MATHESIS_LAYER_CONTROL; never invoke paper.py".into()))?)
        }
    } else {
        installed
    };
    if !adapter.is_file() {
        return Err(Error::Dependency(
            "admitted native template control is absent".into(),
        ));
    }
    let mut command = vec![
        adapter.to_string_lossy().into_owned(),
        "--root".into(),
        repo.to_string_lossy().into_owned(),
    ];
    if legacy {
        command.extend([
            "--layer-assets".into(),
            repo.join("docs/layer-mathesis")
                .to_string_lossy()
                .into_owned(),
        ]);
    }
    command.extend(args.iter().map(|a| a.to_string()));
    Ok(command)
}
pub fn paper(repo: &Path, args: &[&str]) -> Result<()> {
    run(&paper_args(repo, args)?, Some(repo))
}

pub fn validate_cohort(v: &Value) -> Result<()> {
    ensure(
        v["schema"] == "mathesis.serial-cohort.v1",
        "unsupported cohort",
    )?;
    let mut seen = BTreeSet::new();
    for p in arr(&v["papers"]) {
        ensure(
            matches(r"^[a-z0-9]+(?:-[a-z0-9]+)*$", s(&p["id"])) && seen.insert(s(&p["id"])),
            "invalid/duplicate work ID",
        )?;
        ensure(
            matches(r"^mathesis-papers/[A-Za-z0-9._-]+$", s(&p["repository"]))
                && p["version"].as_u64().unwrap_or(0) > 0,
            "invalid paper/version",
        )?;
    }
    Ok(())
}
pub fn checkout(repo: &str, dest: &Path, commit: Option<&str>) -> Result<String> {
    ensure(
        matches(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$", repo),
        "invalid public repository",
    )?;
    if let Some(c) = commit {
        full_sha(c)?;
    }
    if !dest.exists() {
        if let Some(p) = dest.parent() {
            fs::create_dir_all(p)?
        }
        run(
            &[
                "git".into(),
                "-c".into(),
                "credential.helper=".into(),
                "clone".into(),
                "--no-checkout".into(),
                format!(
                    "https://github.com/{}.git",
                    crate::github::routing::navigation(repo)
                ),
                dest.to_string_lossy().into_owned(),
            ],
            None,
        )?;
        run(
            &[
                "git".into(),
                "checkout".into(),
                "--detach".into(),
                commit.unwrap_or("origin/HEAD").into(),
            ],
            Some(dest),
        )?;
    }
    let origin = cmd(&["git", "remote", "get-url", "origin"], Some(dest))?;
    ensure(
        origin
            .trim_end_matches(".git")
            .strip_prefix("https://github.com/")
            .is_some_and(|actual| crate::github::routing::same_navigation(actual, repo)),
        "unexpected source checkout origin",
    )?;
    let head = cmd(&["git", "rev-parse", "HEAD"], Some(dest))?;
    ensure(
        commit.map(|c| c == head).unwrap_or(true),
        "existing production source pin changed",
    )?;
    Ok(head)
}
/// The caller has authenticated a same-provider location before selecting
/// navigation. Reuse a saved checkout only at its original immutable pin.
pub(crate) fn checkout_at(
    original: &str,
    navigation: &str,
    dest: &Path,
    commit: Option<&str>,
) -> Result<String> {
    if original != navigation && dest.exists() {
        let origin = cmd(&["git", "remote", "get-url", "origin"], Some(dest))?;
        if origin.trim_end_matches(".git") == format!("https://github.com/{original}") {
            return checkout(original, dest, commit);
        }
    }
    checkout(navigation, dest, commit)
}

pub fn archive_checkout(source: &Path, dest: &Path) -> Result<()> {
    ensure(!dest.exists(), "authored staging exists; inspect it")?;
    fs::create_dir_all(dest)?;
    let o = Command::new("git")
        .args(["archive", "HEAD"])
        .current_dir(source)
        .output()?;
    ensure(o.status.success(), "git archive failed")?;
    let mut tar = tar::Archive::new(o.stdout.as_slice());
    for item in tar.entries()? {
        let mut item = item?;
        // git archive emits a global PAX header carrying the commit id. It is
        // archive metadata, not a source path to install.
        if item.header().entry_type().is_pax_global_extensions() {
            continue;
        }
        let path = item.path()?.to_string_lossy().into_owned();
        let path = path.trim_end_matches('/');
        safe_path(path)?;
        ensure(
            item.header().entry_type().is_file()
                || item.header().entry_type().is_dir()
                || item.header().entry_type().is_symlink(),
            "unsupported template archive entry",
        )?;
        ensure(
            item.unpack_in(dest)?,
            "template archive path escapes staging",
        )?;
    }
    Ok(())
}
pub fn source_inventory(repo: &Path) -> Result<Value> {
    let out = Command::new("git")
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ])
        .current_dir(repo)
        .output()?;
    ensure(out.status.success(), "source inventory failed")?;
    let mut inventory = BTreeMap::new();
    for name in out.stdout.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let name = std::str::from_utf8(name)
            .map_err(|_| Error::Invalid("source filename not UTF-8".into()))?;
        safe_path(name)?;
        let path = repo.join(name);
        if !path.exists() && fs::symlink_metadata(&path).is_err() {
            continue;
        }
        let mode = mode(&path)?;
        let data = if mode == "120000" {
            fs::read_link(&path)?.to_string_lossy().as_bytes().to_vec()
        } else {
            fs::read(&path)?
        };
        inventory.insert(name.to_owned(), json!({"sha256":sha(&data),"mode":mode}));
    }
    Ok(json!(inventory))
}
pub fn site_inventory(repo: &Path) -> Result<Value> {
    Ok(files(&repo.join("_site"), &[])?
        .iter()
        .filter(|(n, _)| {
            !fs::symlink_metadata(repo.join("_site").join(n))
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
        })
        .map(|(n, d)| (n.clone(), json!(sha(d))))
        .collect())
}
pub fn working_tree(repo: &Path) -> Result<Tree> {
    let inventory = source_inventory(repo)?;
    let mut out = BTreeMap::new();
    for (n, row) in object(&inventory)? {
        let p = repo.join(n);
        let d = if row["mode"] == "120000" {
            fs::read_link(p)?.to_string_lossy().as_bytes().to_vec()
        } else {
            fs::read(p)?
        };
        out.insert(n.clone(), (d, s(&row["mode"]).to_owned()));
    }
    Ok(out)
}
pub fn tracked_tree(repo: &Path) -> Result<Tree> {
    ensure(
        cmd(
            &["git", "status", "--porcelain", "--untracked-files=all"],
            Some(repo),
        )?
        .is_empty(),
        "preserve/commit source changes before promotion",
    )?;
    let o = Command::new("git")
        .args(["archive", "HEAD"])
        .current_dir(repo)
        .output()?;
    ensure(o.status.success(), "git archive failed")?;
    let mut tar = tar::Archive::new(o.stdout.as_slice());
    let mut out = BTreeMap::new();
    for item in tar.entries()? {
        let mut item = item?;
        if item.header().entry_type().is_dir()
            || item.header().entry_type().is_pax_global_extensions()
        {
            continue;
        }
        let n = item.path()?.to_string_lossy().into_owned();
        safe_path(&n)?;
        let ty = item.header().entry_type();
        ensure(ty.is_file() || ty.is_symlink(), "unsupported tracked file")?;
        let m = if ty.is_symlink() {
            "120000"
        } else if item.header().mode()? & 0o111 != 0 {
            "100755"
        } else {
            "100644"
        };
        let bytes = if ty.is_symlink() {
            item.link_name()?
                .ok_or_else(|| Error::Invalid("missing link".into()))?
                .to_string_lossy()
                .as_bytes()
                .to_vec()
        } else {
            let mut b = Vec::new();
            item.read_to_end(&mut b)?;
            b
        };
        ensure(
            out.insert(n, (bytes, m.into())).is_none(),
            "duplicate tracked path",
        )?;
    }
    Ok(out)
}
pub fn frozen(root: &Path) -> Result<Value> {
    let f = read(&root.join(".mathesis/generated.json"))?;
    for (n, expected) in object(&f["sha256"])? {
        let data = fs::read(confined(root, n)?)?;
        let bytes = if n == "README.md" {
            if data
                .windows(collection::FRONT.len())
                .any(|w| w == collection::FRONT.as_bytes())
            {
                collection::front_prefix(&data)?
            } else {
                &data
            }
        } else {
            &data
        };
        ensure(
            sha(bytes) == s(expected),
            format!("changed frozen source: {n}"),
        )?;
    }
    Ok(f)
}
pub fn prepare(
    workspace: &Path,
    p: &Value,
    template: &Path,
    allow_requests: bool,
    toolchain: Option<&Path>,
    projection: Option<&Path>,
    skill: Option<&Path>,
) -> Result<(PathBuf, PathBuf, Value)> {
    prepare_at(
        workspace,
        p,
        template,
        allow_requests,
        toolchain,
        projection,
        skill,
        s(&p["repository"]),
    )
}

pub(crate) fn prepare_at(
    workspace: &Path,
    p: &Value,
    template: &Path,
    allow_requests: bool,
    toolchain: Option<&Path>,
    projection: Option<&Path>,
    skill: Option<&Path>,
    navigation: &str,
) -> Result<(PathBuf, PathBuf, Value)> {
    fs::create_dir_all(workspace)?;
    ensure(
        fs2::available_space(workspace)? >= 8 * 1024u64.pow(3),
        "less than 8 GiB free; preserve outputs before cleanup",
    )?;
    validate_cohort(&json!({"schema":"mathesis.serial-cohort.v1","papers":[p]}))?;
    let origin = workspace.join("papers").join(s(&p["id"]));
    checkout_at(s(&p["repository"]), navigation, &origin, None)?;
    let inputs = projection.unwrap_or(&origin);
    let record = read(&inputs.join("paper.json"))?;
    ensure(
        record["work"]["work"] == p["id"] && record["work"]["current_version"] == p["version"],
        "frozen cohort differs; never silently switch versions",
    )?;
    let f = frozen(inputs)?;
    let default_skill =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/mathesis-paper-production/SKILL.md");
    let skill = skill.unwrap_or(&default_skill);
    let identity = json!({"paper":p,"source_hashes":f["sha256"],"template_commit":cmd(&["git","rev-parse","HEAD"],Some(template))?,"skill_sha256":sha(&fs::read(skill)?),"allow_request_registration":allow_requests});
    let run = workspace
        .join("runs")
        .join(s(&p["id"]))
        .join(digest(&identity));
    fs::create_dir_all(&run)?;
    let repo = authored_workspace(workspace, p, template, inputs, &run, toolchain)?;
    let control = paper_args_at(&repo, &[], Some(template))?;
    let report = doi::discover(&repo, &Http::new()?)?;
    write(&run.join("doi-discovery.json"), &report)?;
    let env = json!({"schema":"mathesis.paper-production-envelope.v1","identity":identity,"repository_path":repo,"source_repository_path":origin,"input_projection_path":inputs,"template_path":template,"paper_control":control,"skill_path":skill,"run_path":run,"concurrency":1,"publication_authorized":false,"do_not_rereview":true,"doi_discovery":run.join("doi-discovery.json"),"runner_sha256":sha(include_bytes!("content.rs"))});
    if run.join("envelope.json").exists() {
        let old = read(&run.join("envelope.json"))?;
        ensure(
            old["identity"] == env["identity"],
            "saved envelope identity changed",
        )?;
    }
    write(&run.join("envelope.json"), &env)?;
    write(&run.join("result-schema.json"), &result_schema())?;
    let prompt = authoring_prompt(&repo, &run, skill, allow_requests, &control)?;
    atomic(&run.join("prompt.txt"), prompt.as_bytes())?;
    Ok((repo, run, env))
}
fn authoring_prompt(
    repo: &Path,
    run: &Path,
    skill: &Path,
    allow_requests: bool,
    control: &[String],
) -> Result<String> {
    let formalization_handoff = if allow_requests {
        "canonical request handoff"
    } else {
        "source-bound proposition handoff to the independent Mathesis paper pipeline"
    };
    let prompt=format!("Prepare this ONE accepted public Mathesis paper. Do not spawn agents, jobs or parallel tasks. Read {} and {} and the installed paper/media skills. This is content production, not referee review. Work ONLY at {}. Preserve frozen source bytes and hashes, original authors/affiliations/credit, exact manuscript version and pinned formalization evidence. Complete a readable English/Chinese mathematical story, English Beamer slides and speaker notes, exact full statement/Lean comparison, DOI audit and {formalization_handoff}. Read {} before citations: verified exact-version DOI may be used without editing frozen metadata; unconfirmed lookup does not prove absence of DOI. Use the installed film engine to prepare one focused narrated film with film.json, aligned English/Chinese script.json, meaningful scenes.js and real poster. Do not render TTS/full MP4, reading or slides; host renders once. Visualization is conditional on mathematical usefulness. Reuse original exposition but check the current manuscript. Never execute code from a manuscript, install/build Lean/trureturing, push, deploy, reserve/deposit DOI, send correspondence, admit proofs or assign credit. Request registration is {}. For any permitted request use native request-curation request and the full source contract after open/closed canonical deduplication. No model verdict, Lean URL or compilation establishes source fidelity. Save supplied result.json at {} with raw repo-relative FILE paths, real checks, source-specific remaining gaps and visualization judgment. Prepared means sources ready for host validation, never publication or proof verification.\n",run.join("envelope.json").display(),skill.display(),repo.display(),run.join("doi-discovery.json").display(),if allow_requests{"AUTHORIZED only in the existing canonical trureturing-requests repository, after checking original attribution and deduplicating all mathematical scope"}else{"NOT authorized. Use the independent Mathesis paper-pipeline source-first handoff; record exact source locators, definitions, hypotheses, full conclusions and mathematical use in the existing remaining gaps. Set requests to [] when there is no existing canonical request. Use attributed prose or unbadged .remark blocks for those statements; retain existing badges and their source contracts. Do not create an upstream issue or start another provider operation"},run.display());
    let prompt = format!("{prompt}\nNative paper control argv (append help/check/front arguments): {}. Use this admitted control with the selected paper assets.\n", serde_json::to_string(&control)?);
    Ok(prompt)
}

#[cfg(test)]
mod handoff_tests {
    use super::*;

    #[test]
    fn independent_handoff_uses_the_existing_result_contract_without_a_new_issue() {
        let root = tempfile::tempdir().unwrap();
        let prompt = authoring_prompt(
            root.path(),
            root.path(),
            Path::new("current-skill"),
            false,
            &["native-control".into()],
        )
        .unwrap();
        assert!(prompt.contains(
            "source-bound proposition handoff to the independent Mathesis paper pipeline"
        ));
        assert!(prompt.contains("Request registration is NOT authorized"));
        assert!(
            prompt.contains("Do not create an upstream issue or start another provider operation")
        );
        assert!(!prompt.contains("and canonical request handoff"));
        fs::write(
            root.path().join("story.md"),
            "Readable mathematical story\n",
        )
        .unwrap();
        let result = json!({"status":"prepared","summary":"Original paper explained",
            "visualization":{"decision":"not_useful","reason":"The proof is a prose argument"},
            "outputs":["story.md"],"checks":[],"requests":[],"doi_observation":"Existing exact-version DOI retained",
            "remaining":["Theorem 2: exact source locator, definitions, assumptions, conclusion and utility remain available to the independent whole-source audit."]});
        check_result(&result, root.path()).unwrap();
        let legacy = authoring_prompt(
            root.path(),
            root.path(),
            Path::new("original-skill"),
            true,
            &["native-control".into()],
        )
        .unwrap();
        assert!(legacy.contains("canonical request handoff"));
        assert!(legacy.contains("Request registration is AUTHORIZED only in the existing canonical trureturing-requests repository"));
    }
}

pub fn authored_workspace(
    workspace: &Path,
    p: &Value,
    template: &Path,
    source: &Path,
    run: &Path,
    toolchain: Option<&Path>,
) -> Result<PathBuf> {
    let dest = if source.join(".mathesis/book.json").is_file() {
        source.to_path_buf()
    } else {
        workspace.join("authored").join(s(&p["id"]))
    };
    if dest.exists() {
        ensure(
            dest.join(".mathesis/book.json").is_file(),
            "incomplete authored staging needs inspection",
        )?
    } else {
        let projection = run.join("catalog-projection");
        let f = frozen(source)?;
        for n in arr(&f["generated_paths"])
            .iter()
            .map(s)
            .chain(std::iter::once(".mathesis/generated.json"))
        {
            atomic(&projection.join(n), &fs::read(confined(source, n)?)?)?;
        }
        let legacy = run.join("book-input");
        collection::legacy_projection(&projection, &legacy)?;
        archive_checkout(template, &dest)?;
        paper(
            &dest,
            &[
                "fill",
                "--input",
                &legacy.to_string_lossy(),
                "--slug",
                s(&p["id"]),
                "--title-zh",
                s(&p["title"]),
                "--title-en",
                s(&p["title"]),
                "--repository",
                s(&p["repository"]),
            ],
        )?;
        write(
            &dest.join(format!("books/{}/viz/visualizations.json", s(&p["id"]))),
            &json!({"version":1,"visualizations":[]}),
        )?;
        run_git(&dest, &["init", "-b", "content-preview"])?;
        run_git(
            &dest,
            &[
                "remote",
                "add",
                "origin",
                &format!("https://github.com/{}.git", s(&p["repository"])),
            ],
        )?;
        run_git(&dest, &["add", "."])?;
        run_git(
            &dest,
            &[
                "-c",
                "user.name=Mathesis materials",
                "-c",
                "user.email=contact@chrono-ai.fun",
                "commit",
                "-m",
                "Stage frozen paper with published template for local content preview",
            ],
        )?;
    }
    if let Some(toolchain) = toolchain {
        for name in ["node_modules", ".venv"] {
            let target = toolchain.join(name);
            ensure(target.is_dir(), "shared toolchain directory missing")?;
            let link = dest.join(name);
            if !link.exists() {
                std::os::unix::fs::symlink(target, link)?;
            }
        }
        configure_links(&dest)?;
    }
    Ok(dest)
}
fn run_git(repo: &Path, args: &[&str]) -> Result<()> {
    let mut a = vec!["git".into()];
    a.extend(args.iter().map(|s| s.to_string()));
    run(&a, Some(repo))
}
pub fn result_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"properties":{"status":{"type":"string","enum":["prepared","needs_attention"]},"summary":{"type":"string"},"visualization":{"type":"object","additionalProperties":false,"properties":{"decision":{"type":"string","enum":["built","not_useful","pending"]},"reason":{"type":"string"}},"required":["decision","reason"]},"outputs":{"type":"array","items":{"type":"string","pattern":"^[A-Za-z0-9._/-]+$"}},"checks":{"type":"array","items":{"type":"string"}},"requests":{"type":"array","items":{"type":"string","pattern":"^https://github.com/the-omega-institute/trureturing-requests/issues/[1-9][0-9]*$"}},"doi_observation":{"type":"string"},"remaining":{"type":"array","items":{"type":"string"}}},"required":["status","summary","visualization","outputs","checks","requests","doi_observation","remaining"]})
}
pub fn check_result(result: &Value, repo: &Path) -> Result<()> {
    let schema = result_schema();
    let keys: BTreeSet<_> = object(result)?.keys().map(String::as_str).collect();
    ensure(
        keys == arr(&schema["required"]).iter().map(s).collect(),
        "worker result fields differ",
    )?;
    ensure(
        matches!(s(&result["status"]), "prepared" | "needs_attention"),
        "invalid source status",
    )?;
    ensure(
        matches!(
            s(&result["visualization"]["decision"]),
            "built" | "not_useful" | "pending"
        ) && !s(&result["visualization"]["reason"]).trim().is_empty(),
        "missing visualization judgment",
    )?;
    for k in ["summary", "doi_observation"] {
        ensure(result[k].is_string(), "invalid worker text field")?;
    }
    for k in ["outputs", "requests", "checks", "remaining"] {
        ensure(
            result[k].is_array() && arr(&result[k]).iter().all(Value::is_string),
            "invalid worker result list",
        )?;
    }
    for n in arr(&result["outputs"]) {
        let n = s(n);
        ensure(
            matches(r"^[A-Za-z0-9._/-]+$", n) && confined(repo, n)?.is_file(),
            "missing/unsafe raw output path",
        )?;
    }
    for u in arr(&result["requests"]) {
        ensure(
            matches(
                r"^https://github.com/the-omega-institute/trureturing-requests/issues/[1-9][0-9]*$",
                s(u),
            ),
            "noncanonical request",
        )?;
    }
    if result["status"] == "prepared" {
        ensure(
            !arr(&result["outputs"]).is_empty() && result["visualization"]["decision"] != "pending",
            "prepared sources lack products",
        )?;
    }
    Ok(())
}
pub fn check_material_products(m: &Value, viz: &Value) -> Result<()> {
    ensure(
        m["reading"]["en"].is_string() && m["reading"]["zh"].is_string(),
        "missing bilingual reading",
    )?;
    ensure(
        arr(&m["slides"]).iter().any(|s| {
            s["language"] == "en" && s["pdf_url"].is_string() && s["notes_url"].is_string()
        }),
        "missing English slides/speaker notes",
    )?;
    if viz["decision"] == "built" {
        ensure(
            !arr(&m["visualizations"]).is_empty(),
            "reported visualization absent",
        )?
    }
    if viz["decision"] == "not_useful" {
        ensure(
            arr(&m["visualizations"]).is_empty(),
            "visualization judgment differs",
        )?
    }
    Ok(())
}
pub fn plan(repo: &Path, site: Option<&Path>) -> Result<Value> {
    let frozen = frozen(repo)?;
    let record = read(&repo.join("paper.json"))?;
    let work = &record["work"];
    let inputs = json!({"work":work["work"],"version":work["current_version"],"record_sha256":frozen["sha256"]["paper.json"],"source_sha256":record["files"]["source"]["sha256"]});
    let mut text = json!({});
    let mut collection_hashes = BTreeMap::new();
    let mut story = false;
    if repo.join(".mathesis/book.json").is_file() {
        let m = read(&repo.join(".mathesis/book.json"))?;
        ensure(
            m["work"] == inputs["work"] && m["version"] == inputs["version"],
            "book belongs to another version",
        )?;
        let book = confined(repo, &format!("books/{}", s(&m["book"])))?;
        for lang in ["en", "zh"] {
            let mut entries = json!({});
            for p in glob::glob(&format!("{}/{lang}/*.md", book.display()))
                .map_err(|e| Error::Invalid(e.to_string()))?
            {
                let p = p.map_err(|e| Error::Invalid(e.to_string()))?;
                ensure(
                    !fs::symlink_metadata(&p)?.file_type().is_symlink(),
                    "linked story source",
                )?;
                entries[&format!("{lang}/{}", p.file_name().unwrap().to_string_lossy())] =
                    json!(sha(&fs::read(&p)?));
            }
            text[lang] = entries;
        }
        story = m["stage"] == "complete"
            && arr(&m["pending_claims"]).is_empty()
            && object(&text["en"])?.len() > 0
            && object(&text["zh"])?.len() > 0;
    } else if repo.join(collection::MARKER).exists() {
        let tree = working_tree(repo)?;
        let marker = owned_collection(&tree, s(&inputs["work"]), &inputs["version"])?;
        let manifest_name = "site/mathesis-materials.json";
        let manifest_data = &tree
            .get(manifest_name)
            .ok_or_else(|| Error::Invalid("collection manifest missing".into()))?
            .0;
        ensure(
            marker["sha256"][manifest_name] == sha(manifest_data),
            "unowned collection manifest",
        )?;
        let manifest: Value = serde_json::from_slice(manifest_data)?;
        let prefix = format!("{SITE}/{}/", s(&work["repository_name"]));
        ensure(
            manifest["schema"] == "mathesis.materials.v1"
                && manifest["work"] == inputs["work"]
                && manifest["version"] == inputs["version"]
                && manifest["site_url"] == prefix
                && manifest["repository_url"]
                    == format!("https://github.com/{ORG}/{}", s(&work["repository_name"])),
            "collection manifest identity differs",
        )?;
        for lang in ["en", "zh"] {
            if manifest["reading"][lang].is_null() {
                continue;
            }
            ensure(
                manifest["reading"][lang] == format!("{prefix}{lang}/"),
                "collection reading address differs",
            )?;
            let name = format!("site/{lang}/index.html");
            let (data, _) = tree
                .get(&name)
                .ok_or_else(|| Error::Invalid("collection reading missing".into()))?;
            ensure(
                marker["sha256"][&name] == sha(data),
                "unowned collection reading",
            )?;
            ensure(
                String::from_utf8_lossy(&data[..data.len().min(1024)])
                    .to_lowercase()
                    .contains("<html"),
                "collection reading format differs",
            )?;
            let hash = sha(data);
            text[lang] = json!({name:hash});
            collection_hashes.insert(lang.to_owned(), hash);
        }
        story = text["en"].is_object() && text["zh"].is_object();
    }
    let mut m = json!({});
    if let Some(site) = site {
        m = read(&site.join("mathesis-materials.json"))?;
        let prefix = format!("{SITE}/{}/", s(&work["repository_name"]));
        ensure(
            m["schema"] == "mathesis.materials.v1"
                && m["work"] == inputs["work"]
                && m["version"] == inputs["version"]
                && m["site_url"] == prefix
                && m["repository_url"]
                    == format!("https://github.com/{ORG}/{}", s(&work["repository_name"])),
            "built materials identity differs",
        )?;
        let actual = |url: &str, kind: &str, expected: Option<&String>| -> Result<()> {
            crate::publisher::media_url(&prefix, url)?;
            let tail = url
                .strip_prefix(&prefix)
                .unwrap()
                .split('#')
                .next()
                .unwrap_or("");
            let name = if tail.ends_with('/') {
                format!("{tail}index.html")
            } else {
                tail.to_owned()
            };
            let path = confined(site, &name)?;
            let bytes = read_cap(&path, 256 * 1024 * 1024)?;
            ensure(
                match kind {
                    "pdf" => bytes.starts_with(b"%PDF-"),
                    "video" => bytes.get(4..8) == Some(b"ftyp"),
                    _ => String::from_utf8_lossy(&bytes[..bytes.len().min(1024)])
                        .to_lowercase()
                        .contains("<html"),
                },
                "built material format differs",
            )?;
            if let Some(h) = expected {
                ensure(sha(&bytes) == *h, "built collection reading differs")?;
            }
            Ok(())
        };
        if let Some(readings) = m["reading"].as_object() {
            for (lang, url) in readings {
                actual(s(url), "html", collection_hashes.get(lang))?;
            }
        }
        for r in arr(&m["slides"]) {
            for k in ["pdf_url", "notes_url"] {
                if r[k].is_string() {
                    actual(s(&r[k]), "pdf", None)?
                }
            }
        }
        for r in arr(&m["videos"]) {
            actual(s(&r["url"]), "html", None)?;
            actual(s(&r["mp4_url"]), "video", None)?;
        }
        for r in arr(&m["visualizations"]) {
            actual(s(&r["url"]), "html", None)?;
        }
    }
    let media = json!({"work":inputs["work"],"version":inputs["version"],"record_sha256":inputs["record_sha256"],"source_sha256":inputs["source_sha256"],"story_sha256":compact_digest(&text)});
    let units=[("story",story&&m["reading"]["en"].is_string()&&m["reading"]["zh"].is_string()),("slides",!arr(&m["slides"]).is_empty()),("video",!arr(&m["videos"]).is_empty())].iter().map(|(name,ready)|{let mut identity=if *name=="story"{inputs.clone()}else{media.clone()};identity["unit"]=json!(name);json!({"unit":name,"input_key":compact_digest(&identity),"state":if *ready{"built"}else if *name=="story"&&story{"needs_build_or_validation"}else{"needs_preparation"},"depends_on":if *name=="story"{json!([])}else{json!(["story"])}})}).collect::<Vec<_>>();
    Ok(
        json!({"schema":"mathesis.local-content-plan.v1","paper":inputs,"units":units,"formalization_requests":m["formalization_requests"].as_array().cloned().unwrap_or_default(),"limits":"Local content readiness only. No semantic proof check, live issue status, verification credit or publication. Provider not invoked."}),
    )
}
pub fn owned_collection(tree: &Tree, work: &str, version: &Value) -> Result<Value> {
    let marker: Value = serde_json::from_slice(
        &tree
            .get(collection::MARKER)
            .ok_or_else(|| Error::Invalid("collection marker missing".into()))?
            .0,
    )?;
    ensure(
        marker["schema"] == collection::SCHEMA
            && marker["work"] == work
            && marker["version"] == *version,
        "collection identity differs",
    )?;
    ensure(
        object(&marker["sha256"])?.keys().collect::<BTreeSet<_>>()
            == object(&marker["git_blobs"])?.keys().collect(),
        "collection inventory differs",
    )?;
    for (n, h) in object(&marker["sha256"])? {
        safe_path(n)?;
        let (data, mode) = tree
            .get(n)
            .ok_or_else(|| Error::Invalid("missing collection file".into()))?;
        ensure(
            mode != "120000" && sha(data) == s(h) && blob_sha(data) == marker["git_blobs"][n],
            format!("collection file edited outside publisher: {n}"),
        )?;
    }
    Ok(marker)
}
pub fn migration_tree(
    original: &Tree,
    authored: &Tree,
    work: &str,
    version: &Value,
    commit: &str,
) -> Result<Tree> {
    let marker = owned_collection(original, work, version)?;
    let source: Value = serde_json::from_slice(&original["paper.json"].0)?;
    let selected: Value = serde_json::from_slice(&authored["paper.json"].0)?;
    ensure(
        source["work"] == selected["work"],
        "paper identity/DOI changed",
    )?;
    let mut expected = source["files"].clone();
    expected["source"]["path"] = json!("manuscript/");
    expected["source"]["original_path"] = json!("manuscript/original-source.archive");
    ensure(
        selected["files"] == expected,
        "unexpected frozen source adaptation",
    )?;
    let f: Value = serde_json::from_slice(&original[".mathesis/generated.json"].0)?;
    for (n, h) in object(&f["sha256"])? {
        let target = if n == "source.archive" {
            "manuscript/original-source.archive"
        } else {
            n
        };
        let data = &authored
            .get(target)
            .ok_or_else(|| Error::Invalid("authored projection lost original file".into()))?
            .0;
        let bytes = if n == "README.md" {
            collection::front_prefix(data)?
        } else {
            data
        };
        if n != "paper.json" {
            ensure(
                sha(bytes) == s(h),
                "authored projection changed original bytes",
            )?;
        }
    }
    let mapping: Value = serde_json::from_slice(&authored[".mathesis/book.json"].0)?;
    ensure(
        mapping["work"] == work && mapping["version"] == *version,
        "book mapping differs",
    )?;
    let history: Value = original
        .iter()
        .filter(|(n, _)| n.starts_with("versions/"))
        .map(|(n, (d, _))| (n.clone(), json!(sha(d))))
        .collect();
    ensure(
        !object(&history)?.is_empty(),
        "missing immutable version history",
    )?;
    for n in object(&history)?.keys() {
        ensure(
            !marker["sha256"][n].is_null() && matches(r"^versions/v[1-9][0-9]*/.+$", n),
            "unowned/invalid historical snapshot",
        )?;
        ensure(
            authored
                .get(n)
                .map(|v| Some(v) == original.get(n))
                .unwrap_or(true),
            "historical snapshot rewritten",
        )?;
    }
    let mut result: Tree = original
        .iter()
        .filter(|(n, _)| n.starts_with("versions/") || marker["sha256"][*n].is_null())
        .map(|(n, v)| (n.clone(), v.clone()))
        .collect();
    result.remove(collection::MARKER);
    for (n, v) in authored {
        ensure(
            result.get(n).map(|r| r == v).unwrap_or(true),
            format!("unrelated file conflicts: {n}"),
        )?;
        result.insert(n.clone(), v.clone());
    }
    let record = (
        packed(
            &json!({"schema":"mathesis.collection-history.v1","work":work,"source_commit":commit,"sha256":history}),
        ),
        "100644".into(),
    );
    ensure(
        result
            .get(".mathesis/collection-history.json")
            .map(|r| r == &record)
            .unwrap_or(true),
        "saved history differs",
    )?;
    result.insert(".mathesis/collection-history.json".into(), record);
    Ok(result)
}
pub fn advance_tree(
    original: &Tree,
    authored: &Tree,
    work: &str,
    version: &Value,
    commit: &str,
) -> Result<Tree> {
    let old: Value = serde_json::from_slice(&original["paper.json"].0)?;
    let new: Value = serde_json::from_slice(&authored["paper.json"].0)?;
    let o = &old["work"];
    let n = &new["work"];
    ensure(
        o["work"] == work
            && n["work"] == work
            && o["current_version"].as_u64() < version.as_u64()
            && n["current_version"] == *version
            && o["repository_name"] == n["repository_name"],
        "invalid paper version advancement",
    )?;
    let mut managed = BTreeSet::new();
    for (name, (data, _)) in original {
        if name == "template-manifest.json"
            || (name.starts_with("template.d/") && name.ends_with(".manifest.json"))
        {
            let m: Value = serde_json::from_slice(data)?;
            for (p, h) in object(&m["files"])? {
                let (b, mode) = original
                    .get(p)
                    .ok_or_else(|| Error::Invalid("managed template file missing".into()))?;
                ensure(
                    h["sha256"] == sha(b) && h["mode"] == *mode,
                    "human-edited template requires explicit rebase",
                )?;
                managed.insert(p.clone());
            }
        }
    }
    if original.contains_key(collection::MARKER) && !original.contains_key(".mathesis/book.json") {
        managed.extend(
            object(
                &owned_collection(original, work, &o["current_version"])?
                    .get("sha256")
                    .cloned()
                    .unwrap_or(json!({})),
            )?
            .keys()
            .cloned(),
        );
    }
    ensure(!managed.is_empty(), "no verifiable template ownership")?;
    let f: Value = serde_json::from_slice(&original[".mathesis/generated.json"].0)?;
    let mut result = authored.clone();
    for (name, entry) in original {
        if name.starts_with("versions/") {
            ensure(
                result.get(name).map(|r| r == entry).unwrap_or(true),
                "immutable historical version changed",
            )?;
            result.insert(name.clone(), entry.clone());
        } else if name.starts_with("books/")
            || !f["sha256"][name].is_null()
            || name == ".mathesis/book.json"
        {
            let archive = format!("versions/v{}/materials/{name}", o["current_version"]);
            ensure(
                result.get(&archive).map(|r| r == entry).unwrap_or(true),
                "historical material differs",
            )?;
            result.insert(archive, entry.clone());
        } else if !managed.contains(name)
            && !name.starts_with("template.d/")
            && ![
                ".mathesis/generated.json",
                ".mathesis/collection-history.json",
                collection::MARKER,
                "template-manifest.json",
                "template.toml",
            ]
            .contains(&name.as_str())
        {
            ensure(
                result.get(name).map(|r| r == entry).unwrap_or(true),
                "unrelated human file conflicts",
            )?;
            result.insert(name.clone(), entry.clone());
        }
    }
    let history: Value = result
        .iter()
        .filter(|(n, _)| n.starts_with("versions/"))
        .map(|(n, (d, _))| (n.clone(), json!(sha(d))))
        .collect();
    result.insert(".mathesis/collection-history.json".into(),(packed(&json!({"schema":"mathesis.collection-history.v1","work":work,"source_commit":commit,"sha256":history})),"100644".into()));
    Ok(result)
}
pub fn attach_history(
    source: &Path,
    authored: &Path,
    work: &str,
    version: &Value,
    commit: &str,
) -> Result<()> {
    let original = tracked_tree(source)?;
    let current = working_tree(authored)?;
    let previous: Value = serde_json::from_slice(&original["paper.json"].0)?;
    let final_tree = if previous["work"]["current_version"].as_u64() < version.as_u64() {
        advance_tree(&original, &current, work, version, commit)?
    } else if original.contains_key(collection::MARKER)
        && !original.contains_key(".mathesis/book.json")
    {
        migration_tree(&original, &current, work, version, commit)?
    } else {
        ensure(
            previous["work"]["current_version"] == *version,
            "version moved backwards",
        )?;
        let mut final_tree = current.clone();
        for (n, v) in &original {
            if n.starts_with("versions/") || n == ".mathesis/collection-history.json" {
                ensure(
                    final_tree.get(n).map(|r| r == v).unwrap_or(true),
                    "historical version changed",
                )?;
                final_tree.insert(n.clone(), v.clone());
            }
        }
        final_tree
    };
    for (n, (d, m)) in final_tree {
        if current.get(&n) != Some(&(d.clone(), m.clone())) {
            ensure(m != "120000", "history must not introduce symlinks")?;
            put_file(&confined(authored, &n)?, &d, &m)?;
        }
    }
    Ok(())
}
pub fn configure_links(repo: &Path) -> Result<()> {
    configure_dependency_links(repo, &["node_modules", ".venv"])
}

/// The pinned renderer's prepare.py links its immutable dependencies into the
/// disposable checkout. A directory-only ignore pattern does not ignore a
/// symlink. Admit exactly that untracked link through the existing local Git
/// exclude before inventory verification, never an authored dependency path.
pub(crate) fn configure_renderer_links(repo: &Path) -> Result<()> {
    let link = repo.join("node_modules");
    match fs::symlink_metadata(&link) {
        Ok(metadata) => ensure(
            metadata.file_type().is_symlink()
                && fs::read_link(&link)? == Path::new("/opt/tbook/node_modules"),
            "renderer node_modules must link to /opt/tbook/node_modules",
        )?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    }
    configure_dependency_links(repo, &["node_modules"])
}

fn configure_dependency_links(repo: &Path, names: &[&str]) -> Result<()> {
    let exclude = cmd(
        &["git", "rev-parse", "--git-path", "info/exclude"],
        Some(repo),
    )?;
    let p = if Path::new(&exclude).is_absolute() {
        PathBuf::from(exclude)
    } else {
        repo.join(exclude)
    };
    let mut text = fs::read_to_string(&p).unwrap_or_default();
    for n in names {
        if fs::symlink_metadata(repo.join(n))
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            ensure(
                cmd(&["git", "ls-files", "--", n], Some(repo))?.is_empty(),
                "shared dependency link must not be tracked",
            )?;
            if !text.lines().any(|l| l == format!("/{n}")) {
                text.push_str(&format!("\n/{n}\n"));
            }
        }
    }
    atomic(&p, text.as_bytes())
}
pub fn checked_run(repo: &Path, run: &Path) -> Result<Value> {
    let result = read(&run.join("result.json"))?;
    check_result(&result, repo)?;
    ensure(result["status"] == "prepared", "sources unfinished")?;
    let sources = source_inventory(repo)?;
    ensure(
        read(&run.join("source-sha256.json"))? == sources
            && read(&run.join("site-sha256.json"))? == site_inventory(repo)?,
        "checked inputs/outputs changed; rebuild without new authoring",
    )?;
    let r = read(&run.join("checkpoint.json"))?;
    let env = if run.join("envelope.json").is_file() {
        read(&run.join("envelope.json"))?
    } else {
        Value::Null
    };
    if env["publisher_stage"].is_object() || r["publisher_stage"].is_object() {
        ensure(
            env["publisher_stage"].is_object() && r["publisher_stage"] == env["publisher_stage"],
            "checked publisher stage changed; rebuild without new authoring",
        )?;
    }
    let completed: BTreeSet<_> = arr(&r["completed_checks"])
        .iter()
        .filter(|c| c["finished_at"].is_string())
        .map(|c| s(&c["name"]))
        .collect();
    ensure(
        r["state"] == "local_checks_passed"
            && r["active_check"].is_null()
            && r["last_failure"].is_null()
            && r["source_sha256"] == digest(&sources)
            && r["visualization"] == result["visualization"]
            && [
                "Validate EPUB editions",
                "Inspect rendered pages",
                "Inspect PDFs, slides and video",
            ]
            .iter()
            .all(|n| completed.contains(n)),
        "pinned build/inspection receipt incomplete",
    )?;
    check_material_products(
        &read(&repo.join("_site/mathesis-materials.json"))?,
        &result["visualization"],
    )?;
    Ok(r)
}

// The pinned renderer installs epubcheck==5.3.0 and smoke-tests its console
// entry point. Let that external package locate its own bundled JAR and libs.
// Native Rust retains edition policy, mandatory execution and failure receipts.
fn epubcheck_command(repo: &Path, override_jar: Option<&std::ffi::OsStr>) -> Result<Vec<String>> {
    if let Some(jar) = override_jar {
        let file = repo.join(Path::new(jar));
        ensure(
            file.is_file() && !fs::symlink_metadata(&file)?.file_type().is_symlink(),
            "EPUBCHECK_JAR is not a regular file; never fall back from an invalid override",
        )?;
        return Ok(vec![
            "java".into(),
            "-jar".into(),
            file.to_string_lossy().into_owned(),
        ]);
    }
    for base in [repo.join(".cache"), PathBuf::from("/opt/tbook/.cache")] {
        for entry in walkdir::WalkDir::new(base)
            .max_depth(8)
            .into_iter()
            .filter_map(|entry| entry.ok())
        {
            if entry.file_type().is_file()
                && entry.file_name().to_string_lossy().starts_with("epubcheck")
                && entry.path().extension().and_then(|s| s.to_str()) == Some("jar")
            {
                return Ok(vec![
                    "java".into(),
                    "-jar".into(),
                    entry.into_path().to_string_lossy().into_owned(),
                ]);
            }
        }
    }
    // This is the image's smoke-tested external interface. Its own launcher
    // locates the bundled JAR/libs; no Python layout or runtime download here.
    // stage_command uses the same supplied venv/PATH as the external tbook.
    Ok(vec!["epubcheck".into()])
}

fn validate_epub_editions(
    repo: &Path,
    run: &Path,
    book: &str,
    metadata: &toml::Value,
    validator: &[String],
) -> Result<()> {
    let version = metadata
        .get("version")
        .and_then(toml::Value::as_str)
        .ok_or_else(|| Error::Invalid("book version missing".into()))?;
    let editions = metadata
        .get("editions")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| Error::Invalid("book editions missing".into()))?;
    ensure(!editions.is_empty(), "configured EPUB editions empty")?;
    for edition in editions {
        let lang = edition
            .as_str()
            .ok_or_else(|| Error::Invalid("invalid book edition".into()))?;
        ensure(matches(r"^[A-Za-z0-9_-]+$", lang), "unsafe book edition")?;
        let epub = repo.join(format!("build/dist/{book}/{book}-{version}-{lang}.epub"));
        ensure(
            epub.is_file() && !fs::symlink_metadata(&epub)?.file_type().is_symlink(),
            "configured EPUB edition not built",
        )?;
        let mut args = validator.to_vec();
        args.push(epub.to_string_lossy().into_owned());
        stage_command(run, repo, "Validate EPUB editions", &args, 900)?;
    }
    Ok(())
}

fn stage_command(run: &Path, repo: &Path, name: &str, args: &[String], timeout: u64) -> Result<()> {
    let mut checkpoint = if run.join("checkpoint.json").exists() {
        read(&run.join("checkpoint.json"))?
    } else {
        json!({})
    };
    let active = json!({"name":name,"command":args,"started_at":now()});
    checkpoint["active_check"] = active.clone();
    write(&run.join("checkpoint.json"), &checkpoint)?;
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(run.join("operator-checks.log"))?;
    let mut c = Command::new(&args[0]);
    c.args(&args[1..])
        .current_dir(repo)
        .stdout(log.try_clone()?)
        .stderr(log);
    let mut path = format!(
        "{}:{}",
        repo.join(".venv/bin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    if let Ok(java) = std::env::var("JAVA_HOME") {
        path = format!("{java}/bin:{path}")
    }
    c.env("PATH", path)
        .env("FILM_WORKERS", "1")
        .env("OMP_NUM_THREADS", "1")
        .env("OPENBLAS_NUM_THREADS", "1")
        .env("VECLIB_MAXIMUM_THREADS", "1")
        .env("TBOOK_FILMS", "require");
    use std::os::unix::process::CommandExt;
    c.process_group(0);
    let mut child = c.spawn()?;
    let result = match child.wait_timeout(Duration::from_secs(timeout))? {
        Some(status) if status.success() => Ok(()),
        Some(status) => Err(Error::Command(format!("{name} exited {:?}", status.code()))),
        None => {
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGTERM);
            }
            if child.wait_timeout(Duration::from_secs(5))?.is_none() {
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                child.wait()?;
            }
            Err(Error::Command(format!("{name} timed out")))
        }
    };
    if let Err(e) = result {
        record_failure(run, name, &e)?;
        return Err(e);
    }
    let mut checkpoint = read(&run.join("checkpoint.json"))?;
    let mut done = active;
    done["finished_at"] = json!(now());
    if !checkpoint["completed_checks"].is_array() {
        checkpoint["completed_checks"] = json!([])
    }
    checkpoint["completed_checks"]
        .as_array_mut()
        .unwrap()
        .push(done);
    checkpoint.as_object_mut().unwrap().remove("active_check");
    write(&run.join("checkpoint.json"), &checkpoint)
}
pub fn record_failure(run: &Path, stage: &str, error: &Error) -> Result<()> {
    let mut c = if run.join("checkpoint.json").exists() {
        read(&run.join("checkpoint.json"))?
    } else {
        json!({})
    };
    let log = tail(&run.join("operator-checks.log"), 6000).unwrap_or_default();
    let tail = String::from_utf8_lossy(&log);
    c["last_failure"] = json!({"stage":stage,"reason":error.to_string().chars().take(1000).collect::<String>(),"observed_at":now(),"output_tail":tail});
    c["state"] = json!("needs_attention");
    write(&run.join("checkpoint.json"), &c)
}
pub fn validate_run(repo: &Path, run: &Path, build: bool) -> Result<Value> {
    if !build {
        return checked_run(repo, run);
    }
    let result = read(&run.join("result.json"))?;
    check_result(&result, repo)?;
    ensure(result["status"] == "prepared", "source needs attention")?;
    // These are generated receipts, outside the paper. Previously completed
    // inventories/reports must not survive as current evidence of a failed retry.
    for name in [
        "source-sha256.json",
        "site-sha256.json",
        "qa/browser.json",
        "qa/pdfs.json",
        "qa/videos.json",
    ] {
        let path = confined(run, name)?;
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                ensure(m.is_file(), "generated QA receipt is not a regular file")?;
                fs::remove_file(path)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    write(
        &run.join("checkpoint.json"),
        &json!({"state":"rebuilding_products","started_at":now()}),
    )?;
    configure_links(repo)?;
    let mapping = read(&repo.join(".mathesis/book.json"))?;
    let book = s(&mapping["book"]);
    let env = read(&run.join("envelope.json"))?;
    let template = env["template_path"].as_str().map(Path::new);
    let site_config: toml::Value = toml::from_str(&fs::read_to_string(repo.join("site.toml"))?)
        .map_err(|e| Error::Invalid(format!("invalid site config: {e}")))?;
    if let Some(hook) = site_config.get("site").and_then(|v| v.get("post_build")) {
        let hook_text = hook.to_string();
        ensure(
            !(hook_text.contains("docs/layer-mathesis/scripts/") && hook_text.contains(".py")),
            "saved template still has a Mathesis Python site hook; reconcile its original sources with the admitted native production template before host rendering",
        )?;
    }
    for (name, args) in [
        ("paper front", paper_args_at(repo, &["front"], template)?),
        (
            "paper check",
            paper_args_at(repo, &["check", "--complete"], template)?,
        ),
        ("tbook check", vec!["./tbook".into(), "check".into()]),
    ] {
        stage_command(run, repo, name, &args, 900)?;
    }
    let films = glob::glob(&format!(
        "{}/books/{book}/films/*/film.json",
        repo.display()
    ))
    .map_err(|e| Error::Invalid(e.to_string()))?
    .collect::<std::result::Result<Vec<_>, _>>()
    .map_err(|e| Error::Invalid(e.to_string()))?;
    for f in &films {
        if !f.parent().unwrap().join("poster.jpg").is_file() {
            stage_command(
                run,
                repo,
                "film poster",
                &[
                    "theme/film/film.sh".into(),
                    f.parent().unwrap().to_string_lossy().into_owned(),
                    "poster".into(),
                ],
                900,
            )?;
        }
    }
    if !films.is_empty() {
        for f in &films {
            let mut meta = read(f)?;
            let name = s(&meta["outputs"]["narrated_720p"]);
            safe_path(name)?;
            ensure(!name.contains('/'), "unsafe film output")?;
            let output = repo
                .join("build/films")
                .join(book)
                .join(f.parent().unwrap().file_name().unwrap())
                .join(name);
            if !output.is_file() {
                stage_command(
                    run,
                    repo,
                    "Measure narration durations",
                    &[
                        "theme/film/film.sh".into(),
                        f.parent().unwrap().to_string_lossy().into_owned(),
                        "tts".into(),
                    ],
                    900,
                )?;
                let timeline = read(&f.parent().unwrap().join("out/timeline.json"))?;
                update_duration(&mut meta, timeline["duration"].as_f64().unwrap_or(f64::NAN))?;
                write(f, &meta)?;
            }
        }
        stage_command(
            run,
            repo,
            "tbook build films",
            &[
                "./tbook".into(),
                "build".into(),
                "films".into(),
                "--book".into(),
                book.into(),
            ],
            10800,
        )?;
        let mut changed = false;
        for f in &films {
            let mut meta = read(f)?;
            let output = repo
                .join("build/films")
                .join(book)
                .join(f.parent().unwrap().file_name().unwrap())
                .join(s(&meta["outputs"]["narrated_720p"]));
            let seconds = cmd(
                &[
                    "ffprobe",
                    "-v",
                    "error",
                    "-show_entries",
                    "format=duration",
                    "-of",
                    "default=noprint_wrappers=1:nokey=1",
                    &output.to_string_lossy(),
                ],
                None,
            )?
            .parse::<f64>()
            .map_err(|_| Error::Invalid("invalid film duration".into()))?;
            if update_duration(&mut meta, seconds)? {
                write(f, &meta)?;
                changed = true;
            }
        }
        if changed {
            stage_command(
                run,
                repo,
                "Rebuild films with measured durations",
                &[
                    "./tbook".into(),
                    "build".into(),
                    "films".into(),
                    "--book".into(),
                    book.into(),
                ],
                10800,
            )?;
        }
    }
    for target in ["html", "pdf", "epub", "slides", "viz", "site"] {
        if target == "viz" && result["visualization"]["decision"] != "built" {
            continue;
        }
        stage_command(
            run,
            repo,
            &format!("tbook build {target}"),
            &[
                "./tbook".into(),
                "build".into(),
                target.into(),
                "--book".into(),
                book.into(),
            ],
            10800,
        )?;
    }
    // Direct validator exit is mandatory; upstream optional skips never count.
    let config: toml::Value = toml::from_str(&fs::read_to_string(
        repo.join(format!("books/{book}/book.toml")),
    )?)
    .map_err(|e| Error::Invalid(format!("invalid book config: {e}")))?;
    let epub_enabled = config
        .get("outputs")
        .and_then(|v| v.get("epub"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(true);
    if epub_enabled {
        let metadata = config
            .get("book")
            .ok_or_else(|| Error::Invalid("book metadata missing".into()))?;
        let validator = epubcheck_command(repo, std::env::var_os("EPUBCHECK_JAR").as_deref())?;
        validate_epub_editions(repo, run, book, metadata, &validator)?;
    } else {
        let mut c = read(&run.join("checkpoint.json"))?;
        if !c["completed_checks"].is_array() {
            c["completed_checks"] = json!([])
        }
        c["completed_checks"].as_array_mut().unwrap().push(json!({"name":"Validate EPUB editions","finished_at":now(),"configuration":"outputs.epub=false; no EPUB product configured"}));
        write(&run.join("checkpoint.json"), &c)?;
    }
    stage_command(
        run,
        repo,
        "Inspect rendered pages",
        &[
            "node".into(),
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("scripts/paper_site_qa.cjs")
                .to_string_lossy()
                .into_owned(),
            repo.to_string_lossy().into_owned(),
            run.join("qa").to_string_lossy().into_owned(),
        ],
        900,
    )?;
    stage_command(
        run,
        repo,
        "Inspect PDFs, slides and video",
        &[
            std::env::current_exe()?.to_string_lossy().into_owned(),
            "paper-products".into(),
            repo.to_string_lossy().into_owned(),
            run.join("qa").to_string_lossy().into_owned(),
        ],
        900,
    )?;
    let plan = plan(repo, Some(&repo.join("_site")))?;
    ensure(
        arr(&plan["units"])
            .iter()
            .filter(|u| {
                u["unit"] == "story"
                    || u["unit"] == "slides"
                    || (!films.is_empty() && u["unit"] == "video")
            })
            .all(|u| u["state"] == "built"),
        "story/slides/film not built",
    )?;
    check_material_products(
        &read(&repo.join("_site/mathesis-materials.json"))?,
        &result["visualization"],
    )?;
    write(&run.join("content-plan.json"), &plan)?;
    write(&run.join("site-sha256.json"), &site_inventory(repo)?)?;
    let sources = source_inventory(repo)?;
    write(&run.join("source-sha256.json"), &sources)?;
    let mut complete = json!({"state":"local_checks_passed","finished_at":now(),"publication":"not_performed","proof_certification":"not_performed","visualization":result["visualization"],"source_sha256":digest(&sources),"completed_checks":read(&run.join("checkpoint.json"))?["completed_checks"]});
    if env["publisher_stage"].is_object() {
        complete["publisher_stage"] = env["publisher_stage"].clone();
    }
    write(&run.join("checkpoint.json"), &complete)?;
    Ok(complete)
}
fn update_duration(meta: &mut Value, seconds: f64) -> Result<bool> {
    ensure(
        seconds.is_finite() && seconds >= 1.,
        "invalid narration duration",
    )?;
    let n = seconds.round() as u64;
    let duration = format!("{}:{:02}", n / 60, n % 60);
    let changed = meta["duration"] != duration;
    meta["duration"] = json!(duration);
    Ok(changed)
}
pub fn previous_attempt(workspace: &Path, p: &Value) -> Result<Option<PathBuf>> {
    let pattern = format!(
        "{}/runs/{}/*/checkpoint.json",
        workspace.display(),
        s(&p["id"])
    );
    let paths = glob::glob(&pattern)
        .map_err(|e| Error::Invalid(e.to_string()))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| Error::Invalid(e.to_string()))?;
    ensure(
        paths.len() <= 1,
        "multiple saved attempts require inspection",
    )?;
    if let Some(path) = paths.first() {
        let run = path.parent().unwrap().to_path_buf();
        ensure(
            read(&run.join("envelope.json"))?["identity"]["paper"] == *p,
            "saved attempt differs from cohort",
        )?;
        Ok(Some(run))
    } else {
        Ok(None)
    }
}
pub fn run_author(repo: &Path, run: &Path, model: Option<&str>) -> Result<()> {
    let mut c = Command::new("codex");
    let env = read(&run.join("envelope.json"))?;
    let template = env["template_path"].as_str().map(Path::new);
    let control = paper_args_at(repo, &[], template)?;
    c.env("MATHESIS_LAYER_CONTROL", &control[0]);
    c.args([
        "exec",
        "-C",
        &repo.to_string_lossy(),
        "-s",
        "danger-full-access",
        "-c",
        "approval_policy=\"never\"",
        "--json",
        "--color",
        "never",
        "--output-schema",
        &run.join("result-schema.json").to_string_lossy(),
        "-o",
        &run.join("result.json").to_string_lossy(),
    ]);
    if let Some(m) = model {
        c.args(["--model", m]);
    }
    c.arg("-")
        .stdin(fs::File::open(run.join("prompt.txt"))?)
        .stdout(fs::File::create(run.join("worker.jsonl"))?)
        .stderr(fs::File::create(run.join("worker.stderr"))?);
    let status = c.status()?;
    ensure(
        status.success(),
        "author process failed; inspect saved transcript without restart",
    )
}
pub fn run_paper(
    workspace: &Path,
    p: &Value,
    template: &Path,
    allow: bool,
    model: Option<&str>,
    toolchain: Option<&Path>,
    source_only: bool,
) -> Result<Value> {
    if let Some(run) = previous_attempt(workspace, p)? {
        let env = read(&run.join("envelope.json"))?;
        ensure(
            read(&run.join("checkpoint.json"))?["state"] == "local_checks_passed",
            "existing attempt requires inspection; use its run path",
        )?;
        return checked_run(Path::new(s(&env["repository_path"])), &run);
    }
    let (repo, run, _) = prepare(workspace, p, template, allow, toolchain, None, None)?;
    ensure(
        !run.join("checkpoint.json").exists(),
        "existing attempt requires inspection",
    )?;
    write(
        &run.join("checkpoint.json"),
        &json!({"state":"authoring","started_at":now()}),
    )?;
    let result = (|| {
        run_author(&repo, &run, model)?;
        if source_only {
            let r = read(&run.join("result.json"))?;
            check_result(&r, &repo)?;
            ensure(r["status"] == "prepared", "unfinished authored sources")?;
            Ok(
                json!({"state":"sources_prepared","visualization":r["visualization"],"proof_certification":"not_performed","publication":"not_performed"}),
            )
        } else {
            validate_run(&repo, &run, true)
        }
    })();
    match result {
        Ok(state) => {
            write(&run.join("checkpoint.json"), &state)?;
            Ok(state)
        }
        Err(e) => {
            record_failure(&run, "author_or_host_validation", &e)?;
            Err(e)
        }
    }
}
pub fn video(
    workspace: &Path,
    p: &Value,
    template: &Path,
    toolchain: Option<&Path>,
    model: Option<&str>,
) -> Result<Value> {
    let run = previous_attempt(workspace, p)?
        .ok_or_else(|| Error::Invalid("check story/slides before missing film".into()))?;
    let env = read(&run.join("envelope.json"))?;
    let repo = Path::new(s(&env["repository_path"]));
    checked_run(repo, &run)?;
    let plan = read(&run.join("content-plan.json"))?;
    if arr(&plan["units"])
        .iter()
        .any(|r| r["unit"] == "video" && r["state"] == "built")
    {
        return read(&run.join("checkpoint.json"));
    }
    let m = read(&repo.join(".mathesis/book.json"))?;
    let book = s(&m["book"]);
    let product = run.join("video");
    ensure(
        !product.exists(),
        "saved film attempt requires inspection, not another model",
    )?;
    authored_workspace(
        workspace,
        p,
        template,
        Path::new(s(&env["source_repository_path"])),
        &run,
        toolchain,
    )?;
    let before = source_inventory(repo)?;
    fs::create_dir_all(&product)?;
    write(
        &product.join("base-checkpoint.json"),
        &read(&run.join("checkpoint.json"))?,
    )?;
    write(
        &product.join("envelope.json"),
        &json!({"schema":"mathesis.paper-video-envelope.v1","paper":p,"base_run":run,"repository_path":repo,"source_sha256":digest(&before),"publication_authorized":false,"request_registration_authorized":false,"concurrency":1}),
    )?;
    write(
        &product.join("result-schema.json"),
        &json!({"type":"object","additionalProperties":false,"properties":{"status":{"type":"string","enum":["prepared","needs_attention"]},"summary":{"type":"string"},"outputs":{"type":"array","items":{"type":"string"}},"remaining":{"type":"array","items":{"type":"string"}}},"required":["status","summary","outputs","remaining"]}),
    )?;
    atomic(&product.join("prompt.txt"),format!("Produce ONLY the missing narrated film for this ONE accepted paper. Read {}/envelope.json, installed Mathesis media/book-film skills and checked English/Chinese story. Work only in books/{book}/films/. Reuse exact mathematics, Lean scope, attribution and checked story/slides. Prepare one focused 1–3 minute film.json, aligned English/Chinese script.json, meaningful scenes.js and poster through the installed engine. No full TTS/render, dependencies, agents, requests, pushes, DOI/deploy/correspondence/credit. Host embeds both languages and builds/inspects the actual MP4. Return raw source FILE paths. Save evidence outside the paper at {}.",product.display(),product.display()).as_bytes())?;
    write(
        &run.join("checkpoint.json"),
        &json!({"state":"media_authoring","product_run":product,"started_at":now()}),
    )?;
    let result = (|| {
        run_author(repo, &product, model)?;
        let r = read(&product.join("result.json"))?;
        let after = source_inventory(repo)?;
        let prefix = format!("books/{book}/films/");
        for n in object(&before)?.keys().chain(object(&after)?.keys()) {
            ensure(
                before[n] == after[n] || n.starts_with(&prefix),
                "film worker changed checked non-film sources",
            )?;
        }
        ensure(
            r["status"] == "prepared"
                && !arr(&r["outputs"]).is_empty()
                && arr(&r["outputs"]).iter().all(|n| s(n).starts_with(&prefix)),
            "film not prepared in exact scope",
        )?;
        let films = glob::glob(&format!(
            "{}/books/{book}/films/*/film.json",
            repo.display()
        ))
        .map_err(|e| Error::Invalid(e.to_string()))?
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| Error::Invalid(e.to_string()))?;
        ensure(films.len() == 1, "one focused film required")?;
        let id = films[0]
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy();
        for (lang, lead, caption) in [
            (
                "en",
                "The short film below introduces the question and the idea behind the argument.",
                "A narrated introduction to the question and its mathematical mechanism.",
            ),
            (
                "zh",
                "下面的短片介绍问题的来由，以及论证背后的关键想法。",
                "通过旁白与图示，介绍问题和它背后的数学机制。",
            ),
        ] {
            let p = repo.join(format!("books/{book}/{lang}/README.md"));
            let mut text = fs::read_to_string(&p)?;
            let marker = format!("::: {{.film src=\"{id}\"}}");
            if !text.contains(&marker) {
                text.push_str(&format!("\n\n{lead}\n\n{marker}\n{caption}\n:::\n"));
                atomic(&p, text.as_bytes())?;
            }
        }
        validate_run(repo, &run, true)
    })();
    match result {
        Ok(v) => {
            write(&product.join("checkpoint.json"), &v)?;
            Ok(v)
        }
        Err(e) => {
            record_failure(&run, "film_author_or_validation", &e)?;
            Err(e)
        }
    }
}
pub fn preview(workspace: &Path, cohort: &Value) -> Result<PathBuf> {
    let output = workspace.join("preview");
    fs::create_dir_all(&output)?;
    let mut rows = String::new();
    let mut ready = 0;
    let mut videos = 0;
    for p in arr(&cohort["papers"]) {
        let mut links = Vec::new();
        let mut status = "Pending".to_owned();
        if let Some(run) = previous_attempt(workspace, p)? {
            let checkpoint = read(&run.join("checkpoint.json"))?;
            status = s(&checkpoint["state"]).into();
            if checkpoint["state"] == "local_checks_passed" {
                let env = read(&run.join("envelope.json"))?;
                let repo = Path::new(s(&env["repository_path"]));
                checked_run(repo, &run)?;
                let m = read(&repo.join("_site/mathesis-materials.json"))?;
                let slug = s(&p["repository"]).split('/').nth(1).unwrap();
                let dest = output.join(slug);
                if !dest.exists() {
                    std::os::unix::fs::symlink(repo.join("_site"), dest)?;
                }
                if let Some(reading) = m["reading"].as_object() {
                    for (lang, url) in reading {
                        links.push(format!(
                            "<a href=\"/{}/{}\">{}</a>",
                            html(slug),
                            html(s(url).strip_prefix(s(&m["site_url"])).unwrap_or("")),
                            html(lang)
                        ));
                    }
                }
                for slide in arr(&m["slides"]) {
                    links.push(format!(
                        "<a href=\"/{}/{}\">Slides ({})</a>",
                        html(slug),
                        html(
                            s(&slide["pdf_url"])
                                .strip_prefix(s(&m["site_url"]))
                                .unwrap_or("")
                        ),
                        html(s(&slide["language"]))
                    ));
                }
                for video in arr(&m["videos"]) {
                    links.push(format!(
                        "<a href=\"/{}/{}\">Narrated video</a>",
                        html(slug),
                        html(
                            s(&video["url"])
                                .strip_prefix(s(&m["site_url"]))
                                .unwrap_or("")
                        )
                    ));
                }
                ready += 1;
                if !arr(&m["videos"]).is_empty() {
                    videos += 1;
                }
                status = format!(
                    "Story and slides checked · video {}",
                    if arr(&m["videos"]).is_empty() {
                        "pending"
                    } else {
                        "checked"
                    }
                );
            }
        }
        rows.push_str(&format!(
            "<li><h2>{}</h2><p>Version {} · {}</p><nav>{}</nav></li>",
            html(s(&p["title"])),
            p["version"],
            html(&status),
            links.join(" · ")
        ));
    }
    atomic(&output.join("index.html"),format!("<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Mathesis local paper previews</title><h1>Mathesis local paper previews</h1><p>{ready} of {} papers have locally checked stories and slides; {videos} have checked narrated video. These are local previews, not publication or proof receipts.</p><ul>{rows}</ul></html>",arr(&cohort["papers"]).len()).as_bytes())?;
    Ok(output)
}
pub fn promote(run: &Path, catalog: &Path, output: &Path) -> Result<Value> {
    let env = read(&run.join("envelope.json"))?;
    let p = &env["identity"]["paper"];
    let source = Path::new(s(&env["source_repository_path"]));
    let authored = Path::new(s(&env["repository_path"]));
    ensure(
        source != authored
            && !output.exists()
            && !output.starts_with(source)
            && !source.starts_with(output)
            && !output.starts_with(authored)
            && !authored.starts_with(output)
            && !output.starts_with(catalog)
            && !catalog.starts_with(output),
        "promotion output must be fresh and outside sources",
    )?;
    checked_run(authored, run)?;
    ensure(
        cmd(&["git", "remote", "get-url", "origin"], Some(source))?.trim_end_matches(".git")
            == format!("https://github.com/{}", s(&p["repository"])),
        "source repository differs",
    )?;
    let commit = cmd(&["git", "rev-parse", "HEAD"], Some(source))?;
    let tree = migration_tree(
        &tracked_tree(source)?,
        &tracked_tree(authored)?,
        s(&p["id"]),
        &p["version"],
        &commit,
    )?;
    fs::create_dir_all(output)?;
    let checkout = output.join("repository");
    run_git(
        catalog,
        &[
            "clone",
            "--no-hardlinks",
            &source.to_string_lossy(),
            &checkout.to_string_lossy(),
        ],
    )?;
    run_git(
        &checkout,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("https://github.com/{}.git", s(&p["repository"])),
        ],
    )?;
    run_git(
        &checkout,
        &["switch", "-c", "content/accepted-paper-products"],
    )?;
    let old = working_tree(&checkout)?;
    for n in old.keys() {
        if !tree.contains_key(n) {
            fs::remove_file(checkout.join(n))?;
        }
    }
    for (n, (d, m)) in &tree {
        put_file(&checkout.join(n), d, m)?;
    }
    let mut control = read(&catalog.join("publisher.json"))?;
    let mut books = arr(&control["book_works"])
        .iter()
        .map(|v| s(v).to_owned())
        .collect::<BTreeSet<_>>();
    ensure(
        books.insert(s(&p["id"]).into()),
        "publisher already treats paper as authored book",
    )?;
    control["book_works"] = json!(books);
    write(&output.join("publisher-proposal.json"), &control)?;
    let record = json!({"schema":"mathesis.local-content-promotion.v1","work":p["id"],"version":p["version"],"repository":p["repository"],"source_commit":commit,"authored_commit":cmd(&["git","rev-parse","HEAD"],Some(authored))?,"run":run,"publisher_before_sha256":sha(&fs::read(catalog.join("publisher.json"))?),"publisher_update_required_before_publication":true,"publication":"not_performed","files":tree.iter().map(|(n,(d,m))|(n.clone(),json!({"sha256":sha(d),"mode":m}))).collect::<serde_json::Map<_,_>>()});
    write(&output.join("promotion.json"), &record)?;
    Ok(record)
}

#[cfg(test)]
mod epubcheck_tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf, toml::Value) {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("paper with spaces");
        let run = temp.path().join("run");
        fs::create_dir_all(repo.join(".venv/bin")).unwrap();
        fs::create_dir_all(repo.join("build/dist/paper")).unwrap();
        fs::create_dir_all(&run).unwrap();
        for lang in ["en", "zh"] {
            fs::write(
                repo.join(format!("build/dist/paper/paper-2-{lang}.epub")),
                b"fixture",
            )
            .unwrap();
        }
        let metadata = toml::from_str("version='2'\neditions=['en','zh']\n").unwrap();
        (temp, repo, run, metadata)
    }

    fn executable(path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn epubcheck_override_cache_and_external_cli_contract() {
        let (_temp, repo, _run, _metadata) = fixture();
        assert_eq!(epubcheck_command(&repo, None).unwrap(), ["epubcheck"]);
        let jar = repo.join(".cache/epubcheck-5.3.0/epubcheck.jar");
        fs::create_dir_all(jar.parent().unwrap()).unwrap();
        fs::write(&jar, b"resource fixture").unwrap();
        assert_eq!(
            epubcheck_command(&repo, None).unwrap(),
            ["java", "-jar", &jar.to_string_lossy()]
        );
        // The explicit operator path keeps priority, including versioned names.
        let override_jar = repo.join("epubcheck-operator.jar");
        fs::write(&override_jar, b"override fixture").unwrap();
        assert_eq!(
            epubcheck_command(&repo, Some(override_jar.as_os_str())).unwrap()[2],
            override_jar.to_string_lossy()
        );
        let absent = repo.join("absent.jar");
        assert!(epubcheck_command(&repo, Some(absent.as_os_str())).is_err());
        let linked = repo.join("linked.jar");
        symlink(&override_jar, &linked).unwrap();
        assert!(epubcheck_command(&repo, Some(linked.as_os_str())).is_err());
    }

    #[test]
    fn epubcheck_cli_runs_every_edition_and_records_real_process_receipts() {
        let (_temp, repo, run, metadata) = fixture();
        executable(
            &repo.join(".venv/bin/epubcheck"),
            r#"
[ "$#" -eq 1 ] || exit 12
[ -f "$1" ] || exit 13
printf '%s\n' "$1" >> validated-editions
"#,
        );
        let validator = epubcheck_command(&repo, None).unwrap();
        validate_epub_editions(&repo, &run, "paper", &metadata, &validator).unwrap();
        let checked = fs::read_to_string(repo.join("validated-editions")).unwrap();
        assert_eq!(checked.lines().count(), 2);
        assert!(checked.contains("paper-2-en.epub"));
        assert!(checked.contains("paper-2-zh.epub"));
        let receipt = read(&run.join("checkpoint.json")).unwrap();
        let checks = receipt["completed_checks"].as_array().unwrap();
        assert_eq!(checks.len(), 2);
        for check in checks {
            assert_eq!(check["command"][0], "epubcheck");
            assert!(check["finished_at"].is_string());
        }
        assert!(receipt["active_check"].is_null());
        assert!(receipt["last_failure"].is_null());
    }

    #[test]
    fn epubcheck_rejection_missing_executable_and_edition_guards_never_pass() {
        let (_temp, repo, run, metadata) = fixture();
        executable(
            &repo.join(".venv/bin/epubcheck"),
            r#"
case "$1" in *-zh.epub) echo 'validator/package/Java failure' >&2; exit 23;; esac
"#,
        );
        let validator = epubcheck_command(&repo, None).unwrap();
        let error =
            validate_epub_editions(&repo, &run, "paper", &metadata, &validator).unwrap_err();
        assert!(error.to_string().contains("Some(23)"));
        let receipt = read(&run.join("checkpoint.json")).unwrap();
        assert_eq!(receipt["state"], "needs_attention");
        assert_eq!(receipt["completed_checks"].as_array().unwrap().len(), 1);
        assert_eq!(receipt["last_failure"]["stage"], "Validate EPUB editions");
        assert!(receipt["last_failure"]["output_tail"]
            .as_str()
            .unwrap()
            .contains("validator/package/Java failure"));
        assert!(receipt["active_check"]["command"][1]
            .as_str()
            .unwrap()
            .ends_with("-zh.epub"));

        let missing_run = run.join("missing-cli");
        fs::create_dir_all(&missing_run).unwrap();
        let missing = vec![repo
            .join("not-installed/epubcheck")
            .to_string_lossy()
            .into_owned()];
        assert!(validate_epub_editions(&repo, &missing_run, "paper", &metadata, &missing).is_err());
        assert!(read(&missing_run.join("checkpoint.json")).unwrap()["completed_checks"].is_null());
        let zh = repo.join("build/dist/paper/paper-2-zh.epub");
        fs::remove_file(&zh).unwrap();
        assert!(validate_epub_editions(&repo, &run, "paper", &metadata, &validator).is_err());
        symlink(repo.join("build/dist/paper/paper-2-en.epub"), &zh).unwrap();
        assert!(validate_epub_editions(&repo, &run, "paper", &metadata, &validator).is_err());
        for bad in [
            "version='2'\neditions=[]",
            "version='2'\neditions=['../en']",
            "version='2'\neditions=[1]",
        ] {
            assert!(validate_epub_editions(
                &repo,
                &run,
                "paper",
                &toml::from_str(bad).unwrap(),
                &validator
            )
            .is_err());
        }
    }
}
