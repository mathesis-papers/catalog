use std::process::Command;
fn main() {
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-env-changed=MATHESIS_CATALOG_CONTROL_REVISION");
    let revision = std::env::var("MATHESIS_CATALOG_CONTROL_REVISION").ok().or_else(|| {
        Command::new("git").args(["rev-parse", "HEAD"]).output().ok()
            .filter(|o| o.status.success()).and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().into())
    }).expect("build from the admitted catalog Git source or set its exact MATHESIS_CATALOG_CONTROL_REVISION");
    assert!(
        revision.len() == 40
            && revision
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "catalog revision must be a full lowercase Git SHA"
    );
    println!("cargo:rustc-env=MATHESIS_CATALOG_CONTROL_REVISION={revision}");
}
