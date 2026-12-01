# Executable paper/source intake

`paper-pipeline` joins the existing native source-preparation validator, durable
provider ledger, protected paper maintenance path and catalog publisher. A new
paper target needs no shared-request number. The paper owner retains the target,
source, trusted CI and proof evidence; Mathesis retains discovery and its existing
eligible-credit policy.

Install the existing `mathesis-proof-harness paper-init` assets in the paper
repository first and preserve them through its ordinary owner maintenance. This
uses the checker-pinned Lean/Mathlib profile and real proof/elaboration/publisher
workflows. The optional Trureturing profile remains the existing native interface.
This catalog change does not replace or update that template lane, its upstream
Chrono Harness adoption, checker revision, required checks or repository naming.

Supply `mathesis.paper-intake.v1` as specified in
[`paper-intake-v1.schema.json`](../contracts/paper-intake-v1.schema.json): repository,
protected branch, exact base commit, new stable target ID, written-result versus
open-question kind, exact manuscript Git revision/path/SHA-256/locator/authors/prior
credit, and the complete definitions, domains, quantifiers, assumptions,
conclusions, boundaries, nonvacuity and usefulness brief. Optional `primary:true`
designates the first main theorem; ordinary preparation preserves an existing
primary and every existing target. The complete UTF-8 manuscript member must be
an ordinary blob in the base history. A PDF/URL alone is an explicit source-reader
gap; this version does not pretend copied model text is host-read source.

With the caller-built native binaries available:

```sh
export MATHESIS_PROOF_HARNESS_BINARY=/path/to/mathesis-proof-harness
export MATHESIS_CATALOG_CONTROL_BINARY=/path/to/mathesis-catalog-control

scripts/catalog-control paper-pipeline plan \
  --intake /path/to/intake.json --paper-repository /path/to/paper

scripts/catalog-control paper-pipeline run \
  --intake /path/to/intake.json --paper-repository /path/to/paper \
  --workspace /path/to/paper-run --provider local-codex --rehearsal
```

That is the smallest isolated executable rehearsal: two sequential product
operations, no public writes or credit, then an owner-review bundle. It requires
an installed paper registry at the pinned base and the native binaries; it does
not install/build Lean locally. `--rehearsal` uses a locked private directory for
the **same** checkpoints and policy, and cannot publish or use CMA. The local
adapter uses the installed Codex provider/auth configuration, explicitly selects
`gpt-6.2-sol` and `high`, runs in a read-only sandbox, and has a 900-second process
deadline. These are requested settings, not an assertion that a particular CMA
deployment supports them. Unsupported settings fail with their original logs.

For production, omit `--rehearsal`, pass `--root /path/to/catalog --apply`, and
provide the existing publisher/state credentials and native catalog SDK binary
used for shared capacity. The existing private `production-state` ledger is the
authority. Paper operations share author capacity with material/request jobs.
The run itself consumes no extra provider slot. Unknown jobs and their opaque
fields are retained; unrecognized phases still fail the existing resource gate.
`--provider cma` uses the same owned policy bundle and existing saved CMA lifecycle
protocol, collection workspace, original origin and idempotency identities.
The unresolved CMA/NyxID 404 incident must be repaired at its existing operation
boundary; this implementation is not evidence of recovery and must not be used to
replay the original authoring or rotate credentials.

The provider receives real embedded policy/schema bytes and exact source, not
instructions referring to another machine's local Markdown path. Run
`paper-pipeline resources` to inspect that contract. Each run preserves its exact
contract, source, registry, serialized requests, producer response and auditor
response. Only the explicit `HOST_SHA256` placeholders in the producer's target
and review target digests can be filled mechanically; the raw response is retained,
and the finalized proposal is separately immutable **before** independent audit.
The auditor receives that finalized proposal and its canonical digest. A changed
statement/source cannot reuse the old audit. A `revise` result retains its clause
arguments and omitted source clauses and opens no maintenance/proof intake.

The native `preparation-check` actions `paper-registry` and `paper-validate` share
`paper::source_review` with protected admission. They validate exact source bytes,
Lean identity and syntax, environment, complete clause anchors, bilingual value,
separate operation provenance, review scope and substantive audit fields. These
evidence fences do not decide mathematics. Independent whole-source reasoning and
the protected owner's acceptance remain necessary.

A supported candidate writes `owner-maintenance/lean/...` in the workspace.
Production also creates/reuses one content-addressed **draft** paper-owner PR,
preserving unrelated repository files. A first preparing commit obtains its real
PR number; the final candidate binds that number and exact proposal/audit hashes.
The candidate's `ready` registry state exists on that maintenance branch. Public
readiness still requires the existing authenticated owner merge, actual pinned
closed-Prop elaboration release and source-archive binding. The producer never
approves or merges this maintenance PR. A closed, unmerged PR stays an explicit
repair. A lost update response recovers the existing exact branch/PR; unrelated
branch edits fail closed.

Read the typed resumable result with:

```sh
scripts/catalog-control paper-pipeline status --key RUN_KEY \
  --workspace /path/to/paper-run --rehearsal
```

States include `awaiting_preparation`, `awaiting_audit`,
`requires_source_revision`, `provider_uncertain`, `needs_repair`,
`awaiting_owner_admission`, `awaiting_elaboration`, `stale_source`,
`awaiting_discovery` and `published`. A local interrupted/failed operation never
starts another paid process automatically. It recovers completed original output
with a successful exit or original completion event and a stopped process; otherwise
retain its original request/events/stderr/PID and repair that operation. A provider
error is not evidence that no operation was admitted. No pipeline state grants
proof credit.

`paper-pipeline resume --key RUN_KEY --workspace /path/to/paper-run` advances
the original durable source snapshot and operation handles without reacquiring
or reauthoring them. Use the same `--provider`, and `--rehearsal` or production
`--root ... --apply` mode as the original run. It also retries original cleanup
handles after immutable output has been saved. A source revision is a new intake,
not a modification of this saved run.

After protected admission and its real existing CI, use the ordinary sealed
publisher through the same entry:

```sh
scripts/catalog-control paper-pipeline publish --root /path/to/catalog \
  --key RUN_KEY --workspace /path/to/paper-run \
  --catalog-binary /path/to/mathesis-catalog --stage /path/to/new-sealed-stage --apply
```

An existing stage is resumed rather than regenerated. `publisher::prepare/apply`
retain their current mapping, archive/edition checks, checker admission, owner
authentication, original elaboration/proof releases and publication controls.
This is the existing whole catalog publication, not an extra feed writer. The
paper must already be enrolled as an accepted exact archive edition through those
interfaces. If it is absent, the result names that enrollment/publication gap;
there is no duplicate task registration or API migration. Public completion
requires both the actual `paper-targets-index.json` and the existing
`/api/v1/formalization-requests` paper target to agree by source, target, registry,
checker, environment and state. An interrupted publication keeps the original
sealed stage/receipts and does not restart source preparation.

Contributors then run the existing `paper-prepare PAPER TARGET` or use their own
editor/AI to change only the target's proof/helpers and submit a normal PR. Existing
`paper-plan/verify/aggregate/publish`, kernel/Comparator/NanoDa checks, original
receipt preservation, configured protected auto-merge and eligible-credit rules
continue to decide the proof. A statement/environment/workflow edit is maintenance,
not a verified proof. This preparation entry does not fabricate an upstream-library
admission, proof receipt or leaderboard point.

Validation commands for the caller's bounded sequential native slot:

```sh
cargo test --locked paper_pipeline
cargo clippy --locked --all-targets --all-features -- -D warnings
# In the existing core sdk/proof-harness package:
cargo test --locked paper::source_review::preflight_tests
cargo test --locked paper::tests
```

The ignored catalog tests `native_validator_rejects_live_packet_tampering` and
`cli_resumes_live_outputs_through_native_preflight_without_reauthoring` accept
`MATHESIS_PAPER_REHEARSAL_RUN=/path/to/completed/run.json` and invokes the actual
native validator against the preserved live provider output. The second also
exercises the CLI resume entry and verifies the original operations stay byte
identical and the staged target stays preparing without owner evidence. Both
run no Lean or model process.
Actual positive/wrong-proof/statement-tampering CI, original receipt, auto-merge
and production readback still require the existing real remote Lean workflow and
protected owner gates. Formatting/metadata/static checks or a live model response
do not establish those outcomes.
