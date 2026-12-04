//! Reuse an original ancestor elaboration only while its complete validation
//! inputs remain identical. The exported row keeps that ancestor's real pin;
//! current-head source admission and proof-intake guards are still required.
use super::*;

pub(super) struct Retained {
    revision: String,
    origin: RepositoryOrigin,
    evidence: Value,
}

impl Retained {
    pub(super) fn project(&self, row: &mut Value) -> Result<()> {
        row["registry_revision"] = json!(self.revision);
        row["target_url"] = json!(format!(
            "https://github.com/{}/blob/{}/lean/targets/{}/Target.lean",
            self.origin.origin(),
            self.revision,
            s(&row["id"])
        ));
        row.as_object_mut().unwrap().remove("repository_location");
        self.origin.project(row)?;
        row["elaboration"] = self.evidence.clone();
        Ok(())
    }

    pub(super) fn authenticate_owner(
        &self,
        http: &Http,
        checkout: &Path,
        registry: &Value,
        id: &str,
    ) -> Result<Value> {
        source_admission::authenticate(
            http,
            checkout,
            &self.origin,
            s(&registry["branch"]),
            &self.revision,
            registry,
            id,
        )
    }
}

/// Git object identities include exact bytes, entry type and executable mode.
/// Human guides outside these actual native inputs do not invalidate a check.
fn validation_inputs(checkout: &Path, revision: &str, registry: &Value) -> Result<String> {
    full_sha(revision)?;
    let mut paths = BTreeSet::from([
        REGISTRY.to_owned(),
        CONTINUITY_PATH.to_owned(),
        WORKFLOW.to_owned(),
        ".github/workflows/paper-publish.yml".to_owned(),
        "lean/environment".to_owned(),
    ]);
    for (id, target) in object(&registry["targets"])? {
        ensure(matches(r"^[A-Za-z0-9_-]{1,100}$", id), "invalid target id")?;
        let source = s(&target["source"]["path"]);
        safe_path(source)?;
        paths.insert(source.to_owned());
        paths.insert(format!("lean/targets/{id}/Target.lean"));
        for name in ["proposal.json", "audit.json"] {
            paths.insert(format!("lean/preparation/{id}/{name}"));
        }
    }
    let paths: Vec<_> = paths
        .iter()
        .map(|path| format!(":(literal){path}"))
        .collect();
    let mut args = vec!["ls-tree", "-rz", "--full-tree", revision, "--"];
    args.extend(paths.iter().map(String::as_str));
    git(checkout, &args)
}

fn export_inputs(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let exported = files(root, &[])?;
    for name in exported.keys() {
        ensure(
            fs::symlink_metadata(root.join(name))?.file_type().is_file(),
            "native target export contains a non-regular file",
        )?;
    }
    Ok(exported)
}

fn check_inputs(
    binary: &Path,
    checkout: &Path,
    current: &str,
    ancestor: &str,
    registry: &Value,
    checked: &Path,
    output: &Path,
) -> Result<()> {
    full_sha(current)?;
    full_sha(ancestor)?;
    git(
        checkout,
        &["merge-base", "--is-ancestor", ancestor, current],
    )?;
    ensure(
        validation_inputs(checkout, ancestor, registry)?
            == validation_inputs(checkout, current, registry)?,
        "ancestor elaboration validation inputs changed",
    )?;
    harness_call(
        binary,
        &[
            "paper-targets",
            local_path(checkout)?,
            ancestor,
            local_path(output)?,
        ],
    )?;
    ensure(
        export_inputs(checked)? == export_inputs(output)?,
        "ancestor and current native target exports differ",
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn select(
    http: &Http,
    binary: &Path,
    checkout: &Path,
    origin: &RepositoryOrigin,
    info: &Value,
    current: &str,
    registry: &Value,
    checked: &Path,
    releases: &[Value],
    output: &Path,
) -> Result<Option<Retained>> {
    let client = release_client()?;
    let mut reader = GithubProofReader {
        http,
        client: &client,
        config: &Value::Null,
        origin,
    };
    select_with(
        &mut reader,
        binary,
        checkout,
        origin,
        current,
        registry,
        checked,
        releases,
        output,
        |ancestor| {
            let installed = raw(http, origin.current(), ancestor, CONTINUITY_PATH)?;
            location::authenticate_repository_origin_using(
                http,
                origin.origin(),
                registry,
                info,
                ancestor,
                installed.as_deref(),
            )
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn select_with(
    reader: &mut impl ProofReader,
    binary: &Path,
    checkout: &Path,
    origin: &RepositoryOrigin,
    current: &str,
    registry: &Value,
    checked: &Path,
    releases: &[Value],
    output: &Path,
    mut historical_origin: impl FnMut(&str) -> Result<RepositoryOrigin>,
) -> Result<Option<Retained>> {
    // Full release inventory and current proof holds are caller prerequisites.
    // Choose the closest validated ancestor, then its SHA, independently of API
    // ordering or receipt timestamps. A tag alone never supplies authority.
    let mut candidates = BTreeMap::new();
    for release in releases {
        let Some(ancestor) = s(&release["tag_name"]).strip_prefix("paper-elaboration-") else {
            continue;
        };
        if ancestor == current || full_sha(ancestor).is_err() {
            continue;
        }
        if git(
            checkout,
            &["merge-base", "--is-ancestor", ancestor, current],
        )
        .is_err()
        {
            continue;
        }
        let distance: u64 = git(
            checkout,
            &["rev-list", "--count", &format!("{ancestor}..{current}")],
        )?
        .parse()
        .map_err(|_| Error::Invalid("invalid ancestor distance".into()))?;
        ensure(
            candidates
                .insert((distance, ancestor.to_owned()), release)
                .is_none(),
            "duplicate ancestor elaboration release",
        )?;
    }
    for ((_, ancestor), release) in candidates {
        let attempt: Result<Retained> = (|| {
            let historical = historical_origin(&ancestor)?;
            ensure(
                historical.origin() == origin.origin() && historical.current() == origin.current(),
                "ancestor elaboration belongs to another paper origin",
            )?;
            let exported = output.join(format!("retained-{ancestor}"));
            check_inputs(
                binary, checkout, current, &ancestor, registry, checked, &exported,
            )?;
            let evidence = elaboration_release_with(
                reader,
                &historical,
                &ancestor,
                s(&registry["branch"]),
                registry,
                &exported,
                release,
            )?;
            Ok(Retained {
                revision: ancestor,
                origin: historical,
                evidence,
            })
        })();
        match attempt {
            Ok(retained) => return Ok(Some(retained)),
            Err(error) => eprintln!("ancestor paper elaboration not reusable: {error}"),
        }
    }
    Ok(None)
}

#[cfg(test)]
pub(super) mod tests;
