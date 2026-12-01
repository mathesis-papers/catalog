# Contributing

## Prove a result from this paper

1. Choose a ready target in `lean/targets.json`. Read its statement, mathematical value and source, then the exact proposition in `lean/targets/TARGET_ID/Target.lean`. Replace `TARGET_ID` with the exact registry key.
2. In GitHub's browser editor, create or edit `lean/proofs/TARGET_ID/Solution.lean` and optional helpers under `lean/proofs/TARGET_ID/Modules/`. Submit one target per PR and only these proof files. No local Rust or Lean build is required. See [GitHub's file-creation instructions](https://docs.github.com/en/repositories/working-with-files/managing-files/creating-new-files).
3. Open a pull request in this paper repository and read the **Mathesis paper proof** check on its current revision. Correct a rejected proof in the same PR and read the new check. Keep the statement, dependencies and checks fixed.

The solution module is `Solution`. Import `Target`, then declare `theorem wishpool_solution : wishpool_target_prop := by` with a complete proof, or `theorem wishpool_disproof : ¬ wishpool_target_prop := by` with a complete proof of the negation. A helper at `Modules/Helpers/Bounds.lean` is imported as `Helpers.Bounds`. Either direction can resolve an open question; a verified negation of a written result flags a source conflict. No `sorry`, proof holes or new axioms may remain in a submitted proof.

Paper proof PRs need a GitHub account, with no NyxID API token or shared Trureturing request registration. The trusted check verifies the exact fixed target; ordinary conforming proofs need no additional mathematical approval. Mathesis preserves original proof evidence and applies existing eligibility rules in the global task pool and leaderboard. Tests, self-work and ports/replays of already credited proofs add no new ranked points. Original paper authors and proof contributors remain separate. Paper proof CI does not establish Trureturing library admission; dependency on or export to that library is optional.

For optional local workspace preparation, follow the [pinned CLI setup](https://github.com/the-omega-institute/mathesis/blob/develop/sdk/proof-harness/README.md#optional-native-cli-for-paper-workspaces), then run `mathesis-proof-harness paper-prepare . TARGET_ID`. Preparation preserves an existing solution; a new starter is unfinished until its `sorry` is replaced. Submit only the proof and allowed helpers. Local compilation does not replace the PR check.

## Other targets and existing routes

If this repository has no ready paper-owned target, start in the [Mathesis task pool](https://mathesis-omega-research.apps.chrono-ai.fun/formalizations) and follow the chosen target's contribution action. Existing shared requests retain their canonical [claim/completion queue](https://github.com/the-omega-institute/trureturing-requests/issues) and shared-library completion and credit rules. A paper PR creates no duplicate request or point.

For an existing author-confirmed Mathesis API target, use `sdk/contribute` and its independent verifier attempt route. That route's NyxID token requirement applies to API submissions. See [Contribute](https://mathesis-omega-research.apps.chrono-ai.fun/contribute) and the [public contribution guide](https://github.com/the-omega-institute/mathesis/blob/develop/docs/CONTRIBUTE.md) for API commands, error reports and collaboration.

## Source, metadata and target maintenance

Propose manuscript corrections, errata, citation/metadata corrections and reproducibility material through a separate issue or maintenance PR for the paper owners to review. These changes do not certify a proof. Source, target, dependency, environment and workflow changes belong to owner maintenance; proof contributors edit only the proof paths above. Owners independently check source correspondence and pinned elaboration before admitting a ready target. Generated source and metadata are refreshed through their owning generator/publisher, retaining original authorship, source identities and verification receipts. Published historical versions remain immutable.
