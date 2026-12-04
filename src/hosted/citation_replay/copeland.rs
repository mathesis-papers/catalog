use super::*;
use std::process::Command;

const WORK: &str = "copeland-a131758";
const REPO: &str = "10.5281-zenodo.24445682-exact-contents-in-copeland-s-polynomial-content-conjecture-via-carlitz-s";
const BASE: &str = "565262cfc5ea83a78e5f4b369b5d4bdfe20b331a";
const HEAD: &str = "da8ef445e9cdd1e10f8a43fd351ece67b9c9b02a";
const TEMPLATE: &str = "a794a7c2bb9f4d45163a5a4ec7cde4d24cfafed9";

fn git_tree(repo: &Path, revision: &str) -> content::Tree {
    let output = Command::new("git")
        .args(["archive", revision])
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(output.status.success());
    let mut archive = tar::Archive::new(output.stdout.as_slice());
    let mut tree = content::Tree::new();
    for entry in archive.entries().unwrap() {
        let mut entry = entry.unwrap();
        let kind = entry.header().entry_type();
        if kind.is_dir() || kind.is_pax_global_extensions() {
            continue;
        }
        let name = entry
            .path()
            .unwrap()
            .into_owned()
            .into_os_string()
            .into_string()
            .unwrap();
        let mode = if kind.is_symlink() {
            "120000"
        } else if entry.header().mode().unwrap() & 0o111 != 0 {
            "100755"
        } else {
            "100644"
        };
        let bytes = if kind.is_symlink() {
            entry
                .link_name()
                .unwrap()
                .unwrap()
                .to_string_lossy()
                .as_bytes()
                .to_vec()
        } else {
            assert!(kind.is_file());
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            bytes
        };
        assert!(tree.insert(name, (bytes, mode.into())).is_none());
    }
    tree
}

struct Published<'a>(&'a content::Tree);
impl crate::doi::Fetch for Published<'_> {
    fn fetch(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
        let path = url
            .strip_prefix(&format!(
                "https://raw.githubusercontent.com/{ORG}/{REPO}/main/"
            ))
            .unwrap();
        let bytes = self.0[path].0.clone();
        assert!(bytes.len() <= cap);
        Ok(bytes)
    }
}
struct Destination;
impl Api for Destination {
    fn call(
        &mut self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        _: bool,
    ) -> Result<Option<Value>> {
        assert_eq!(method, "GET");
        assert!(body.is_none());
        assert!(
            matches(
                r"^/repos/the-omega-institute/trureturing-requests/issues/46[3-9](?:/comments\?per_page=100&page=[0-9]+)?$",
                path
            ),
            "{path}"
        );
        let result = Command::new("gh").args(["api", path]).output().unwrap();
        assert!(result.status.success());
        Ok(Some(serde_json::from_slice(&result.stdout)?))
    }
    fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
        assert_eq!(name, REPO);
        Ok(Some(
            json!({"id":1467401535,"full_name":format!("{ORG}/{REPO}"),"private":false,"archived":false}),
        ))
    }
}

#[test]
#[ignore = "requires exact Copeland Git objects and matching admitted native runtime"]
fn actual_copeland_cumulative_restore() {
    let checkout = PathBuf::from(std::env::var_os("MATHESIS_COPELAND_REPLAY").unwrap());
    let template = PathBuf::from(std::env::var_os("MATHESIS_NATIVE_TEMPLATE").unwrap());
    assert_eq!(
        cmd(&["git", "rev-parse", "HEAD"], Some(&template)).unwrap(),
        TEMPLATE
    );
    let original = git_tree(&checkout, BASE);
    let current = git_tree(&checkout, HEAD);
    let temp = tempfile::tempdir().unwrap();
    let output = temp.path().join("output");
    let projection = output.join("papers").join(REPO);
    let config = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("publisher.json")).unwrap();
    let mapping = json!({WORK:REPO});
    write(&temp.path().join("plan.json"), &json!({"mapping":mapping,"config":{"repository_aliases":{WORK:config["repository_aliases"][WORK]},"template_commit":TEMPLATE}})).unwrap();
    let mut metadata: Value =
        serde_json::from_slice(&current["versions/v2/publication/paper.json"].0).unwrap();
    metadata["work"]["repository_name"] = json!(REPO);
    write(&projection.join("paper.json"), &metadata).unwrap();
    for name in ["paper.pdf", "source.archive"] {
        atomic(
            &projection.join(name),
            &current[&format!("versions/v2/publication/{name}")].0,
        )
        .unwrap();
    }
    let readme = [
        b"# Operational guidance reference\n".as_slice(),
        crate::guidance::SECTION.as_bytes(),
    ]
    .concat();
    atomic(&projection.join("README.md"), &readme).unwrap();
    atomic(
        &projection.join("CONTRIBUTING.md"),
        crate::guidance::CONTRIBUTING,
    )
    .unwrap();
    write(&projection.join(".mathesis/generated.json"), &json!({"generated_paths":["README.md","CONTRIBUTING.md"],"sha256":{"README.md":sha(&readme),"CONTRIBUTING.md":sha(crate::guidance::CONTRIBUTING)}})).unwrap();
    crate::publisher::prepare_publication_citations(
        &output,
        &mapping,
        &BTreeSet::from([WORK.to_string()]),
        &Published(&current),
    )
    .unwrap();
    let state = json!({"identity":{"paper":{"id":WORK,"version":2,"repository":format!("{ORG}/{WORK}")}},"material_repository_location":config["repository_material_locations"][WORK]});
    let expected = replay_saved_book(
        &original,
        BASE,
        &state,
        &projection,
        &template,
        &mut Destination,
    )
    .unwrap();
    for path in expected
        .keys()
        .chain(current.keys())
        .collect::<BTreeSet<_>>()
    {
        assert!(
            expected.get(path) == current.get(path),
            "unexpected replay difference: {path}"
        );
    }
    let remote = crate::github::State {
        branch: "main".into(),
        parent: HEAD.into(),
        tree: String::new(),
        entries: tree_entries(&current),
    };
    assert_eq!(
        checked_book_rebase(&original, &expected, &remote)
            .unwrap()
            .len(),
        65
    );
    for name in [
        "paper.pdf",
        "site.toml",
        ".mathesis/generated.json",
        "README.md",
        "books/copeland-a131758/en/README.md",
    ] {
        let mut changed = remote.clone();
        changed.entries.get_mut(name).unwrap()["sha"] = json!("0".repeat(40));
        assert!(
            checked_book_rebase(&original, &expected, &changed).is_err(),
            "{name}"
        );
        let mut changed = remote.clone();
        changed.entries.get_mut(name).unwrap()["mode"] = json!("100755");
        assert!(
            checked_book_rebase(&original, &expected, &changed).is_err(),
            "{name}: mode"
        );
    }
}

// Read only the exact original private checkpoint from the ledger. No private
// record is embedded in the fixture. This also exercises the admitted SDK.
#[test]
#[ignore = "requires authenticated read-only ledger access and the admitted SDK binary"]
fn actual_copeland_host_recovery_policy() {
    const KEY: &str = "db3111622ab34938e4312596f4d181aaa041e87ed8cf63b322b3e2e0eb807c75";
    let path = format!("repos/the-omega-institute/mathesis-production-state/contents/jobs/{KEY}.json?ref=3e1000dbcaa1083b45dfb1ed314692fb72434239");
    let output = Command::new("gh")
        .args(["api", &path, "--jq", ".content"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let original: Value =
        serde_json::from_slice(&unb64(std::str::from_utf8(&output.stdout).unwrap()).unwrap())
            .unwrap();
    let config = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("production.json")).unwrap();
    assert_eq!(original["key"], KEY);
    let recovery = crate::hosted::build_recovery::select(&config, &original, true, true).unwrap();
    assert_eq!(
        recovery["id"],
        "2026-12-04-copeland-fresh-host-qa-after-authenticated-alias-repair"
    );
    let mut resumed = original.clone();
    let observation = "2026-12-04T04:00:00Z";
    assert!(transition("resume_build", &mut resumed, json!({"recovery":recovery,"toolchain_image":config["toolchain_image"],"observed_at":observation})).unwrap());
    assert_eq!(resumed["phase"], "sources_saved");
    assert!(resumed.get("blocked_stage").is_none());
    let history = arr(&resumed["build_recovery_history"]);
    assert_eq!(
        history.len(),
        arr(&original["build_recovery_history"]).len() + 1
    );
    assert_eq!(
        history[..history.len() - 1],
        *arr(&original["build_recovery_history"])
    );
    assert_eq!(history.last().unwrap()["id"], recovery["id"]);
    let mut unchanged = resumed.clone();
    unchanged["phase"] = original["phase"].clone();
    unchanged["blocked_stage"] = original["blocked_stage"].clone();
    unchanged["build_recovery_history"] = original["build_recovery_history"].clone();
    assert!(unchanged == original);
    // A later failure cannot reuse the consumed grant.
    resumed["phase"] = json!("needs_attention");
    resumed["blocked_stage"] = json!("host_build_or_publication");
    resumed["last_failure"] = json!({"stage":"host_qa","reason":"another attempt failed"});
    assert_eq!(
        crate::hosted::build_recovery::select(&config, &resumed, true, true).unwrap(),
        Value::Null
    );
    let before = resumed.clone();
    assert!(!transition("resume_build", &mut resumed, json!({"recovery":recovery,"toolchain_image":config["toolchain_image"],"observed_at":observation})).unwrap());
    assert!(before == resumed);
}
