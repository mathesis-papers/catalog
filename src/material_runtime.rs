//! Supply the admitted native helper to the existing disposable renderer.
//! Selection/build happens on the prepared host; the container only checks and
//! executes the exact supplied bytes. No compiler or upstream image change.
use crate::{book_runtime::Runtime, common::*, content};
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

const RECEIPT: &str = "native-runtime.json";
const CHECK: &str = "native-runtime-check.json";

fn clear_check(run: &Path) -> Result<()> {
    match fs::symlink_metadata(run.join(CHECK)) {
        Ok(metadata) => {
            ensure(
                metadata.is_file(),
                "native runtime check is not a regular file",
            )?;
            fs::remove_file(run.join(CHECK))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn selected(run: &Path) -> Result<(Value, std::path::PathBuf, std::path::PathBuf)> {
    let env = read(&run.join("envelope.json"))?;
    ensure(
        env["schema"] == "mathesis.paper-production-envelope.v1",
        "native runtime requires the original paper envelope",
    )?;
    let repo = Path::new(s(&env["repository_path"])).canonicalize()?;
    let template = Path::new(s(&env["template_path"])).canonicalize()?;
    let revision = s(&env["identity"]["template_commit"]);
    full_sha(revision)?;
    let safe_template = format!("safe.directory={}", template.display());
    ensure(
        cmd(
            &["git", "-c", &safe_template, "rev-parse", "HEAD"],
            Some(&template),
        )? == revision
            && cmd(
                &[
                    "git",
                    "-c",
                    &safe_template,
                    "status",
                    "--porcelain",
                    "--untracked-files=no",
                ],
                Some(&template),
            )?
            .is_empty(),
        "native runtime requires the exact clean selected template",
    )?;
    let control = content::paper_args_at(
        Path::new(s(&env["repository_path"])),
        &[],
        Some(Path::new(s(&env["template_path"]))),
    )?;
    ensure(
        env["paper_control"] == json!(control)
            && fs::read(&control[0])? == fs::read(template.join("docs/layer-mathesis/mathesis"))?,
        "paper native launcher differs from the admitted template",
    )?;
    if !env["publisher_stage"].is_null() {
        let binding = &env["publisher_stage"];
        ensure(
            binding["schema"] == "mathesis.saved-source-publisher-stage.v1"
                && binding["template_commit"] == revision
                && binding["template_manifest_sha256"]
                    == sha(&fs::read(
                        template.join("template.d/mathesis.manifest.json"),
                    )?)
                && binding["template_manifest_sha256"]
                    == sha(&fs::read(repo.join("template.d/mathesis.manifest.json"))?),
            "native runtime publisher-template binding changed",
        )?;
        for (name, hash) in object(&binding["renderer_inputs"])? {
            ensure(
                *hash == sha(&fs::read(confined(&template, name)?)?)
                    && *hash == sha(&fs::read(confined(&repo, name)?)?),
                format!("native runtime renderer input changed: {name}"),
            )?;
        }
    }
    Ok((env, repo, template))
}

fn identity(launcher: &Path, binary: &Path) -> Result<String> {
    let output = Command::new("bash")
        .arg(launcher)
        .arg("runtime-identity")
        .env("MATHESIS_LAYER_BIN", binary)
        .env("MATHESIS_LAYER_NO_BUILD", "1")
        .output()?;
    ensure(
        output.status.success(),
        format!(
            "supplied native runtime cannot execute with the selected sources in this environment (exit {:?}): {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).chars().take(4000).collect::<String>()
        ),
    )?;
    let value = String::from_utf8(output.stdout)
        .map_err(|_| Error::Invalid("native runtime identity is not UTF-8".into()))?;
    ensure(
        matches(r"^[a-f0-9]{64}\n$", &value),
        "native runtime returned an invalid identity",
    )?;
    Ok(value.trim().to_owned())
}

fn binary_sha(binary: &Path) -> Result<String> {
    ensure(
        fs::symlink_metadata(binary)?.is_file(),
        "supplied native runtime is not a regular file",
    )?;
    Ok(sha(&read_cap(binary, 64 * 1024 * 1024)?))
}

/// Host-only preparation, before entering the already pinned image. Reuse the
/// admitted launcher's source-addressed runtime, including its existing build
/// boundary if the host has not prepared it yet. No paper source is changed.
pub fn prepare(root: &Path, run: &Path) -> Result<Value> {
    clear_check(run)?;
    let (env, repo, template) = selected(run)?;
    content::check_result(&read(&run.join("result.json"))?, &repo)?;
    let config = read(&root.join("production.json"))?;
    ensure(
        matches(
            r"^ghcr\.io/[A-Za-z0-9._/-]+@sha256:[a-f0-9]{64}$",
            s(&config["toolchain_image"]),
        ) && (env["publisher_stage"].is_null()
            || env["publisher_stage"]["toolchain_image"] == config["toolchain_image"]),
        "native runtime requires the selected immutable renderer image",
    )?;
    let mut runtime = Runtime::default();
    let binary = runtime.binary(
        &template,
        s(&env["identity"]["template_commit"]),
        "material host preparation",
    )?;
    ensure(
        !binary.to_string_lossy().contains([',', '\n', '\r']),
        "native runtime path cannot be transported as one Docker file mount",
    )?;
    let runtime_identity = identity(&template.join("docs/layer-mathesis/mathesis"), binary)?;
    ensure(
        identity(Path::new(s(&env["paper_control"][0])), binary)? == runtime_identity,
        "paper and selected template native runtime identities differ",
    )?;
    let receipt = json!({"schema":"mathesis.material-native-runtime.v1",
        "envelope_sha256":digest(&env),"identity":env["identity"],
        "publisher_stage":env["publisher_stage"],"template_path":template,
        "control":template.join("docs/layer-mathesis/mathesis"),
        "binary":binary,"binary_sha256":binary_sha(binary)?,
        "runtime_identity":runtime_identity,"toolchain_image":config["toolchain_image"],
        "source_inventory_sha256":digest(&content::source_inventory(&repo)?)});
    write(&run.join(RECEIPT), &receipt)?;
    Ok(receipt)
}

/// Called inside the pinned renderer before paper front or any product build.
/// Executing both exact launchers detects GNU/loader/ABI failures here; host
/// execution by itself never counts as container compatibility evidence.
pub fn verify(run: &Path) -> Result<Value> {
    clear_check(run)?;
    let binary = std::env::var("MATHESIS_LAYER_BIN").map_err(|_| {
        Error::Dependency("renderer requires the host-prepared MATHESIS_LAYER_BIN".into())
    })?;
    ensure(
        std::env::var("MATHESIS_LAYER_NO_BUILD").as_deref() == Ok("1"),
        "renderer native bootstrap must be disabled",
    )?;
    let image = std::env::var("MATERIAL_TOOLCHAIN_IMAGE")
        .map_err(|_| Error::Dependency("renderer image identity is required".into()))?;
    ensure(
        std::env::var("MATHESIS_LAYER_CONTROL").ok().as_deref()
            == read(&run.join(RECEIPT))?["control"].as_str(),
        "renderer must use the host-selected native template control",
    )?;
    verify_at(run, Path::new(&binary), &image)
}

fn verify_at(run: &Path, binary: &Path, image: &str) -> Result<Value> {
    let (env, repo, template) = selected(run)?;
    let receipt = read(&run.join(RECEIPT))?;
    for (field, expected) in [
        ("schema", json!("mathesis.material-native-runtime.v1")),
        ("envelope_sha256", json!(digest(&env))),
        ("identity", env["identity"].clone()),
        ("publisher_stage", env["publisher_stage"].clone()),
        ("template_path", json!(template)),
        (
            "control",
            json!(template.join("docs/layer-mathesis/mathesis")),
        ),
        ("binary", json!(binary)),
        ("binary_sha256", json!(binary_sha(binary)?)),
        ("toolchain_image", json!(image)),
    ] {
        ensure(
            receipt[field] == expected,
            format!("renderer native runtime {field} changed after host preparation"),
        )?;
    }
    content::configure_renderer_links(&repo)?;
    ensure(
        receipt["source_inventory_sha256"] == digest(&content::source_inventory(&repo)?),
        "renderer native runtime source_inventory_sha256 changed after host preparation",
    )?;
    for launcher in [
        template.join("docs/layer-mathesis/mathesis"),
        std::path::PathBuf::from(s(&env["paper_control"][0])),
    ] {
        ensure(
            receipt["runtime_identity"] == identity(&launcher, binary)?,
            "renderer native runtime identity differs from host preparation",
        )?;
    }
    let check = json!({"schema":"mathesis.material-native-runtime-check.v1",
        "runtime_receipt_sha256":digest(&receipt),"runtime_identity":receipt["runtime_identity"],
        "binary_sha256":receipt["binary_sha256"],"toolchain_image":image,
        "status":"passed","checked_at":now()});
    write(&run.join(CHECK), &check)?;
    Ok(check)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_supply_and_renderer_preflight() {
        // Private process environment: other tests may supply a real native BIN.
        let Some(root) = std::env::var_os("MATHESIS_RUNTIME_TEST_ROOT") else {
            let temp = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "material_runtime::tests::host_supply_and_renderer_preflight",
                    "--nocapture",
                ])
                .env("MATHESIS_RUNTIME_TEST_ROOT", temp.path())
                .env("MATHESIS_LAYER_NO_BUILD", "1")
                .env_remove("MATHESIS_LAYER_BIN")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let root = std::path::PathBuf::from(root);
        let template = root.join("template");
        let repo = root.join("paper");
        let run = root.join("run");
        fs::create_dir_all(&run).unwrap();
        let mut source_bytes = Vec::new();
        let mut inputs = std::collections::BTreeMap::new();
        for (path, data) in [
            ("Cargo.lock", "locked\n"),
            ("Cargo.toml", "manifest\n"),
            ("build.rs", "build\n"),
            ("legacy-site-hooks.json", "[]\n"),
            ("src/main.rs", "fn main() {}\n"),
        ] {
            inputs.insert(
                format!("docs/layer-mathesis/native/{path}"),
                data.as_bytes().to_vec(),
            );
            source_bytes.extend_from_slice(format!("{path}\n{data}").as_bytes());
        }
        inputs.insert(
            "docs/layer-mathesis/mathesis".into(),
            include_bytes!("../tests/fixtures/native-launcher-d4dbffe.bash").to_vec(),
        );
        inputs.insert(".gitignore".into(), b"/.cache/\n/node_modules/\n".to_vec());
        inputs.insert("template.d/mathesis.manifest.json".into(), b"{}\n".to_vec());
        inputs.insert("requirements.txt".into(), b"unchanged renderer\n".to_vec());
        for dir in [&template, &repo] {
            for (path, data) in &inputs {
                put_file(
                    &dir.join(path),
                    data,
                    if path.ends_with("/mathesis") {
                        "100755"
                    } else {
                        "100644"
                    },
                )
                .unwrap();
            }
            cmd(&["git", "init", "-q"], Some(dir)).unwrap();
            cmd(&["git", "add", "."], Some(dir)).unwrap();
            cmd(
                &[
                    "git",
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "-qm",
                    "fixed inputs",
                ],
                Some(dir),
            )
            .unwrap();
        }
        let id = sha(&source_bytes);
        let binary = template.join(format!(
            ".cache/mathesis-layer/{id}/target/release/mathesis-layer"
        ));
        // The same unchanged executable can fail only inside a consumer's ABI
        // probe. This exercises refusal without requiring Docker or Rust builds.
        let runtime = format!("#!/bin/sh\nif [ \"${{MATHESIS_RUNTIME_TEST_ABI:-}}\" = fail ]; then echo 'loader unavailable' >&2; exit 127; fi\nprintf '%s\\n' '{id}'\n");
        put_file(&binary, runtime.as_bytes(), "100755").unwrap();
        let binary = binary.canonicalize().unwrap();
        let image = format!("ghcr.io/example/renderer@sha256:{}", "b".repeat(64));
        write(
            &root.join("production.json"),
            &json!({"toolchain_image":image}),
        )
        .unwrap();
        let revision = cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap();
        let binding = json!({"schema":"mathesis.saved-source-publisher-stage.v1", "template_commit":revision,
            "template_manifest_sha256":sha(&fs::read(template.join("template.d/mathesis.manifest.json")).unwrap()),
            "toolchain_image":image,"renderer_inputs":{"requirements.txt":sha(b"unchanged renderer\n")},
            "source_restore_recovery_sha256":"preserve-existing-marker"});
        let env = json!({"schema":"mathesis.paper-production-envelope.v1", "repository_path":repo,
            "template_path":template,"identity":{"template_commit":revision,"paper":{"id":"fixed-work","version":3}},
            "paper_control":content::paper_args_at(&repo, &[], Some(&template)).unwrap(),"publisher_stage":binding});
        write(&run.join("envelope.json"), &env).unwrap();
        write(&run.join("result.json"), &json!({"status":"prepared","summary":"source ready",
            "visualization":{"decision":"not_useful","reason":"no interactive mechanism"},
            "outputs":["requirements.txt"],"checks":[],"requests":[],"doi_observation":"unchanged","remaining":[]})).unwrap();
        let before = content::source_inventory(&repo).unwrap();
        let receipt = prepare(&root, &run).unwrap();
        assert_eq!(receipt["runtime_identity"], id);
        assert_eq!(receipt["publisher_stage"], binding);
        assert_eq!(receipt["binary_sha256"], sha(runtime.as_bytes()));
        std::env::set_var("MATHESIS_LAYER_BIN", &binary);
        std::env::set_var("MATHESIS_LAYER_CONTROL", s(&receipt["control"]));
        std::env::set_var("MATERIAL_TOOLCHAIN_IMAGE", &image);
        // Match pinned prepare.py's actual image dependency symlinks. Git's
        // directory-only ignore does not cover an untracked node_modules link.
        use std::os::unix::fs::symlink;
        let link = repo.join("node_modules");
        symlink("/opt/tbook/other", &link).unwrap();
        assert!(verify(&run)
            .unwrap_err()
            .to_string()
            .contains("renderer node_modules"));
        fs::remove_file(&link).unwrap();
        symlink("/opt/tbook/node_modules", &link).unwrap();
        cmd(&["git", "add", "-f", "node_modules"], Some(&repo)).unwrap();
        assert!(verify(&run)
            .unwrap_err()
            .to_string()
            .contains("must not be tracked"));
        cmd(&["git", "reset", "HEAD", "--", "node_modules"], Some(&repo)).unwrap();
        assert!(content::source_inventory(&repo)
            .unwrap()
            .get("node_modules")
            .is_some());
        fs::create_dir_all(repo.join(".cache")).unwrap();
        symlink("/opt/tbook/.cache/fonts", repo.join(".cache/fonts")).unwrap();
        assert_eq!(verify(&run).unwrap()["status"], "passed");
        assert_eq!(before, content::source_inventory(&repo).unwrap());
        assert!(!content::working_tree(&repo)
            .unwrap()
            .contains_key("node_modules"));
        // The source fence still rejects a changed original or any other
        // newly introduced source in the disposable authored checkout.
        symlink("/unadmitted/toolchain", repo.join(".venv")).unwrap();
        assert!(verify(&run)
            .unwrap_err()
            .to_string()
            .contains("source_inventory_sha256"));
        fs::remove_file(repo.join(".venv")).unwrap();
        fs::write(repo.join("new-source.md"), "unexpected source").unwrap();
        assert!(verify(&run)
            .unwrap_err()
            .to_string()
            .contains("source_inventory_sha256"));
        fs::remove_file(repo.join("new-source.md")).unwrap();
        assert_eq!(verify(&run).unwrap()["status"], "passed");
        assert_eq!(before, content::source_inventory(&repo).unwrap());
        // No compiler was available/needed in this path (NO_BUILD=1 throughout).
        std::env::set_var("MATHESIS_RUNTIME_TEST_ABI", "fail");
        let error = verify(&run).unwrap_err().to_string();
        assert!(
            error.contains("exit Some(1)") && error.contains("loader unavailable"),
            "{error}"
        );
        std::env::remove_var("MATHESIS_RUNTIME_TEST_ABI");
        assert!(
            !run.join(CHECK).exists(),
            "stale successful container check survived failure"
        );
        assert!(verify_at(&run, &binary, &format!("{image}changed")).is_err());
        fs::write(&binary, format!("{runtime}# changed bytes\n")).unwrap();
        assert!(verify_at(&run, &binary, &image).is_err());
        fs::write(&binary, &runtime).unwrap();
        fs::write(repo.join("requirements.txt"), "changed renderer\n").unwrap();
        assert!(verify_at(&run, &binary, &image).is_err());
        fs::write(repo.join("requirements.txt"), "unchanged renderer\n").unwrap();
        let mut changed = env.clone();
        changed["identity"]["paper"]["version"] = json!(4);
        write(&run.join("envelope.json"), &changed).unwrap();
        assert!(verify_at(&run, &binary, &image).is_err());
        write(&run.join("envelope.json"), &env).unwrap();
        fs::write(
            repo.join("docs/layer-mathesis/mathesis"),
            "#!/bin/sh\nexit 0\n",
        )
        .unwrap();
        assert!(verify_at(&run, &binary, &image).is_err());
        fs::write(
            repo.join("docs/layer-mathesis/mathesis"),
            &inputs["docs/layer-mathesis/mathesis"],
        )
        .unwrap();
        fs::write(
            template.join("docs/layer-mathesis/native/src/main.rs"),
            "changed source\n",
        )
        .unwrap();
        assert!(prepare(&root, &run).is_err());
        fs::write(
            template.join("docs/layer-mathesis/native/src/main.rs"),
            "fn main() {}\n",
        )
        .unwrap();
        put_file(
            &binary,
            format!("#!/bin/sh\nprintf '%s\\n' '{}'\n", "0".repeat(64)).as_bytes(),
            "100755",
        )
        .unwrap();
        assert!(prepare(&root, &run).is_err());
        fs::remove_file(&binary).unwrap();
        assert!(prepare(&root, &run).is_err());
    }
}
