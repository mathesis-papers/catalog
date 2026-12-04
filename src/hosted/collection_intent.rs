//! Durable first-book publication for a recovered collection. Keep the saved
//! authoring revision until the exact intended source commit is observed.
use super::*;

const SCHEMA: &str = "mathesis.collection-conversion-intent.v1";

pub(super) fn pending(state: &Value) -> bool {
    state["publication_intent"]["collection_conversion"]["schema"] == SCHEMA
}

/// Operational read failures leave the durable intent available for a later
/// exact observation; explicit revision/tree/identity conflicts stay held.
pub(super) fn retry_read(error: Error) -> Error {
    match error {
        Error::Http { .. }
        | Error::Io(_)
        | Error::Dependency(_)
        | Error::Retryable(_)
        | Error::Command(_)
        | Error::Uncertain(_) => Error::Retryable(format!(
            "cumulative publication observation pending: {error}"
        )),
        _ => error,
    }
}

fn source_revision(state: &Value) -> &str {
    state["publication_base"]
        .as_str()
        .unwrap_or_else(|| s(&state["paper_commit"]))
}

fn checked_intent(state: &Value) -> Result<&Value> {
    let intent = &state["publication_intent"];
    let conversion = &intent["collection_conversion"];
    ensure(
        pending(state)
            && conversion["rebase"]["from_commit"] == source_revision(state)
            && conversion["rebase"]["source_archive_sha256"] == state["source_archive_sha256"]
            && conversion["expected_base"] == conversion["rebase"]["to_commit"]
            && intent["source_tree"].is_object()
            && intent["manifest"].is_object()
            && conversion["build_receipt_sha256"] == digest(&state["build_receipt"])
            && conversion["source_inventory_sha256"]
                == state["build_receipt"]["source_inventory_sha256"],
        "cumulative publication intent differs from original source or checked build receipt",
    )?;
    full_sha(s(&conversion["expected_base"]))?;
    full_sha(s(&conversion["expected_tree"]))?;
    Ok(conversion)
}

/// A retry may restore the original saved sources only while the exact intended
/// write base is current. It never changes the saved intent or provider state.
pub(super) fn permit_retry(state: &Value, remote: &crate::github::State) -> Result<()> {
    let conversion = checked_intent(state)?;
    ensure(
        conversion["expected_base"] == remote.parent && conversion["expected_tree"] == remote.tree,
        "cumulative publication write base advanced; retain exact original intent",
    )
}

pub(super) fn admit(
    state: &mut Value,
    remote: &crate::github::State,
    rebase: Value,
    source_tree: Value,
    manifest: Value,
    receipt: Value,
) -> Result<()> {
    if pending(state) {
        permit_retry(state, remote)?;
        let intent = &state["publication_intent"];
        let expected_rebase = &intent["collection_conversion"]["rebase"];
        ensure(
            ["from_commit", "to_commit", "paths", "source_archive_sha256"]
                .iter()
                .all(|name| rebase[*name] == expected_rebase[*name])
                && intent["source_tree"] == source_tree
                && intent["manifest"] == manifest
                && intent["collection_conversion"]["source_inventory_sha256"]
                    == receipt["source_inventory_sha256"],
            "retried cumulative publication differs from exact original checked intent",
        )?;
        return Ok(());
    }
    ensure(
        state["publication_intent"].is_null()
            && rebase["from_commit"] == source_revision(state)
            && rebase["to_commit"] == remote.parent
            && rebase["source_archive_sha256"] == state["source_archive_sha256"],
        "cumulative publication requires the original checked source and write base",
    )?;
    full_sha(&remote.parent)?;
    full_sha(&remote.tree)?;
    state["build_receipt"] = receipt;
    state["publication_intent"] = json!({"source_tree":source_tree,"manifest":manifest,
        "collection_conversion":{"schema":SCHEMA,"expected_base":remote.parent,"expected_tree":remote.tree,
            "rebase":rebase,"source_inventory_sha256":state["build_receipt"]["source_inventory_sha256"],
            "build_receipt_sha256":digest(&state["build_receipt"])}});
    checked_intent(state)?;
    Ok(())
}

/// After exact Git readback and catalog reservation, acknowledge the one
/// publication and advance the original baseline atomically in the ledger.
pub(super) fn acknowledge(state: &mut Value, revision: &str) -> Result<()> {
    let conversion = checked_intent(state)?.clone();
    full_sha(revision)?;
    let rebase = conversion["rebase"].clone();
    if !state["publication_rebase_history"].is_array() {
        state["publication_rebase_history"] = json!([]);
    }
    state["publication_rebase_history"]
        .as_array_mut()
        .unwrap()
        .push(rebase);
    state["publication_base"] = conversion["expected_base"].clone();
    state["phase"] = json!("publication_pending");
    state["published_commit"] = json!(revision);
    state["expected_manifest"] = state["publication_intent"]["manifest"].clone();
    Ok(())
}

pub(super) fn recover_exact(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    remote: &crate::github::State,
) -> Result<()> {
    let conversion = checked_intent(state)?;
    material_location::ancestor(
        ledger.api,
        material_location::repository(state),
        s(&conversion["expected_base"]),
        &remote.parent,
    )
    .map_err(retry_read)?;
    ensure(
        remote.entries.contains_key(".mathesis/book.json")
            && remote
                .entries
                .contains_key(".mathesis/collection-history.json"),
        "exact intended collection commit lacks migrated book ownership",
    )?;
    reserve_book(ledger.api, s(&state["identity"]["paper"]["id"])).map_err(|err| {
        Error::Retryable(format!("cumulative publication reservation pending: {err}"))
    })?;
    let mut acknowledged = state.clone();
    acknowledge(&mut acknowledged, &remote.parent)?;
    ledger.save(&acknowledged).map_err(|err| {
        Error::Retryable(format!(
            "cumulative publication acknowledgement pending: {err}"
        ))
    })?;
    *state = acknowledged;
    Ok(())
}

/// The caller has already checked the prospective Git tree and manifest and
/// admitted the immutable cumulative intent. Save it before any paper write.
pub(super) fn publish(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    remote: crate::github::State,
    files: &BTreeMap<String, Vec<u8>>,
    modes: &BTreeMap<String, String>,
    managed: &dyn Fn(&str) -> bool,
) -> Result<()> {
    permit_retry(state, &remote)?;
    ledger.save(state)?;
    ledger.api.sync(
        material_location::slug(state)?,
        files,
        managed,
        "Publish checked bilingual paper materials",
        Some(remote),
        modes,
    )?;
    ensure(
        recover_publication(ledger, state)?,
        "cumulative source commit did not become the exact intended Git tree",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::State;
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Failure {
        Intent,
        Paper,
        UncertainCommit,
        RemoteRead,
        AncestorRead,
        Reservation,
        UncertainReservation,
        None,
    }
    struct Git {
        held: Value,
        paper: State,
        controls: Value,
        failure: Failure,
        paper_writes: u32,
        reservation_writes: u32,
    }
    fn sha40(c: char) -> String {
        std::iter::repeat_n(c, 40).collect()
    }
    impl Git {
        fn fixture(failure: Failure) -> Self {
            Self {
                held: json!({"key":"1".repeat(64),"schema":"mathesis.cma-content.v1","phase":"sources_saved","paper_commit":sha40('a'),"publication_base":sha40('a'),"source_archive_sha256":"2".repeat(64),"identity":{"paper":{"id":"fixture","repository":"mathesis-papers/fixture","version":2}},"source_restore_recovery":{"original":"once"},"request":{"original":"provider request"},"build_recovery_history":[{"id":"old receipt"}],"publication_rebase_history":[]}),
                paper: State {
                    branch: "main".into(),
                    parent: sha40('b'),
                    tree: sha40('c'),
                    entries: tree_entries(&BTreeMap::from([(
                        ".mathesis/collection.json".into(),
                        (b"old collection".to_vec(), "100644".into()),
                    )])),
                },
                controls: json!({"book_works":[]}),
                failure,
                paper_writes: 0,
                reservation_writes: 0,
            }
        }
        fn fail(&mut self, expected: Failure) -> Result<()> {
            if self.failure == expected {
                self.failure = Failure::None;
                return Err(Error::Retryable("injected publication failure".into()));
            }
            Ok(())
        }
        fn checkpoint_path(&self) -> String {
            format!("jobs/{}.json", s(&self.held["key"]))
        }
    }
    impl Api for Git {
        fn call(
            &mut self,
            method: &str,
            path: &str,
            _: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            assert_eq!(method, "GET");
            assert!(path.contains("/compare/"));
            if self.failure == Failure::AncestorRead {
                self.failure = Failure::None;
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "injected ancestor read timeout",
                )
                .into());
            }
            Ok(Some(
                json!({"status":"ahead","merge_base_commit":{"sha":sha40('b')}}),
            ))
        }
        fn repo(&mut self, name: &str, _: bool) -> Result<Option<Value>> {
            Ok(Some(json!({"private":name=="production-state"})))
        }
        fn state(&mut self, name: &str) -> Result<State> {
            let entries = match name {
                "fixture" => {
                    if self.failure == Failure::RemoteRead && self.paper_writes > 0 {
                        self.failure = Failure::None;
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "injected remote state read timeout",
                        )
                        .into());
                    }
                    return Ok(self.paper.clone());
                }
                "production-state" => tree_entries(&BTreeMap::from([(
                    self.checkpoint_path(),
                    (packed(&self.held), "100644".into()),
                )])),
                "catalog" => tree_entries(&BTreeMap::from([(
                    "publisher.json".into(),
                    (packed(&self.controls), "100644".into()),
                )])),
                _ => panic!("unexpected repository"),
            };
            Ok(State {
                branch: "main".into(),
                parent: sha40('e'),
                tree: sha40('f'),
                entries,
            })
        }
        fn blob(&mut self, repo: &str, entry: &Value) -> Result<Vec<u8>> {
            match repo {
                "production-state" => Ok(packed(&self.held)),
                "catalog" => Ok(packed(&self.controls)),
                _ => panic!("unexpected read {entry}"),
            }
        }
        fn sync(
            &mut self,
            name: &str,
            files: &BTreeMap<String, Vec<u8>>,
            managed: &dyn Fn(&str) -> bool,
            _: &str,
            state: Option<State>,
            modes: &BTreeMap<String, String>,
        ) -> Result<Value> {
            match name {
                "production-state" => {
                    self.fail(Failure::Intent)?;
                    self.held = serde_json::from_slice(&files[&self.checkpoint_path()])?;
                }
                "fixture" => {
                    assert!(
                        arr(&self.controls["book_works"]).is_empty(),
                        "an uncommitted collection must remain in ordinary collection mode"
                    );
                    self.fail(Failure::Paper)?;
                    let state = state.unwrap();
                    assert_eq!(state.parent, self.paper.parent);
                    assert_eq!(state.tree, self.paper.tree);
                    self.paper.entries.retain(|p, _| !managed(p));
                    self.paper.entries.extend(tree_entries(
                        &files
                            .iter()
                            .map(|(n, b)| (n.clone(), (b.clone(), modes[n].clone())))
                            .collect(),
                    ));
                    self.paper.parent = sha40('d');
                    self.paper.tree = sha40('e');
                    self.paper_writes += 1;
                    self.fail(Failure::UncertainCommit)?;
                }
                "catalog" => {
                    assert!(self.paper.entries.contains_key(".mathesis/book.json") && self.paper.entries.contains_key(".mathesis/collection-history.json"),"ordinary publisher migrated predicate must already prevent collection refresh");
                    self.fail(Failure::Reservation)?;
                    self.controls = serde_json::from_slice(&files["publisher.json"])?;
                    self.reservation_writes += 1;
                    self.fail(Failure::UncertainReservation)?;
                }
                _ => panic!("unexpected write"),
            }
            Ok(json!({"after":self.paper.parent}))
        }
    }
    fn admit_fixture(
        state: &mut Value,
        remote: &State,
        files: &BTreeMap<String, Vec<u8>>,
        modes: &BTreeMap<String, String>,
        manifest: Value,
    ) -> Result<()> {
        let source_tree = json!(files
            .iter()
            .map(|(n, b)| (n.clone(), json!({"sha":blob_sha(b),"mode":modes[n]})))
            .collect::<BTreeMap<_, _>>());
        let rebase = json!({"from_commit":sha40('a'),"to_commit":sha40('b'),"paths":["paper.json"],"source_archive_sha256":"2".repeat(64),"observed_at":now()});
        admit(
            state,
            remote,
            rebase,
            source_tree,
            manifest,
            json!({"source_inventory_sha256":"3".repeat(64),"checkpoint":{"original":"qa"}}),
        )
    }
    #[test]
    fn exact_cumulative_intent_recovers_all_publication_failure_windows() {
        let files: BTreeMap<String, Vec<u8>> = BTreeMap::from([
            (".mathesis/book.json".into(), b"prepared book".to_vec()),
            (
                ".mathesis/collection-history.json".into(),
                b"history".to_vec(),
            ),
            ("paper.json".into(), b"current DOI and metadata".to_vec()),
            (
                "versions/v2/publication/paper.json".into(),
                b"exact anchor".to_vec(),
            ),
        ]);
        let modes = files
            .keys()
            .map(|n| (n.clone(), "100644".to_owned()))
            .collect();
        let manifest = json!({"work":"fixture","version":2,"doi":"10.5281/zenodo.100"});
        for failure in [
            Failure::Intent,
            Failure::Paper,
            Failure::UncertainCommit,
            Failure::RemoteRead,
            Failure::AncestorRead,
            Failure::Reservation,
            Failure::UncertainReservation,
        ] {
            let mut git = Git::fixture(failure);
            let original = git.held.clone();
            let key = s(&original["key"]);
            let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
            let mut state = ledger.get(key).unwrap().unwrap();
            let remote = ledger.api.state("fixture").unwrap();
            admit_fixture(&mut state, &remote, &files, &modes, manifest.clone()).unwrap();
            let intended = state["publication_intent"].clone();
            assert!(publish(&mut ledger, &mut state, remote, &files, &modes, &|_| true).is_err());
            drop(ledger);
            assert_eq!(git.held["publication_base"], sha40('a'));
            assert!(arr(&git.held["publication_rebase_history"]).is_empty());
            assert_eq!(
                git.controls["book_works"],
                if failure == Failure::UncertainReservation {
                    json!(["fixture"])
                } else {
                    json!([])
                }
            );
            let mut ledger = Ledger::new(&mut git, "production-state").unwrap();
            let mut state = ledger.get(key).unwrap().unwrap();
            if !recover_publication(&mut ledger, &mut state).unwrap() {
                let remote = ledger.api.state("fixture").unwrap();
                if pending(&state) {
                    assert_eq!(state["publication_intent"], intended);
                    let mut drift = manifest.clone();
                    drift["doi"] = json!("changed");
                    assert!(admit_fixture(&mut state, &remote, &files, &modes, drift).is_err());
                    let mut bad = remote.clone();
                    bad.tree = sha40('f');
                    assert!(permit_retry(&state, &bad).is_err());
                }
                admit_fixture(&mut state, &remote, &files, &modes, manifest.clone()).unwrap();
                if failure != Failure::Intent {
                    assert_eq!(state["publication_intent"], intended);
                }
                publish(&mut ledger, &mut state, remote, &files, &modes, &|_| true).unwrap();
            }
            assert_eq!(state["phase"], "publication_pending");
            assert_eq!(state["publication_base"], sha40('b'));
            assert_eq!(state["published_commit"], sha40('d'));
            assert_eq!(arr(&state["publication_rebase_history"]).len(), 1);
            for field in [
                "request",
                "source_restore_recovery",
                "build_recovery_history",
                "paper_commit",
                "source_archive_sha256",
                "identity",
            ] {
                assert_eq!(state[field], original[field], "original {field}");
            }
            assert!(recover_publication(&mut ledger, &mut state).unwrap());
            assert_eq!(arr(&state["publication_rebase_history"]).len(), 1);
            drop(ledger);
            assert_eq!(git.paper_writes, 1);
            assert_eq!(git.reservation_writes, 1);
            assert_eq!(git.controls["book_works"], json!(["fixture"]));
        }
    }
}
