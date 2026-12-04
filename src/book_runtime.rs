//! Consumer adaptation of the admitted template, using its existing updater and
//! native migrations. This module does not interpret/reimplement legacy hooks.
use crate::{
    collection,
    common::*,
    content,
    github::{Api, State},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const CONFIG: &str = "template.d/mathesis.toml";
const MANIFEST: &str = "template.d/mathesis.manifest.json";

mod source_restore;
pub(crate) use source_restore::check_saved_site_hook;

#[derive(Default)]
pub struct Update {
    pub files: BTreeMap<String, Vec<u8>>,
    pub modes: BTreeMap<String, String>,
    pub managed: BTreeSet<String>,
}

/// One apply invocation's runtime selection. Book projections and ownership
/// checks remain independent; only the admitted launcher's executable is reused.
#[derive(Default)]
pub struct Runtime {
    resolved: Option<(PathBuf, String, PathBuf)>,
}

impl Runtime {
    pub(crate) fn binary(&mut self, template: &Path, revision: &str, repo: &str) -> Result<&Path> {
        if self.resolved.is_none() {
            let launcher = template.join("docs/layer-mathesis/mathesis");
            let identity = checked_output(
                Command::new("bash")
                    .arg(&launcher)
                    .arg("runtime-identity")
                    .output()?,
                repo,
                "runtime resolution",
            )?;
            let identity = std::str::from_utf8(&identity)
                .map_err(|_| Error::Invalid("native runtime identity is not UTF-8".into()))?
                .trim();
            ensure(
                matches(r"^[a-f0-9]{64}$", identity),
                "admitted launcher returned an invalid native runtime identity",
            )?;
            // d4dbffe's launcher owns this source-addressed cache layout. Resolve
            // only after it has built/validated the executable, then pass it back
            // through its supported BIN boundary, never execute a guessed path.
            let binary = std::env::var_os("MATHESIS_LAYER_BIN")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    template.join(format!(
                        ".cache/mathesis-layer/{identity}/target/release/mathesis-layer"
                    ))
                })
                .canonicalize()?;
            let verified = checked_output(
                Command::new("bash")
                    .arg(&launcher)
                    .arg("runtime-identity")
                    .env("MATHESIS_LAYER_BIN", &binary)
                    .env("MATHESIS_LAYER_NO_BUILD", "1")
                    .output()?,
                repo,
                "resolved runtime validation",
            )?;
            ensure(
                verified == format!("{identity}\n").as_bytes(),
                "resolved native runtime identity changed",
            )?;
            self.resolved = Some((template.into(), revision.into(), binary));
        }
        let (selected_template, selected_revision, binary) = self.resolved.as_ref().unwrap();
        ensure(
            selected_template == template && selected_revision == revision,
            "native runtime reuse requires the same admitted template revision",
        )?;
        Ok(binary)
    }
}

fn config(data: &[u8]) -> Result<Value> {
    let text = std::str::from_utf8(data)
        .map_err(|_| Error::Invalid("template config is not UTF-8".into()))?;
    let parsed: toml::Value = toml::from_str(text).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(serde_json::to_value(parsed)?)
}
fn owned(name: &str, cfg: &Value) -> bool {
    arr(&cfg["managed"]["paths"]).iter().any(|p| {
        let p = s(p);
        if p.ends_with('/') {
            name.starts_with(p)
        } else {
            name == p
        }
    })
}
fn execute(command: &mut Command, repo: &str, phase: &str) -> Result<Vec<u8>> {
    let context = format!("{repo}: native Mathesis layer {phase}");
    checked_output(
        crate::metadata_process::output(command, &context)?,
        repo,
        phase,
    )
}

fn checked_output(output: std::process::Output, repo: &str, phase: &str) -> Result<Vec<u8>> {
    if !output.status.success() {
        let detail = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return Err(Error::Conflict(format!("{repo}: native Mathesis layer {phase} failed; preserve custom hooks/files and resolve with the book/layer owner using tbook template update --layer mathesis (never --force). No book transaction applied. {}", &detail[detail.floor_char_boundary(detail.len().saturating_sub(8000))..])));
    }
    Ok(output.stdout)
}

/// Plan only: GETs and disposable local work. Caller includes additions/deletions
/// in its existing optimistic Git transaction; no publication/provider side effect.
/// `overrides` carries the existing alias adapter's site/README changes.
pub fn plan(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    template: &Path,
    overrides: &BTreeMap<String, Vec<u8>>,
) -> Result<Update> {
    plan_with_runtime(
        api,
        repo,
        remote,
        template,
        overrides,
        &mut Runtime::default(),
    )
}

pub fn plan_with_runtime(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    template: &Path,
    overrides: &BTreeMap<String, Vec<u8>>,
    runtime: &mut Runtime,
) -> Result<Update> {
    let entries = &remote.entries;
    let installed = entries.contains_key(CONFIG) || entries.contains_key(MANIFEST);
    if !installed {
        ensure(!entries.keys().any(|p| p.starts_with("docs/layer-mathesis/") || p.starts_with(".github/workflows/layer-mathesis-")),
            format!("{repo}: Mathesis callers have no verifiable layer ownership; book owner must restore template.d/mathesis metadata"))?;
        if let Some(entry) = entries.get("site.toml") {
            let bytes = match overrides.get("site.toml") {
                Some(b) => b.clone(),
                None => api.blob(repo, entry)?,
            };
            let site = config(&bytes)?;
            ensure(!arr(&site["site"]["post_build"]).iter().any(|v| s(v).contains("docs/layer-mathesis/")),
                format!("{repo}: orphan Mathesis site hook has no verifiable layer ownership; restore original layer metadata before native cutover"))?;
        }
        // Ordinary collection/pending-book repositories have no layer caller.
        return Ok(Update::default());
    }
    let template = template.canonicalize()?;
    let revision = cmd(&["git", "rev-parse", "HEAD"], Some(&template))?;
    full_sha(&revision)?;
    ensure(
        cmd(
            &["git", "status", "--porcelain", "--untracked-files=no"],
            Some(&template),
        )?
        .is_empty(),
        "admitted template has tracked modifications",
    )?;
    let config_bytes = fs::read(template.join(CONFIG))?;
    let cfg = config(&config_bytes)?;
    ensure(
        cfg["template"]["name"] == "mathesis"
            && cfg["template"]["repo"] == "mathesis-papers/paper-template",
        "admitted Mathesis template identity differs",
    )?;
    let current = read(&template.join(MANIFEST))?;
    ensure(
        current["schema"] == "trureturing-books.template-manifest.v1"
            && current["template"] == "mathesis",
        "admitted Mathesis manifest identity differs",
    )?;
    let old_entry = entries.get(MANIFEST).ok_or_else(|| {
        Error::Conflict(format!(
            "{repo}: missing {MANIFEST}; restore original ownership before native cutover"
        ))
    })?;
    let old: Value = serde_json::from_slice(&api.blob(repo, old_entry)?)?;
    ensure(
        old["schema"] == current["schema"] && old["template"] == current["template"],
        "installed Mathesis ownership identity differs",
    )?;
    let mut managed: BTreeSet<_> = object(&old["files"])?
        .keys()
        .chain(object(&current["files"])?.keys())
        .cloned()
        .collect();
    for n in &managed {
        safe_path(n)?;
        ensure(
            owned(n, &cfg),
            format!("{repo}: Mathesis manifest claims outside admitted layer ownership: {n}"),
        )?;
    }
    for n in entries.keys() {
        if owned(n, &cfg) && !managed.contains(n) {
            return Err(Error::Conflict(format!("{repo}: unrecognized Mathesis layer file {n}; preserve it and reconcile with the layer owner before native cutover")));
        }
    }
    managed.extend([CONFIG.into(), MANIFEST.into()]);
    // Include only machinery, ownership/config metadata and inputs to the native
    // front generator. Frozen archives, books and historical versions never move.
    let mut selected = managed.clone();
    selected.extend(
        [
            "template.toml",
            "site.toml",
            "README.md",
            "paper.json",
            ".mathesis/generated.json",
            ".mathesis/book.json",
            ".mathesis/review.json",
        ]
        .map(str::to_owned),
    );
    selected.extend(
        entries
            .keys()
            .filter(|p| {
                p.starts_with("template.d/")
                    && (p.ends_with(".toml") || p.ends_with(".manifest.json"))
            })
            .cloned(),
    );
    selected.extend(
        entries
            .keys()
            .filter(|p| p.starts_with(".github/workflows/"))
            .cloned(),
    );
    selected.extend(
        entries
            .keys()
            .filter(|p| {
                p.starts_with("books/")
                    && ["/deck.toml", "/film.json", "/index.html", "/.gitkeep"]
                        .iter()
                        .any(|suffix| p.ends_with(suffix))
            })
            .cloned(),
    );
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let mut before = content::Tree::new();
    for n in selected {
        if let Some(e) = entries.get(&n) {
            ensure(
                e["type"] == "blob" && matches!(s(&e["mode"]), "100644" | "100755"),
                format!("{repo}: unsupported layer migration input mode: {n}"),
            )?;
            let bytes = match overrides.get(&n) {
                Some(b) => b.clone(),
                None => api.blob(repo, e)?,
            };
            put_file(&root.join(&n), &bytes, s(&e["mode"]))?;
            before.insert(n, (bytes, s(&e["mode"]).into()));
        }
    }
    ensure(
        before.contains_key(CONFIG),
        format!("{repo}: missing {CONFIG}; restore original layer configuration"),
    )?;
    let mut installed_cfg = config(&before[CONFIG].0)?;
    let old_version = s(&installed_cfg["template"]["version"]);
    let expected_config = String::from_utf8_lossy(&before[CONFIG].0).replacen(
        &format!("version = \"{old_version}\""),
        &format!("version = \"{}\"", s(&cfg["template"]["version"])),
        1,
    );
    ensure(expected_config.trim() == String::from_utf8_lossy(&config_bytes).trim(),
        format!("{repo}: customized Mathesis layer configuration bytes; preserve comments/edits and reconcile with the layer owner"))?;
    installed_cfg["template"]["version"] = cfg["template"]["version"].clone();
    ensure(installed_cfg == cfg, format!("{repo}: customized Mathesis layer configuration; preserve it and reconcile ownership with the layer owner"))?;
    for (name, (bytes, _)) in &before {
        if name.starts_with(".github/workflows/")
            && !managed.contains(name)
            && String::from_utf8_lossy(bytes).contains("docs/layer-mathesis/scripts/")
        {
            return Err(Error::Conflict(format!("{repo}: custom workflow {name} calls retired Mathesis scripts; preserve it and have its owner integrate the admitted native launcher")));
        }
    }
    // Read-only three-way preview comes from the admitted external tbook, never
    // downloaded book code. Its actual ABI bridges invoke the Rust migration.
    let binary = runtime.binary(&template, &revision, repo)?;
    let updater = |dry: bool| {
        let mut c = Command::new("bash");
        c.arg(template.join("tbook"))
            .args(["template", "update", "--layer", "mathesis", "--source"])
            .arg(&template)
            .args(["--to", &revision]);
        if dry {
            c.arg("--dry-run");
        }
        c.current_dir(root)
            .env("TBOOK_ROOT", root)
            .env("MATHESIS_LAYER_BIN", binary)
            .env("MATHESIS_LAYER_NO_BUILD", "1")
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env_remove("PYTHONPATH");
        c
    };
    execute(&mut updater(true), repo, "ownership preview")?;
    // Use the existing native hook recognizer even on same-version retries;
    // updater migrations run only when crossing a version boundary.
    execute(
        Command::new("bash")
            .arg(template.join("docs/layer-mathesis/mathesis"))
            .arg("--root")
            .arg(root)
            .arg("--layer-assets")
            .arg(template.join("docs/layer-mathesis"))
            .args(["migrate", "--version", "0.3.1"])
            .current_dir(root)
            .env("MATHESIS_LAYER_BIN", binary)
            .env("MATHESIS_LAYER_NO_BUILD", "1"),
        repo,
        "hook recognition",
    )?;
    execute(&mut updater(false), repo, "update")?;
    let after: content::Tree = files(root, &["build"])?
        .into_iter()
        .map(|(n, b)| {
            let m = mode(&root.join(&n))?;
            Ok((n, (b, m)))
        })
        .collect::<Result<_>>()?;
    ensure(
        after.get(CONFIG).is_some_and(|(b, _)| b == &config_bytes)
            && after.get(MANIFEST).is_some_and(|(b, _)| {
                serde_json::from_slice::<Value>(b).is_ok_and(|v| v == current)
            }),
        "installed Mathesis ownership metadata differs from admitted template",
    )?;
    for (n, row) in object(&current["files"])? {
        let (data, mode) = after.get(n).ok_or_else(|| {
            Error::Conflict(format!(
                "{repo}: installed native file missing: {n}; reconcile original local deletion"
            ))
        })?;
        ensure(
            row["sha256"] == sha(data) && row["mode"] == *mode,
            format!("{repo}: installed native file differs: {n}; reconcile original local edits"),
        )?;
    }
    for n in object(&old["files"])?.keys() {
        ensure(
            !current["files"][n].is_null() || !after.contains_key(n),
            format!("{repo}: retired Mathesis runtime survives: {n}"),
        )?;
    }
    let site = config(
        &after
            .get("site.toml")
            .ok_or_else(|| Error::Invalid("missing site.toml".into()))?
            .0,
    )?;
    ensure(
        site["site"]["post_build"] == read(&template.join("docs/layer-mathesis/site-hook.json"))?,
        format!("{repo}: native Mathesis site hook is not installed"),
    )?;
    let mut out = Update {
        managed,
        ..Update::default()
    };
    for n in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        if before.get(n) == after.get(n) {
            continue;
        }
        if !out.managed.contains(n) {
            // The existing v0.6.0 migration adds only this empty directory
            // marker. Existing book files and custom marker bytes stay intact.
            let film_marker = before
                .get(".mathesis/book.json")
                .and_then(|(b, _)| serde_json::from_slice::<Value>(b).ok())
                .and_then(|m| {
                    m["book"]
                        .as_str()
                        .map(|slug| format!("books/{slug}/films/.gitkeep"))
                })
                .is_some_and(|path| {
                    path == *n
                        && !entries.contains_key(n)
                        && after
                            .get(n)
                            .is_some_and(|(b, m)| b.is_empty() && m == "100644")
                });
            ensure(
                n == "site.toml" || n == "README.md" || film_marker,
                format!("{repo}: layer migration attempted to change book-owned data: {n}"),
            )?;
            if n == "README.md" {
                ensure(
                    collection::front_prefix(&before[n].0)?
                        == collection::front_prefix(&after[n].0)?,
                    "native migration changed frozen README prefix",
                )?;
            }
            out.managed.insert(n.clone());
        }
        if let Some((data, mode)) = after.get(n) {
            out.files.insert(n.clone(), data.clone());
            out.modes.insert(n.clone(), mode.clone());
        }
    }
    // Managed paths absent from `files` mean deletion to Api::sync. Include
    // unchanged current files too, or a retry would delete installed controls.
    for n in &out.managed {
        if let Some((data, mode)) = after.get(n) {
            out.files.insert(n.clone(), data.clone());
            out.modes.insert(n.clone(), mode.clone());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Run with a private environment: other tests may use a real supplied BIN.
    // The fixture is byte-identical to d4dbffe's admitted launcher. The compiler
    // stand-in measures launcher resolution/build calls; real Rust/migrations
    // are additionally exercised by the opt-in captured-input replay.
    #[test]
    fn runtime_reuse_boundary() {
        if let Some(root) = std::env::var_os("MATHESIS_REUSE_TEST_ROOT") {
            let root = PathBuf::from(root);
            let template = root.join("template").canonicalize().unwrap();
            let revision = "a".repeat(40);
            let mut runtime = Runtime::default();
            let binary = runtime
                .binary(&template, &revision, "first")
                .unwrap()
                .to_owned();
            let calls = fs::read(root.join("calls")).unwrap();
            assert_eq!(
                fs::read_to_string(root.join("builds"))
                    .unwrap()
                    .lines()
                    .count(),
                1
            );
            assert_eq!(
                runtime.binary(&template, &revision, "retry").unwrap(),
                binary
            );
            assert_eq!(
                fs::read(root.join("calls")).unwrap(),
                calls,
                "runtime resolved again"
            );
            assert!(runtime
                .binary(&template, &"b".repeat(40), "changed-pin")
                .is_err());
            for consumer in ["first-book", "separate-book", "same-version-retry"] {
                let consumer = root.join(consumer);
                collection::copy_tree(&template.join("docs"), &consumer.join("docs")).unwrap();
                execute(
                    Command::new("bash")
                        .arg(consumer.join("docs/layer-mathesis/mathesis"))
                        .args(["--root", consumer.to_str().unwrap(), "migrate"])
                        .env("MATHESIS_LAYER_BIN", &binary)
                        .env("MATHESIS_LAYER_NO_BUILD", "1"),
                    "consumer",
                    "migration",
                )
                .unwrap();
            }
            assert!(Runtime::default()
                .binary(&template, &revision, "existing-cache")
                .is_ok());
            for bad in [
                root.join("stale"),
                PathBuf::from("/usr/bin/true"),
                root.join("absent"),
            ] {
                std::env::set_var("MATHESIS_LAYER_BIN", &bad);
                assert!(Runtime::default()
                    .binary(&template, &revision, "invalid-provided")
                    .is_err());
            }
            std::env::set_var("MATHESIS_LAYER_BIN", &binary);
            assert_eq!(
                Runtime::default()
                    .binary(&template, &revision, "valid-provided")
                    .unwrap(),
                binary
            );
            // Source identity is still checked by every consumer's launcher,
            // even after the invocation has selected its reusable executable.
            fs::write(
                template.join("docs/layer-mathesis/native/src/main.rs"),
                "modified source\n",
            )
            .unwrap();
            assert!(execute(
                Command::new("bash")
                    .arg(template.join("docs/layer-mathesis/mathesis"))
                    .arg("runtime-identity")
                    .env("MATHESIS_LAYER_BIN", &binary),
                "modified-source",
                "identity",
            )
            .is_err());
            assert_eq!(
                fs::read_to_string(root.join("builds"))
                    .unwrap()
                    .lines()
                    .count(),
                1,
                "consumer/retry/invalid binary caused another build"
            );
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let layer = root.join("template/docs/layer-mathesis");
        fs::create_dir_all(layer.join("native/src")).unwrap();
        fs::write(
            layer.join("mathesis"),
            include_bytes!("../tests/fixtures/native-launcher-d4dbffe.bash"),
        )
        .unwrap();
        let mut sources = Vec::new();
        for (name, data) in [
            ("Cargo.lock", "locked\n"),
            ("Cargo.toml", "manifest\n"),
            ("build.rs", "build\n"),
            ("legacy-site-hooks.json", "[]\n"),
            ("src/main.rs", "fn main() {}\n"),
        ] {
            fs::write(layer.join("native").join(name), data).unwrap();
            sources.extend_from_slice(format!("{name}\n{data}").as_bytes());
        }
        put_file(&root.join("runtime"), b"#!/bin/sh\nprintf '%s\\t%s\\n' \"$0\" \"$*\" >> \"$MATHESIS_REUSE_TEST_ROOT/calls\"\nif [ \"$1\" = runtime-identity ]; then printf '%s\\n' \"$MATHESIS_REUSE_TEST_ID\"; fi\n", "100755").unwrap();
        put_file(
            &root.join("stale"),
            format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", "0".repeat(64)).as_bytes(),
            "100755",
        )
        .unwrap();
        put_file(&root.join("bin/cargo"), b"#!/bin/sh\nset -eu\nprintf 'build\\n' >> \"$MATHESIS_REUSE_TEST_ROOT/builds\"\nwhile [ \"$1\" != --target-dir ]; do shift; done\nshift\nmkdir -p \"$1/release\"\ncp \"$MATHESIS_REUSE_TEST_ROOT/runtime\" \"$1/release/mathesis-layer\"\n", "100755").unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "book_runtime::tests::runtime_reuse_boundary",
                "--nocapture",
            ])
            .env("MATHESIS_REUSE_TEST_ROOT", root)
            .env("MATHESIS_REUSE_TEST_ID", sha(&sources))
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    root.join("bin").display(),
                    std::env::var("PATH").unwrap()
                ),
            )
            .env_remove("MATHESIS_LAYER_BIN")
            .env_remove("MATHESIS_LAYER_NO_BUILD")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
