//! Refresh only the catalog's final write boundary after long paper publication.
//! A newer code commit is safe only when it descends from the original preflight
//! and every generated destination and publication control retain their original
//! Git identity.
use super::*;

fn protected_entries(tree: &State) -> BTreeMap<&str, (&Value, &Value, &Value)> {
    tree.entries
        .iter()
        .filter(|(path, _)| {
            catalog_managed(path)
                || ["publisher.json", "publish.json", "production.json"].contains(&path.as_str())
        })
        .map(|(path, entry)| {
            (
                path.as_str(),
                (&entry["type"], &entry["mode"], &entry["sha"]),
            )
        })
        .collect()
}

pub(super) fn refresh(api: &mut dyn Api, original: Option<State>) -> Result<State> {
    let original = original
        .ok_or_else(|| Error::Conflict("catalog publication preflight is missing".into()))?;
    let current = api.state("catalog")?;
    ensure(
        current.branch == original.branch,
        "catalog default branch changed during publication",
    )?;
    full_sha(&original.parent)?;
    full_sha(&current.parent)?;
    if original.parent == current.parent {
        ensure(
            original.tree == current.tree
                && protected_entries(&original) == protected_entries(&current),
            "catalog Git identity changed at the same immutable commit",
        )?;
        return Ok(current);
    }
    // Compare only exact provider Git identities, never adopt new generated
    // files or trust an independently edited ownership marker. This includes
    // generated additions, deletions and executable-mode changes.
    if protected_entries(&original) != protected_entries(&current) {
        return Err(Error::Conflict(
            "catalog generated data or publication controls changed during publication; preserve the sealed stage and reconcile the original publication".into(),
        ));
    }
    let comparison = api
        .call(
            "GET",
            &format!(
                "/repos/{ORG}/catalog/compare/{}...{}",
                original.parent, current.parent
            ),
            None,
            false,
        )?
        .ok_or_else(|| Error::Conflict("catalog publication ancestry is unavailable".into()))?;
    ensure(
        comparison["status"] == "ahead"
            && comparison["ahead_by"].as_u64().is_some_and(|n| n > 0)
            && comparison["base_commit"]["sha"] == original.parent
            && comparison["merge_base_commit"]["sha"] == original.parent,
        "catalog publication base is not an ancestor of its current branch",
    )?;
    // sync still uses its ordinary non-forced ref update. A subsequent race or
    // an uncertain mutation is not retried here and retains its original error.
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MovingCatalog {
        current: State,
        comparison: Option<Value>,
        reads: usize,
    }
    impl Api for MovingCatalog {
        fn state(&mut self, name: &str) -> Result<State> {
            assert_eq!(name, "catalog");
            self.reads += 1;
            Ok(self.current.clone())
        }
        fn call(
            &mut self,
            method: &str,
            path: &str,
            body: Option<&Value>,
            _: bool,
        ) -> Result<Option<Value>> {
            assert_eq!(method, "GET", "preflight must not mutate GitHub");
            assert_eq!(
                path,
                format!(
                    "/repos/{ORG}/catalog/compare/{}...{}",
                    "a".repeat(40),
                    "b".repeat(40)
                )
            );
            assert!(body.is_none());
            self.reads += 1;
            Ok(self.comparison.clone())
        }
    }
    fn state(parent: char) -> State {
        State {
            branch: "main".into(),
            parent: parent.to_string().repeat(40),
            tree: parent.to_string().repeat(40),
            entries: BTreeMap::from([
                (
                    "works.json".into(),
                    json!({"type":"blob","mode":"100644","sha":"c".repeat(40)}),
                ),
                (
                    "src/main.rs".into(),
                    json!({"type":"blob","mode":"100644","sha":"d".repeat(40)}),
                ),
            ]),
        }
    }
    fn api(current: State) -> MovingCatalog {
        MovingCatalog {
            current,
            comparison: Some(json!({"status":"ahead","ahead_by":8,
                "base_commit":{"sha":"a".repeat(40)},"merge_base_commit":{"sha":"a".repeat(40)}})),
            reads: 0,
        }
    }

    #[test]
    fn unchanged_catalog_uses_ordinary_current_state_without_compare_or_writes() {
        let original = state('a');
        let mut remote = api(original.clone());
        let checked = refresh(&mut remote, Some(original)).unwrap();
        assert_eq!(checked.parent, "a".repeat(40));
        assert_eq!(remote.reads, 1);
    }

    #[test]
    fn code_only_descendant_preserves_new_code_and_refreshes_the_exact_parent() {
        let original = state('a');
        let mut current = state('b');
        current.entries.get_mut("src/main.rs").unwrap()["sha"] = json!("e".repeat(40));
        current.entries.insert(
            "src/new.rs".into(),
            json!({"type":"blob","mode":"100644","sha":"f".repeat(40)}),
        );
        let mut remote = api(current.clone());
        let checked = refresh(&mut remote, Some(original)).unwrap();
        assert_eq!(checked.parent, current.parent);
        assert_eq!(checked.tree, current.tree);
        assert_eq!(checked.entries, current.entries);
        assert_eq!(remote.reads, 2);
    }

    #[test]
    fn any_generated_update_addition_deletion_or_mode_change_is_a_conflict() {
        for change in 0..4 {
            let original = state('a');
            let mut current = state('b');
            match change {
                0 => current.entries.get_mut("works.json").unwrap()["sha"] = json!("e".repeat(40)),
                1 => {
                    current.entries.remove("works.json");
                }
                2 => {
                    current.entries.insert(
                        "materials/new.json".into(),
                        json!({"type":"blob","mode":"100644","sha":"f".repeat(40)}),
                    );
                }
                _ => current.entries.get_mut("works.json").unwrap()["mode"] = json!("100755"),
            }
            let mut remote = api(current);
            assert!(matches!(
                refresh(&mut remote, Some(original)),
                Err(Error::Conflict(_))
            ));
            assert_eq!(
                remote.reads, 1,
                "never compare or write a conflicting inventory"
            );
        }
    }

    #[test]
    fn publication_control_changes_cannot_be_adopted_as_code_updates() {
        for name in ["publisher.json", "publish.json", "production.json"] {
            for change in 0..4 {
                let mut original = state('a');
                original.entries.insert(
                    name.into(),
                    json!({"type":"blob","mode":"100644","sha":"c".repeat(40)}),
                );
                let mut current = original.clone();
                current.parent = "b".repeat(40);
                current.tree = "b".repeat(40);
                match change {
                    0 => current.entries.get_mut(name).unwrap()["sha"] = json!("e".repeat(40)),
                    1 => {
                        current.entries.remove(name);
                    }
                    2 => {
                        original.entries.remove(name);
                    }
                    _ => current.entries.get_mut(name).unwrap()["mode"] = json!("100755"),
                }
                let mut remote = api(current);
                assert!(
                    matches!(
                        refresh(&mut remote, Some(original)),
                        Err(Error::Conflict(_))
                    ),
                    "{name}: {change}"
                );
                assert_eq!(remote.reads, 1);
            }
        }
    }

    #[test]
    fn missing_preflight_changed_branch_and_rewritten_history_are_not_adopted() {
        let mut remote = api(state('b'));
        assert!(refresh(&mut remote, None).is_err());
        assert_eq!(remote.reads, 0);
        remote.current.branch = "elsewhere".into();
        assert!(refresh(&mut remote, Some(state('a'))).is_err());
        for comparison in [
            None,
            Some(json!({"status":"diverged"})),
            Some(
                json!({"status":"ahead","ahead_by":8,"base_commit":{"sha":"a".repeat(40)},"merge_base_commit":{"sha":"f".repeat(40)}}),
            ),
        ] {
            let mut remote = api(state('b'));
            remote.comparison = comparison;
            assert!(refresh(&mut remote, Some(state('a'))).is_err());
        }
    }

    #[test]
    fn final_sync_uses_the_refreshed_tree_and_never_retries_an_uncertain_write() {
        struct Writer {
            remote: MovingCatalog,
            writes: Vec<(String, Value)>,
            uncertain: bool,
            race: bool,
        }
        impl Api for Writer {
            fn state(&mut self, name: &str) -> Result<State> {
                self.remote.state(name)
            }
            fn call(
                &mut self,
                method: &str,
                path: &str,
                body: Option<&Value>,
                missing: bool,
            ) -> Result<Option<Value>> {
                if method == "GET" {
                    return self.remote.call(method, path, body, missing);
                }
                let body = body.unwrap().clone();
                self.writes.push((path.into(), body.clone()));
                if path.ends_with("/blobs") {
                    return Ok(Some(json!({"sha":blob_sha(&unb64(s(&body["content"]))?)})));
                }
                if path.ends_with("/trees") {
                    assert_eq!(body["base_tree"], "b".repeat(40));
                    let changes = body["tree"].as_array().unwrap();
                    assert_eq!(changes.len(), 1);
                    assert_eq!(changes[0]["path"], "works.json");
                    return Ok(Some(json!({"sha":"e".repeat(40)})));
                }
                if path.ends_with("/commits") {
                    assert_eq!(body["parents"], json!(["b".repeat(40)]));
                    return Ok(Some(json!({"sha":"f".repeat(40)})));
                }
                assert!(path.ends_with("/refs/heads/main"));
                assert_eq!(method, "PATCH");
                assert_eq!(body["force"], false);
                if self.race {
                    return Err(Error::Conflict("later concurrent ref update".into()));
                }
                if self.uncertain {
                    return Err(Error::Uncertain("original ref update".into()));
                }
                Ok(Some(json!({})))
            }
        }
        for failure in [0, 1, 2] {
            let mut current = state('b');
            current.entries.get_mut("src/main.rs").unwrap()["sha"] = json!("e".repeat(40));
            let mut writer = Writer {
                remote: api(current),
                writes: vec![],
                uncertain: failure == 1,
                race: failure == 2,
            };
            let checked = refresh(&mut writer, Some(state('a'))).unwrap();
            let result = writer.sync(
                "catalog",
                &BTreeMap::from([("works.json".into(), b"new generated catalog".to_vec())]),
                &catalog_managed,
                "Refresh checked data",
                Some(checked),
                &BTreeMap::new(),
            );
            if failure == 1 {
                assert!(
                    matches!(result, Err(Error::Uncertain(message)) if message=="original ref update")
                );
            } else if failure == 2 {
                assert!(
                    matches!(result, Err(Error::Conflict(message)) if message=="later concurrent ref update")
                );
            } else {
                let receipt = result.unwrap();
                assert_eq!(receipt["before"], "b".repeat(40));
                assert_eq!(receipt["after"], "f".repeat(40));
            }
            assert_eq!(
                writer.writes.len(),
                4,
                "one original publication attempt only"
            );
        }
    }
}
