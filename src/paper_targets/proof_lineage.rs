//! Coalesce already-authenticated historical heads without duplicating a PR.
//!
//! This module does not authenticate releases. Its caller must first replay
//! every original receipt through `verified_release`, including heads that do
//! not become the feed representative. GitHub retains all original releases.
use super::*;

#[derive(Default)]
pub(super) struct ProofLineages {
    prs: BTreeMap<u64, Lineage>,
    withheld: BTreeSet<u64>,
    affected_targets: BTreeSet<String>,
}

struct Lineage {
    target: String,
    first: Value,
    heads: BTreeMap<String, [String; 4]>,
}

fn execution_order(proof: &Value) -> Result<(u64, u64)> {
    let execution = &proof["execution"];
    let positive = |field| {
        execution[field]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::Invalid(format!("missing checked proof {field}")))
    };
    Ok((positive("run_id")?, positive("run_attempt")?))
}

impl ProofLineages {
    pub(super) fn insert(&mut self, target: String, proof: Value) -> Result<()> {
        let number = proof["original_receipt"]["identity"]["pull_request"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::Invalid("missing checked proof PR".into()))?;
        let result = self.insert_checked(number, target.clone(), proof);
        if result.is_err() {
            self.withhold(number);
            self.affected_targets.insert(target);
        }
        result
    }

    /// A tag can identify a pending group, never a checked proof. A failed
    /// original release must not let another head replace its credit receipt.
    pub(super) fn withhold(&mut self, number: u64) {
        self.withheld.insert(number);
    }

    pub(super) fn withheld_prs(&self) -> impl Iterator<Item = u64> + '_ {
        self.withheld.iter().copied()
    }

    fn insert_checked(&mut self, number: u64, target: String, proof: Value) -> Result<()> {
        let receipt = &proof["original_receipt"];
        let identity = &receipt["identity"];
        let order = execution_order(&proof)?;
        let head = s(&identity["head"]).to_owned();
        ensure(revision(&identity["head"]), "missing checked proof head")?;
        let fingerprints = [
            "receipt_sha256",
            "original_plan_sha256",
            "original_record_sha256",
            "original_kernel_sha256",
        ]
        .map(|key| s(&proof[key]).to_owned());
        if let Some(lineage) = self.prs.get_mut(&number) {
            let original = &lineage.first["original_receipt"];
            ensure(
                lineage.target == target
                    && receipt["target"] == original["target"]
                    && receipt["kind"] == original["kind"]
                    && receipt["source"] == original["source"]
                    && receipt["receipt"]["target_digest"] == original["receipt"]["target_digest"]
                    && identity["contributor_id"] == original["identity"]["contributor_id"]
                    && proof["outcome"] == lineage.first["outcome"],
                "conflicting historical proof evidence for provider PR",
            )?;
            if let Some(existing) = lineage.heads.get(&head) {
                ensure(
                    existing == &fingerprints,
                    "divergent historical proof evidence for the same PR head",
                )?;
            }
            lineage.heads.insert(head, fingerprints);
            // Run IDs and attempts are authenticated provider facts. Receipt
            // timestamps and release-list ordering do not choose attribution.
            if order < execution_order(&lineage.first)? {
                lineage.first = proof;
            }
        } else {
            self.prs.insert(
                number,
                Lineage {
                    target,
                    first: proof,
                    heads: BTreeMap::from([(head, fingerprints)]),
                },
            );
        }
        Ok(())
    }

    pub(super) fn held_targets(&self) -> Option<BTreeSet<String>> {
        // Credit belongs to the target's first proof. Withholding only one PR
        // would let a later PR inherit that winning receipt. A failed PR with
        // no authenticated sibling has no known target, so the scope must stay
        // conservatively unresolved for this repository.
        let mut affected = self.affected_targets.clone();
        for number in &self.withheld {
            if let Some(lineage) = self.prs.get(number) {
                affected.insert(lineage.target.clone());
            } else {
                return None;
            }
        }
        Some(affected)
    }

    pub(super) fn into_proofs(self) -> impl Iterator<Item = (String, Value)> {
        let held = self.held_targets();
        self.prs
            .into_iter()
            .filter(move |(_, lineage)| {
                held.as_ref()
                    .is_some_and(|scope| !scope.contains(&lineage.target))
            })
            .map(|(_, lineage)| (lineage.target, lineage.first))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proof(head: char, run: u64) -> Value {
        let head = head.to_string().repeat(40);
        json!({"execution":{"run_id":run,"run_attempt":1},
            "receipt_sha256":sha(format!("receipt-{head}-{run}").as_bytes()),
            "original_plan_sha256":sha(format!("plan-{head}").as_bytes()),
            "original_record_sha256":sha(format!("record-{head}-{run}").as_bytes()),
            "original_kernel_sha256":sha(format!("kernel-{head}").as_bytes()),
            "outcome":"proved","checked_at":"2026-12-01T00:00:00Z",
            "original_receipt":{"identity":{"pull_request":4,"head":head,"contributor_id":42},
                "target":"example","kind":"written-result","source":{"sha256":"source","revision":"source-revision","locator":"Theorem 1"},
                "receipt":{"target_digest":"target","verdict":"proved"}}})
    }

    #[test]
    fn historical_heads_keep_one_original_proof_in_any_listing_order() {
        let original = proof('a', 21);
        let mut later = proof('b', 22);
        // A later receipt with an earlier timestamp cannot displace the actual
        // original execution or its exact source/checker/credit evidence.
        later["checked_at"] = json!("2026-11-01T00:00:00Z");
        for entries in [
            vec![original.clone(), later.clone(), original.clone()],
            vec![later.clone(), original.clone(), later.clone()],
        ] {
            let mut checked = ProofLineages::default();
            for entry in entries {
                checked.insert("example".into(), entry).unwrap();
            }
            assert_eq!(
                checked.into_proofs().collect::<Vec<_>>(),
                vec![("example".into(), original.clone())]
            );
        }
    }

    #[test]
    fn provider_identity_survives_a_login_or_repository_navigation_change() {
        let original = proof('a', 21);
        let mut later = proof('b', 22);
        later["original_receipt"]["identity"]["contributor"] = json!("renamed-contributor");
        later["original_receipt"]["identity"]["repository"] = json!("same-owner/admitted-new-name");
        let mut checked = ProofLineages::default();
        checked.insert("example".into(), original.clone()).unwrap();
        checked.insert("example".into(), later).unwrap();
        assert_eq!(checked.into_proofs().next().unwrap().1, original);
    }

    #[test]
    fn conflicting_target_author_source_or_outcome_is_not_a_repeated_head() {
        for (path, changed) in [
            ("/original_receipt/target", json!("other")),
            ("/original_receipt/kind", json!("open-question")),
            ("/original_receipt/source/sha256", json!("other")),
            ("/original_receipt/source/revision", json!("other")),
            ("/original_receipt/receipt/target_digest", json!("other")),
            ("/original_receipt/identity/contributor_id", json!(99)),
            ("/outcome", json!("disproved")),
        ] {
            let mut checked = ProofLineages::default();
            checked.insert("example".into(), proof('a', 21)).unwrap();
            let mut later = proof('b', 22);
            *later.pointer_mut(path).unwrap() = changed;
            assert!(checked.insert("example".into(), later).is_err(), "{path}");
            assert!(checked.into_proofs().next().is_none(), "{path}");
        }
        let mut checked = ProofLineages::default();
        checked.insert("example".into(), proof('a', 21)).unwrap();
        assert!(checked
            .insert("different-target".into(), proof('b', 22))
            .is_err());
    }

    #[test]
    fn every_historical_head_is_checked_for_divergent_original_assets() {
        for key in [
            "receipt_sha256",
            "original_plan_sha256",
            "original_record_sha256",
            "original_kernel_sha256",
        ] {
            let mut checked = ProofLineages::default();
            checked.insert("example".into(), proof('a', 21)).unwrap();
            checked.insert("example".into(), proof('b', 22)).unwrap();
            let mut repeated = proof('b', 22);
            repeated[key] = json!("different");
            assert!(checked.insert("example".into(), repeated).is_err(), "{key}");
        }
    }

    #[test]
    fn independent_prs_remain_distinct_and_provider_order_includes_attempt() {
        let original = proof('a', 21);
        let mut second_pr = proof('b', 22);
        second_pr["original_receipt"]["identity"]["pull_request"] = json!(5);
        let mut checked = ProofLineages::default();
        checked.insert("example".into(), second_pr.clone()).unwrap();
        checked.insert("example".into(), original.clone()).unwrap();
        assert_eq!(
            checked.into_proofs().collect::<Vec<_>>(),
            vec![
                ("example".into(), original.clone()),
                ("example".into(), second_pr)
            ]
        );
        let mut later_attempt = proof('b', 21);
        later_attempt["execution"]["run_attempt"] = json!(2);
        let mut checked = ProofLineages::default();
        checked.insert("example".into(), later_attempt).unwrap();
        checked.insert("example".into(), original.clone()).unwrap();
        assert_eq!(checked.into_proofs().next().unwrap().1, original);
    }

    #[test]
    fn conflicting_pr_stays_rejected_without_discarding_independent_proofs() {
        let original = proof('a', 21);
        let mut independent = proof('c', 23);
        independent["original_receipt"]["identity"]["pull_request"] = json!(5);
        independent["original_receipt"]["target"] = json!("independent");
        let mut checked = ProofLineages::default();
        checked.insert("example".into(), original.clone()).unwrap();
        checked
            .insert("independent".into(), independent.clone())
            .unwrap();
        let mut conflict = proof('b', 22);
        conflict["outcome"] = json!("disproved");
        assert!(checked.insert("example".into(), conflict).is_err());
        checked.insert("example".into(), original).unwrap();
        assert_eq!(
            checked.into_proofs().collect::<Vec<_>>(),
            vec![("independent".into(), independent)]
        );
    }

    #[test]
    fn withheld_original_cannot_transfer_winning_credit_to_another_pr() {
        let mut checked = ProofLineages::default();
        checked.insert("example".into(), proof('a', 21)).unwrap();
        let mut later_pr = proof('c', 23);
        later_pr["original_receipt"]["identity"]["pull_request"] = json!(5);
        checked.insert("example".into(), later_pr).unwrap();
        checked.withhold(4);
        assert!(checked.into_proofs().next().is_none());
    }

    #[test]
    fn unknown_failed_pr_does_not_infer_a_target_from_its_tag() {
        let mut checked = ProofLineages::default();
        checked.insert("example".into(), proof('a', 21)).unwrap();
        checked.withhold(99);
        assert!(checked.into_proofs().next().is_none());
    }

    #[test]
    fn contradictory_target_associations_hold_both_targets_without_transferring_credit() {
        let mut checked = ProofLineages::default();
        checked.insert("example".into(), proof('a', 21)).unwrap();
        let mut independent = proof('c', 23);
        independent["original_receipt"]["identity"]["pull_request"] = json!(5);
        independent["original_receipt"]["target"] = json!("independent");
        checked.insert("independent".into(), independent).unwrap();
        let mut conflict = proof('b', 22);
        conflict["original_receipt"]["target"] = json!("independent");
        assert!(checked.insert("independent".into(), conflict).is_err());
        assert!(checked.into_proofs().next().is_none());
    }

    #[test]
    fn unreadable_historical_head_holds_its_pr_in_both_discovery_orders() {
        for blocked_first in [false, true] {
            let mut checked = ProofLineages::default();
            if blocked_first {
                checked.withhold(4);
            }
            checked.insert("example".into(), proof('b', 22)).unwrap();
            if !blocked_first {
                checked.withhold(4);
            }
            checked.insert("example".into(), proof('a', 21)).unwrap();
            assert_eq!(checked.withheld_prs().collect::<Vec<_>>(), vec![4]);
            assert!(checked.into_proofs().next().is_none());
        }
    }
}
