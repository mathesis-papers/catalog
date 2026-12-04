//! Authenticate a saved hook-only difference through the admitted migration.
//! The original published configuration is retained; saved code never runs.
use super::*;

pub(crate) fn check_saved_site_hook(
    template: &Path,
    incoming: &(Vec<u8>, String),
    original: &(Vec<u8>, String),
) -> Result<()> {
    ensure(
        incoming.1 == "100644" && original.1 == "100644",
        "saved site-hook recovery requires original regular configuration modes",
    )?;
    let template = template.canonicalize()?;
    let revision = cmd(&["git", "rev-parse", "HEAD"], Some(&template))?;
    full_sha(&revision)?;
    ensure(
        cmd(
            &["git", "status", "--porcelain", "--untracked-files=no"],
            Some(&template),
        )?
        .is_empty(),
        "saved site-hook recovery requires the clean admitted template",
    )?;
    ensure(
        config(&original.0)?["site"]["post_build"]
            == read(&template.join("docs/layer-mathesis/site-hook.json"))?,
        "saved site-hook recovery requires the original published native hook",
    )?;
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    put_file(&root.join("site.toml"), &incoming.0, &incoming.1)?;
    let mut runtime = Runtime::default();
    let binary = runtime.binary(&template, &revision, "saved source")?;
    // The native 0.3.1 recognizer changes only the hook. In particular, neither
    // the 0.8.0 base-URL migration nor repository relocation can excuse another
    // saved configuration difference. A later 0.8.0 import must also retain
    // these exact authenticated bytes. Both previews are disposable.
    for version in ["0.3.1", "0.8.0"] {
        execute(
            Command::new("bash")
                .arg(template.join("docs/layer-mathesis/mathesis"))
                .arg("--root")
                .arg(root)
                .arg("--layer-assets")
                .arg(template.join("docs/layer-mathesis"))
                .args(["migrate", "--version", version])
                .current_dir(root)
                .env("MATHESIS_LAYER_BIN", binary)
                .env("MATHESIS_LAYER_NO_BUILD", "1"),
            "saved source",
            "site-hook preview",
        )?;
        ensure(
            fs::read(root.join("site.toml"))? == original.0
                && mode(&root.join("site.toml"))? == original.1,
            "saved site differs beyond the admitted hook-only migration",
        )?;
    }
    Ok(())
}
