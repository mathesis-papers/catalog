#[cfg(feature = "pipeline")]
fn execute() -> mathesis_catalog_control::common::Result<()> {
    mathesis_catalog_control::cli::execute(std::env::args().skip(1).collect())
}
#[cfg(not(feature = "pipeline"))]
fn execute() -> mathesis_catalog_control::common::Result<()> {
    use mathesis_catalog_control::{common::*, pages};
    ensure(
        std::env::args().skip(1).collect::<Vec<_>>() == ["deploy-pages"],
        "this minimal build supports deploy-pages only",
    )?;
    let result = pages::deploy(&std::env::vars().collect(), &mut pages::GhPages)?;
    append_env(
        "GITHUB_OUTPUT",
        &format!("page_url={}\n", s(&result["page_url"])),
    )?;
    println!("{}", result);
    Ok(())
}
fn main() {
    if let Err(error) = execute() {
        eprintln!("mathesis-catalog-control: {error}");
        std::process::exit(1)
    }
}
