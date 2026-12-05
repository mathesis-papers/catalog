# Executable paper/source intake

`paper-pipeline` joins the existing native source-preparation validator, durable
provider ledger, protected paper maintenance path and catalog publisher. A new
paper target needs no shared-request number. The paper owner retains the target,
source, trusted CI and proof evidence; Mathesis retains discovery and its existing
eligible-credit policy.

The whole-paper entry accepts **source selection and credit**, rather than a
preselected theorem ID and hand-filled mathematical brief. It reads every pinned
UTF-8 manuscript member and appendix, asks for the main result, useful lemmas,
definitions and explicit open questions, then independently audits the complete
inventory. Supported candidates enter the same per-target preparation and audit
below. Discovery does not grant source/target admission or proof credit.

Install the existing `mathesis-proof-harness paper-init` assets in the paper
repository first and preserve them through its ordinary owner maintenance. This
uses the checker-pinned Lean/Mathlib profile and real proof/elaboration/publisher
workflows. The optional Trureturing profile remains the existing native interface.
This catalog change does not replace or update that template lane, its upstream
Chrono Harness adoption, checker revision, required checks or repository naming.

Existing public mapped papers without a native proof environment can be
enrolled through the **Existing paper engineering** operator workflow.
Select the exact work, immutable numeric GitHub repository ID and current
edition. The workflow and native command expose four actions.

- `prepare` saves the original installation plan and exact public archive
  binding under `engineering/<repository-id>.json` in the private Ledger.
- `propose` creates or recovers one content-addressed owner installation PR
  with the ten native installer files and any admitted host FILEMAP additions.
  A book repository retains its existing host consistency check. A pure
  collection keeps its original Pages workflow and manuscript unchanged.
- `complete` checks the actual human owner merge and the full original merged
  tree. It records the intent before creating each missing repository-local
  protection or Actions policy. It checks effective default-branch protection
  and a successful native verification run at the installed default revision.
  If an exact successful run is absent, it records the workflow URL and revision
  in `awaiting_native_ci` for the owner to dispatch or observe. The publisher App
  has Actions read permission.
  An existing conflicting owner policy is a hold.
- `status` reads the same durable record.

The operator selects each action explicitly on the default Catalog branch.
Actions for the same numeric repository share one engineering queue; the hourly
publisher has its separate queue. The Ledger revision and exact owner base
checks retain their conflict fences when the two workflows overlap. An hourly
publication cannot cancel a queued engineering action.
The first installation PR has an empty registry so the trusted base contains
the pinned proof workflow before a subsequent mathematical target PR. Lost
branch, PR or settings responses retain their original attempted operation.
The enrollment state occupies no provider authoring slot. Source-first
preparation may continue independently while installation waits. Owner target
handoff requires installed engineering completion when an enrollment exists.
The owner installation and original mathematical preparation preserve their own
identities.

Pure collection repositories use a new V3 enrollment record. The complete
original Git tree must have the collection ownership marker for the exact work
and edition; its source, PDF, paper metadata and Pages workflow must match that
marker. An existing or partial book host, Chrono Harness layout, proof environment
or bootstrap is refused. The original marker and Pages bytes remain bound through
proposal, owner merge, current-branch checking and final verification. Only the
same ten pinned installer files are added. Before creating proof policies,
completion requires the actual native acceptance/rejection self-test and target
extraction/receipt steps on the authenticated owner merge. Its admission records
the native CI and says that book-host CI does not apply; it creates no host-CI
receipt. A later default revision also needs its own successful native run before
creating proof policies, and all final readback gates remain mandatory.
Existing V2 book enrollments retain their original intents, host bytes, owner
merge and host-CI gates. A missing host cannot downgrade an existing enrollment.

For a whole paper, supply `whole_paper::Input` /
`mathesis.whole-paper-input.v1` from
[`whole-paper-v2.schema.json`](../contracts/whole-paper-v2.schema.json) (the input and target Intake remain v1):
`repository`, protected `branch`, exact `base_revision`, complete `members`
(`revision`, `path`, SHA-256), `authors` and `prior_credit`. All source members
must be ordinary Git blobs in that base's history; all installed registry targets
are read with their exact `Target.lean` bytes. Include the full paper and
appendices. An excerpt with the full member's hash is rejected. A partial package
cannot be called a complete paper merely because its byte coverage passes:
independent whole-source reasoning and protected admission remain necessary.
Binary/unsupported/oversized sources fail explicitly; use the existing source
extraction boundary, not a fabricated complete reading.

For newly allocated collections, the Rust `source_members` adapter retains the
original source archive and stages its complete readable members as
`versions/vN/manuscript/<original-archive-path>` before the collection ownership
snapshot. An archive path already under the exact versioned manuscript root is
kept as-is. In particular, `manuscript/a.tex` is preserved at
`versions/vN/manuscript/manuscript/a.tex`: stripping the version root recovers the
exact original member for subsequent target verification.
`versions/vN/.mathesis/manuscript-members.json` records the original archive SHA-256 and
length, format, every original member path and each immutable member's hash and
length. The source descriptor must match before extraction. Decoding is bounded
to a 32-MiB archive, 256 inventory entries, 16 readable files and 2 MiB of expanded
text. Traversal, links, duplicate or case/Unicode-colliding names, binary or empty
members and file/directory collisions are rejected as a complete package. A
rejected package retains the PDF and original source archive with an explicit
`unavailable` gap; it contributes no partial manuscript member set. Existing
immutable destinations must match before any member or report is written.
ZIP intake verifies local and central headers, including their member identities
and overlapping-entry checks, before accepting any member from the package.
PDF-only collections and source archives above the extraction limit retain an
explicit unavailable receipt and continue ordinary publication. Large archives
are hashed with bounded memory; missing sources have no invented archive hash.

ZIP, tar and tar.gz members can enter the source-first selector through their
original paths and real Git blobs. A bounded standalone UTF-8 TeX upload uses
`main.tex` with the exact uploaded bytes. Saved standalone TeX plans using
`manuscript.tex` retain that original identity and can still be exported. Other
formats retain an explicit selection gap. Existing mapped collections and saved
V1/V2 plans keep
their original source acquisition, exact input, resource bytes and operation
identities; this adapter does not backfill or replan them.

New plans explicitly use `mathesis.whole-paper-resources.v2` and the V2
proposal/audit/handoff contract. Typed `SourcedText.clauses` citations are the
sole authoritative **claimed uses**: all eight brief fields, prerequisites and
assessment (credit), for every disposition and every supplied noncandidate brief.
Rust checks each entry-local citation, then derives a `claimed_uses` reverse
index. It retains every entry and clause, with empty role lists for unreferenced
clauses. The index carries its V2 schema, saved plan key, proposal schema and
SHA-256 of the original raw proposal. The whole auditor receives both this view
and the original response; the immutable handoff and per-target contexts retain
the same index. It is a reading aid, not verified support.

`Clause.facets` remains a required array of source-only inventory/proof-reading
annotations; V2 allows it to be empty and never requires it to mirror citations.
All original annotations and unreferenced clauses remain in the inventory.
Candidates still require all eight complete fields and an explicit conclusion;
noncandidates may use `brief:null`. Explicit/derived labels remain fallible claims.
Null briefs do not waive clauses, status/credit reasoning, comparisons,
dependencies, gaps or whole-source coverage. Independent substantive source
review, per-target source-to-Lean audit, owner admission, pinned elaboration,
trusted exact proof CI and credit gates remain necessary.

Saved V1 plans dispatch from their original resources and keep V1 parsing,
nonempty facets and every per-citation facet requirement. Their raw outputs,
requests, handoffs and child contexts are never upgraded or repaired. Unknown
or mismatched contract/resource versions fail closed. Loading a saved plan does
not rebuild it with current default resource bytes.

Every block touched by **any** bound clause must use `mathematical` or `uncertain`
coverage and list all intersecting entries. This includes bibliography blocks
bound only for credit, and clauses on reused/supporting entries. Here the kind
records the block's use in the bound inventory; the coverage argument still
describes its actual reference/context content and does not promote a citation
to a mathematical result. Unintersected reference/context blocks may retain
`references`/`context`; ordinary complete source coverage remains mandatory.
These mechanical checks precede the separate substantive source audit and do
not establish source fidelity, novelty, admission or proof success.

With the caller-built native binaries available:

```sh
export MATHESIS_PROOF_HARNESS_BINARY=/path/to/mathesis-proof-harness
export MATHESIS_CATALOG_CONTROL_BINARY=/path/to/mathesis-catalog-control

scripts/catalog-control paper-pipeline resources --whole-paper
scripts/catalog-control paper-pipeline plan \
  --input /path/to/whole-paper-input.json --paper-repository /path/to/paper
scripts/catalog-control paper-pipeline run \
  --input /path/to/whole-paper-input.json --paper-repository /path/to/paper \
  --workspace /path/to/paper-run --provider local-codex --rehearsal
scripts/catalog-control paper-pipeline status --key WHOLE_RUN_KEY \
  --workspace /path/to/paper-run --rehearsal
scripts/catalog-control paper-pipeline resume --key WHOLE_RUN_KEY \
  --paper-repository /path/to/paper --workspace /path/to/paper-run --rehearsal
```

`--input` selects the whole-paper route; resume/status infer it from the saved
key. `plan` returns the full source-bound plan and makes no provider calls. The
same native registry validator is required. Live run/resume use the existing
`--root ... --apply`, credentials and shared capacity; `--provider cma` selects
the existing adapter for every discovery and candidate operation. Rehearsal
retains the existing local-only restriction. One invocation advances immediately
available stages and returns a typed wait/repair state; it is not a polling daemon.

Local Codex starts with an empty child environment and copies only `HOME`,
`CODEX_HOME`, `PATH`, user/locale/temp settings and the explicit model-client
credentials `OPENAI_API_KEY`, `CODEX_API_KEY` and `OPENAI_BASE_URL`. Existing values
are preserved without rewriting either home directory. Publication, GitHub, CMA,
NyxID, Zenodo, deployment and arbitrary parent environment variables are not
inherited. This boundary applies equally to whole-paper and per-target proposal
and audit operations. Original requests, arguments, checkpoints and recovery
remain unchanged: a saved started operation never authorizes a replacement spawn.

The original private ledger retains `whole-paper/KEY/plan.json`, exact raw
`paper-sources/OP_KEY/whole-paper-proposal.json` and `whole-paper-audit.json`,
their original provider handles/requests/receipts, and
`whole-paper/KEY/handoff.json`. The saved plan includes exact policy/schema bytes,
all source bytes and registry/target pins. Audit digests bind the **original raw
producer bytes**, including whitespace. Even malformed/uncertain output is kept;
resume reads those originals and never starts a replacement author. Saved jobs
continue using their retained policy after a catalog deployment. Changed resource
bytes bind different plans for explicitly initiated new runs. They do not repair
or replace an original rejected plan, raw output, request or receipt, or trigger
an automatic replacement run.

When a V2 audit requests a preparation correction while the manuscript itself
is unchanged, explicitly select one revised preparation:

```sh
scripts/catalog-control paper-pipeline revise --key ORIGINAL_WHOLE_RUN_KEY \
  --workspace /path/to/paper-run --rehearsal
scripts/catalog-control paper-pipeline resume --key RETURNED_REVISED_KEY \
  --paper-repository /path/to/paper --workspace /path/to/paper-run --rehearsal
```

Live selection uses the existing `--root ... --apply` instead of `--rehearsal`.
`revise` makes zero provider calls. It requires the actual completed original
proposal/audit, exact retained handoff, no advanced candidates and completed
cleanup. Unknown, pending, unsupported V1 and already revised runs cannot use it.
The new plan preserves the exact input, source, target inventory and execution
policy; it binds the original plan and raw rejected packets as correction
context. Its own retained compatible contract describes this optional evidence.
Old plans without it serialize unchanged and keep their original resources.

The original checkpoint gains one fenced child link; its original plan,
requests, outputs and receipts remain unchanged. Repeated selection returns that
same child, including after a deployment. A crash-created unlinked child cannot
start provider work and is recovered on selection. Only explicit `resume` of the
selected key activates it; status, deployment, reconciliation and resume of the
original key do not activate or follow it. After activation, the existing worker
may recover its original new handles under the same admission/capacity rules.
The new producer sees the actual rejection, and a separate new auditor checks
the complete source again. A second revision is not admitted. Ordinary target
admission, elaboration, proof CI and credit gates remain required.

The handoff retains the complete inventory, incomplete entries with actionable
gaps, exact source clauses, prerequisite arguments and dependency IDs. `revise`
advances zero candidates. Supported candidates deserialize directly into the
existing `Intake` below, with stable source-derived target IDs. Both per-target
operations receive the original handoff/candidate/dependency context. Candidates
using the V2 contract must retain their selected conclusion's exact source bytes
in the per-target proposal clauses; several exact excerpts may cover one anchor.
A different result in the same manuscript cannot satisfy that selection merely
by retaining its file hash and target ID. This is a byte-binding check; the
independent auditor still judges the complete source-to-Lean correspondence.
Original single-target and V1 jobs retain their saved contract. Candidates
advance in prerequisite order, including dependencies through supporting/reused
entries. A target or any transitive prerequisite spanning multiple members stays
`source_incomplete`: the existing per-target source contract carries one member.
This limitation is explicit rather than dropping an appendix or adding a lemma
as a weakening hypothesis.

Only one candidate advances at a time. Its bundle is staged at
`owner-maintenance/TARGET_ID/lean/...`; live `--apply` reuses the existing draft
maintenance PR operation. At `awaiting_owner_admission`, `awaiting_elaboration`
or `awaiting_discovery`, use the **child key** in `active_child`/`children` with
the existing `paper-pipeline publish` command below after protected review/CI.
Resume the whole-paper key afterward. Only the preceding child's validated
published registry revision can become the next candidate's base; the original
handoff intake/source/policy remains unchanged and the derived base is recorded
in the child link. Make that Git object available in `--paper-repository` through
the ordinary checkout/update process. Missing objects or source/environment drift
retain the original job and require repair. Serialization avoids sibling
maintenance bundles overwriting one another's registry targets. There is no
automatic owner authentication, approval or merge of target maintenance.

`awaiting_candidate_intake` and `candidate_intake_complete` describe this
coordination. The latter means every supported candidate completed the existing
discovery route, or the complete audited inventory contained no candidates;
incomplete questions still remain visible. It does not mean the paper is fully
formalized or every question solved. Normal exact-target proof CI and original
receipts remain the proof/eligible-credit authority.

For the existing single-target route, continue supplying `mathesis.paper-intake.v1` as specified in
[`paper-intake-v1.schema.json`](../contracts/paper-intake-v1.schema.json): repository,
protected branch, exact base commit, new stable target ID, written-result versus
open-question kind, exact manuscript Git revision/path/SHA-256/locator/authors/prior
credit, and the complete definitions, domains, quantifiers, assumptions,
conclusions, boundaries, nonvacuity and usefulness brief. Optional `primary:true`
designates the first main theorem; ordinary preparation preserves an existing
primary and every existing target. The complete UTF-8 manuscript member must be
an ordinary blob in the base history. A PDF/URL alone is an explicit source-reader
gap; this version does not pretend copied model text is host-read source.

The original commands remain available:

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
authority. Paper operations share author capacity with material/request jobs in
their original CMA workspace. The collection and external workspaces have
independent admission pools; unknown legacy reservations remain conservative
holds in every pool until their original scope or completion is established.
The run itself consumes no extra provider slot. Unknown jobs and their opaque
fields are retained; unrecognized phases still fail the existing resource gate.
Fresh provider stages use `Checkpoints::admit`: the production Ledger reads all
job blobs from one Git tree, asks the existing SDK admission policy using the
configured per-workspace `authoring_concurrency`, and creates the absent intent
with that exact snapshot as its commit parent. A competing head update rejects the non-force ref
write before a local spawn or CMA request. Full capacity returns a resumable wait;
a ref conflict requires rereading the ledger. An uncertain write requires
recovering its original key, because the intent may already have been saved.
Per-target and whole-paper proposal/audit stages, local Codex and CMA, compete
with curation and hosted materials through this same transition. Saved operations
retain their original requests, origins and recovery protocol; resuming one does
not reserve a replacement slot or reconstruct a provider request.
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

A per-target producer whose original output deterministically fails finalization,
or a prepared target whose completed independent source audit requests revision,
can receive one explicit correction of the same immutable intake. Supply a
bounded UTF-8 correction describing the required source correspondence:

```sh
scripts/catalog-control paper-pipeline revise --key ORIGINAL_TARGET_KEY \
  --correction /path/to/correction.txt --workspace /path/to/paper-run --rehearsal
scripts/catalog-control paper-pipeline resume --key RETURNED_TARGET_KEY \
  --workspace /path/to/paper-run --rehearsal
```

The live path uses `--apply` and the production root. Selection validates the
original provider request, saved raw proposal, terminal receipt and cleanup.
For audit-requested corrections it also validates the original finalized
proposal and both independent audit and native preflight evidence. Selection
requires the absence of owner or publication activity. The derived key binds
the immutable target identity, original execution profile, rejection and
correction. Selection spends zero provider calls and repeated selection of the
same correction returns the same key. Each rejected record retains its evidence
and gains one fenced link to its selected correction. A source-first target may
receive one mechanical correction followed by one mathematical correction when
the mechanical child's independent audit requests revision. An audit-only
correction uses the full budget, as does the single correction for a legacy
target. Explicit resume activates the selected key. When new admissions and CMA
source-first reconciliation are enabled, the scheduled caller may select and
activate a correction of the active target after verifying completed cleanup
and both the rejection and its evidence. The correction retains the backend,
workspace, exact source, environment and target ID. The fresh source auditor
reads the original context and new proposal. The whole-paper run follows the
activated child and retains the preceding candidates, original child key and
outcome. Prepared export and adoption retain every activated checkpoint and its
receipts. Unknown provider, cleanup or owner outcomes remain on their original
handles.

After the paper owner's maintenance merge, CI and ordinary catalog publication,
observe the original per-target job without starting a publisher or model:

```sh
scripts/catalog-control paper-pipeline observe --key ORIGINAL_CHILD_KEY \
  --workspace /path/to/paper-run --rehearsal
```

The command anonymously reads the existing fixed public feed and Mathesis API,
reusing the ordinary exact source/target/environment/registry and admission
readback checks. It updates only that original local checkpoint; the production
Ledger route uses the existing `--root ... --apply` instead of `--rehearsal` and
retains its normal CAS fence. No repository write, publication, model operation
or proof credit is created. Missing evidence remains waiting, mismatches remain
stale/waiting, and failed current reads clear any old successful readback. Once
the child is `published`, resume the whole-paper key to prepare the next candidate
at the preceding child's validated registry revision. Original source packets,
audit, registry snapshot and provider handles are never rewritten.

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
cargo test --locked whole_paper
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

`paper_pipeline::whole` tests compose full-source producer/auditor intents with
the original provider lifecycle, original-byte handoff, per-target caller,
dependency ordering, serialized owner gates, uncertainty and CLI recovery. Their
provider and planner fixtures confer no mathematical admission or real-backend
evidence. For retained compatible whole-paper/local outputs, the opt-in replay is:

```sh
MATHESIS_WHOLE_PAPER_REHEARSAL_RUN=/path/to/checkpoints/jobs/WHOLE_RUN_KEY.json \
  cargo test --locked paper_pipeline::whole::tests::cli_resumes_retained_whole_paper_without_reauthoring \
  -- --ignored --nocapture --test-threads=1
```

It requires a saved whole-paper handoff and original child checkpoints already at
owner admission; it never generates discovery packets from single-target model
outputs. The test requires the retained parent to be at
`awaiting_owner_admission`; use the ordinary `status` and per-child `observe`
commands for a completed parent rather than changing its preserved phase to fit
the fixture.

The complete Hanna V2 source exercise reached `candidate_intake_complete` on
2 December 2026. Its original rejected plan
`3897742c7d22c6a5a85fd5e2c77e1165903f14e77dcc50587dbb4faf09bf04f9`
retains the independent audit and a single preparation-revision link to
`88f10ec20008cf94562f5eb17a3b1251c07099dc488576f5b7bcefb88034df7f`.
That revised plan retained the complete 16,833-byte manuscript and its ten-entry
inventory. Existing targets were reused, reported known results kept their source
status, and the incompletely specified primorial-limit question remained
`source_incomplete`.

All three supported new targets completed per-target preparation, separate source
audit, protected owner admission, pinned elaboration and public discovery:

| Target | Protected owner admission | Saved catalog/API readback |
| --- | --- | --- |
| Logarithmic reconstruction | [Hanna PR #5](https://github.com/mathesis-papers/hanna-a381355/pull/5), registry `f650e24304f0b08dd350e4a18d90bcb72433ad66` | Snapshot 188 |
| Prescribed diagonals | [Hanna PR #7](https://github.com/mathesis-papers/hanna-a381355/pull/7); subsequent registry `beb9d3c1005861d93b90cecf59fbe734124fe076` | Snapshot 193 |
| Finite maximal parity runs | [Hanna PR #9](https://github.com/mathesis-papers/hanna-a381355/pull/9), registry `736c011dde454fc82da1354f517586791459f1e0` | Snapshot 196 |

The final target's [original elaboration run](https://github.com/mathesis-papers/hanna-a381355/actions/runs/46808340510)
and [permanent elaboration record](https://github.com/mathesis-papers/hanna-a381355/releases/tag/paper-elaboration-736c011dde454fc82da1354f517586791459f1e0)
retain the actual pinned environment and target digests. The source operations'
original outputs, rejection and correction links remain preserved, and cleanup
is complete for the successful chain's producer and auditor operations. These
are published targets awaiting proofs; their preparation and elaboration grant
no proof credit. This exercise used the local Codex adapter. The ordinary
production Ledger/CMA caller still needs its own runtime readback; local rehearsal
records are not copied into that Ledger.

The read-only real-source plan/CLI check uses the same native registry validator:

```sh
MATHESIS_WHOLE_PAPER_INPUT=/path/to/whole-paper-input.json \
MATHESIS_WHOLE_PAPER_REPOSITORY=/path/to/paper \
  cargo test --locked paper_pipeline::whole::tests::cli_plan_reads_selected_real_paper_and_installed_registry \
  -- --ignored --nocapture --test-threads=1
```

This reads the full selected Git members and all installed target bytes, with no
model or Lean process. It does not substitute for the composed real provider
source exercise or actual owner/CI/publication evidence.

The existing serialized hourly/manual publisher now invokes one owned Rust
consumer, `paper-pipeline reconcile --stage STAGE --workspace WORKSPACE`. It
enumerates production Ledger records first, resumes original children and whole
parents using saved plan/source/policy/backend/workspace/handles, and then selects
genuinely new published sources while fewer than `whole_paper.source_concurrency`
(1..=32, default 1) source-first parents are active. The reserve step re-counts
active sources under the Ledger fence, so concurrent callers cannot exceed it.
Every paid stage still requires the shared atomic workspace capacity. Completed valid child packets use
the existing bundle/draft owner-PR interfaces. The ordinary sealed publisher on
the next invocation discovers actual owner admission and pinned elaboration;
the caller consumes its exact feed and public API readback before continuing
the original parent. It introduces no additional feed writer or proof admission.

`production.json` enables whole-paper recovery and new source admission with
`whole_paper.enabled=true` and `whole_paper.new_admissions=true`. The workflow also
requires its existing non-dry-run/material-automation gates plus explicit
`MATHESIS_WHOLE_PAPER_AUTOMATION=enabled` for its fresh scoped App/provider
capabilities and `--apply`. Disabled/dry-run returns an explicit skip before
credentials, Ledger, source acquisition or provider calls. With the workflow
opt-in and `--apply`, recovery enumerates the original production jobs, preserves
their handles and receipts, and observes existing completed work. Fresh sources
still require a free source slot, exact current public edition and shared
atomic workspace capacity. Operators may set `new_admissions=false` for recovery
only: new sources then report `skipped_new_admissions_disabled`, and delayed new
paid stages of retained parents are also fenced. Saved paid intents remain on
their original recovery path. The configuration alone does not establish a new
paid source operation or its completion. Validate the ordinary caller's real
Ledger/CMA recovery and public readback separately from activation.

Fresh source selection consumes the unchanged sealed publisher projection,
eligible work/version, original authors/credit, complete archive inventory and
hash/length, exact immutable Git manuscript bytes, authenticated installed
repository continuity and existing protected checker/workflow policy. The
capability gate applies even when the installed target registry is empty. The
adapter supports bounded complete packages of up to 16 readable TeX/Markdown/text
ZIP members and 2 MiB of total readable source, including ancillary context,
through the existing archive-to-Git binding. Unsupported binary/extraction
formats, missing external definitions and cross-member per-target semantic gaps
remain separate explicit limitations. Missing exact published source bindings,
absent enrollment or an unavailable compatible backend are explicit gaps; the
adapter does not select a partial/truncated paper or invent an extraction contract.
Existing native whole/source validation and separate substantive audit remain
authoritative. A published work/version/archive binding is retained on the
original whole record; unrelated base/policy deployments cannot reauthor it.
Older original whole/child/provider records are compared to exact archive
members before fresh planning, without rewriting their original records.
Prepared/terminal child and whole-parent shortcuts also retry saved CMA cleanup
through the original operation's provider origin, agent and stop/delete handles.
Pending or unavailable cleanup remains an actionable wait and holds the existing
shared capacity until completion is observed; owner/publication observation can
continue without the producer adapter. Disabling fresh admissions does not
disable recovery of these saved operations.

Scope is the owned default-branch hourly/manual publisher and its existing
workflow-contract assertions. Shared checks, branch protection, runner defaults,
upstream repositories, ordinary proof-only CI/receipts/eligible credit and
protected owner maintenance are unchanged. Controlled caller/Ledger/capability
tests and the Hanna source exercise cover their respective boundaries. The
ordinary scheduled production caller's CMA execution and recovery remain a
separate runtime acceptance. Cross-store checkpoint graph adoption is not
provided.

New intakes may name the exact admitted current repository when the immutable
base includes `lean/repository-continuity.json`. That file supplies only a
navigation hint: scoped provider reads and the owning `paper-location` command
must authenticate the provider ID, protected owner admission, exact installed
bytes and revision. Before creating a new plan, Rust binds its repository to the
original scientific registry origin. This applies to both single-target and
whole-paper input. Ordinary repositories and pure immutable loaders retain
strict exact-name checks. Saved plans, requests, handoffs and candidate derivation
are never renamed or regenerated.

Owner maintenance resolves the current provider location before writing and
recovers the original content-addressed branch/PR. A retained pre-enrollment
branch may append a commit integrating the authenticated current trusted base,
preserving the exact original proposal/audit/source files and current continuity.
This requires an unchanged original registry and an exact known preparation
tree; registry drift or unrelated branch edits require explicit repair. Original
provider requests, operation keys, handoffs, receipts and credit remain intact;
no author is restarted. The existing owner review, exact Lean CI and publication
gates still apply. Missing/rejected source credentials cannot admit a migration.

## Source-first preparation of an existing publication

Source-first preparation uses the published edition's archive before installing
any owner target registry or proof workflow. A direct read-only plan uses the
current public repository, its authenticated numeric provider identity and exact
Git commit/tree, its versioned publication record and matching public source
archive. It loads every readable archive member and checks its exact Git bytes.
The repository's existing registry and target bytes, when present, are retained
as source evidence. A missing registry is recorded at the pinned tree and
formalization coverage remains unknown. Auxiliary code and data enter the packet
as source text, with no execution or certificate verification receipt.

The native proof harness exposes its exact Mathlib or Trureturing preparation
profile, including file bytes and digests, without installing it. The existing
durable producer and independent source audit read the whole manuscript. The new
source-first contract requires mathematical priority justification and comparison
with other results, including independent utility of consequences and
specializations. The auditor checks these judgments. Candidate order respects
prerequisites and ranks available candidates by the audited priority with a
stable entry-ID tie break. The current single-member target interface has an
explicit `interface_limit` disposition for a completely stated cross-member
result. A source gap has the existing `source_incomplete` disposition.

Each candidate enters the same durable per-target preparation and independent
source audit. The pure checker validates the candidate and source correspondence
using the pinned profile, with `admitted: false` and `proof_credit: false`.
`prepared` records this evidence. Subsequent owner admission, elaboration and
publication require their existing interfaces and actual receipts.

```
scripts/catalog-control paper-pipeline plan --source-first --repository OWNER/PAPER
scripts/catalog-control paper-pipeline run --source-first --repository OWNER/PAPER \
  --workspace WORKSPACE --apply
scripts/catalog-control paper-pipeline reconcile --source-first --stage STAGE \
  --workspace WORKSPACE --apply
scripts/catalog-control paper-pipeline status --key ORIGINAL_RUN_KEY --workspace WORKSPACE
```

A direct source-first run consults the existing original job identities before
admitting work against an edition. A matching historical scope reserves that
edition, including a partial historical package. Reconciliation continues to
respect the existing durable controls and original saved requests. The direct
entry requires the scoped source reader and a current native proof harness that
supports `paper-preparation-profile` and `paper-validate-independent`.

An existing full-source checkpoint can be exported without any new model calls.
The export preserves the original complete published archive, exact Git members,
actual producer and auditor bytes and identities, inventory, handoff and
original/effective child artifacts. Historical auxiliary members outside the
original audit scope retain that fact separately from the candidate outcome.

An already supported source-first candidate can enter a paper's owner-maintenance
route without another model operation. Use the current clean paper checkout and
the original whole-paper key and exact target ID:

```sh
scripts/catalog-control paper-pipeline owner-stage --key ORIGINAL_WHOLE_KEY \
  --target EXACT_TARGET_ID --paper-repository /path/to/clean-paper \
  --workspace /path/to/original-run --output /path/to/new-owner-stage --rehearsal
```

For original jobs in the private Ledger, omit `--rehearsal` and supply the ordinary
catalog root and state-reader credentials. This command reads the original store;
it never updates jobs, calls a provider, compiles Lean or publishes a repository.
The parent output directory must already exist. `files/` contains only the
reviewable additive patch; `plan.json` binds its current Git base, exact source,
native checker/environment, original operation and receipt identities, and file
hashes. Repeated staging into different new directories produces the same bytes.
An existing destination, including a dangling symlink, is never overwritten.

The owning `paper-init` installer runs in disposable staging and preserves an
existing exact owner policy. The owning `paper-validate` checks the original
finalized proposal, original raw source audit and manuscript again against that
registry. Unsupported audits, uncertain operations, changed source/profile,
existing target IDs or conflicting policies remain explicit errors. The actual
paper checkout and original jobs remain unchanged on success or failure.
The original plan and selected manuscript revision must be ancestors of the
current owner branch; merely retaining their Git objects on unrelated history
does not qualify.

Without `--owner-pr`, the new registry entry stays `preparing`. After opening the
ordinary owner-maintenance PR, repeat into a new directory with `--owner-pr N` to
bind the original preparation artifacts to that exact PR. This is a proposed
registry change: actual pinned closed-`Prop` elaboration and the authenticated
protected owner merge still precede public readiness. The command issues no proof
receipt, admission, automatic merge or contribution credit. Manuscript, previous
targets, proofs, notes and original provider packets retain their identities.

Scheduled source-first reconciliation can open this draft when the public
owner repository already has the admitted paper registry, proof workflows and
protected default branch. The whole-paper job and effective child stay
`prepared`. The child's Ledger checkpoint binds the checked patch to the
protected base and records the original draft branch, pull request and proposed
final head. The draft includes the original audited priority, rationale and
dependencies. After an interrupted write, reconciliation observes the original
branch or PR before taking any further action. Missing policy, a moved base
that would require another write, or conflicting owner work appears as an
actionable wait. The checked publisher feed and public API establish
publication after protected review, merge and pinned elaboration.
An owner correction can satisfy the handoff when that same PR retains the
original target, proposal and audit on its admitted history. The observation
binds both packet digests and the owner's admitted revision. A later candidate
still requires its own source audit and owner checks.

```
scripts/catalog-control paper-pipeline export --key ORIGINAL_RUN_KEY \
  --workspace WORKSPACE --paper-repository IMMUTABLE_GIT_CHECKOUT \
  --version N --output PREPARED_SOURCE_EXPORT.json
```

Existing collected editions may use either `versions/vN/publication/` or the
older `versions/vN/` layout. The latter is selected only when the newer directory
is absent at the bound Git commit. Both planning and export check the same
versioned record and archive bytes. The source-first plan retains the actual
reported public Lean source at its immutable revision when available, with its
source byte digest and explicit reported-evidence scope.

For an isolated source-first rehearsal, use `run --source-first --snapshot-only
--rehearsal` with the normal repository and workspace options. It validates and
stores the original plan, returns the exact bounded producer prompt size, and
starts zero model operations. Then resume the returned key in the same
workspace using `resume --rehearsal --provider local-codex` from a clean execution
environment containing the normal Codex CLI configuration and pinned harness
path. The source-acquisition GitHub credential is only needed in the first
invocation. This allows local generation and source review without passing the
source reader or publication credentials into the model process.

A source-first whole-paper producer may complete and preserve its output while
native validation rejects the packet before an independent audit starts. This
allows one explicit preparation revision through the existing `revise` command
when the exact producer request, output, terminal receipt, cleanup and original
validation rejection remain available. The revision carries the original raw
bytes and rejection, with no audit fields. The original preparation stays
fenced by the selected-child link. Only an explicit resume of that child starts
the new producer and its subsequent independent auditor. If that first genuine
independent audit requests changes, one explicit mathematical audit correction
is available for a source-first mechanical-correction child. It binds the full
parent chain, original producer and auditor bytes, operation digests and actual
audit findings. Source-first therefore permits at most one mechanical correction
and one mathematical audit correction. An audit-only correction retains its
single-revision rule. Prior formalization coverage uncertainty belongs in the
assessment and selection evidence, while missing mathematical source support
requires the existing `source_incomplete` disposition. Equality attainability
requires source-supported proof or an exact example, and existence or nonvacuity
claims need the actual supporting passage within their entry.

## Prepared target publication

Within one source-first parent, every candidate child is advanced on each
invocation; the first child that is not yet prepared becomes `active_child` and
determines the parent's phase. Children therefore progress concurrently, subject
to the shared capacity.

The ordinary publisher projects completed source-first preparations to
`prepared-paper-targets-index.json` and `prepared-paper-targets/<digest>.json`
in the Catalog and paper site. It matches the selected public edition against
live Mathesis authorship, archive consent and exact archive bytes. The Rust
producer reconstructs the complete source handoff from both original operation
outputs, checks each target proposal and independent audit against the persisted
profile and source, and emits only the prepared record. The published package
contains the selected exact manuscript member and Lean source, linked by the
archive, member, Lean and package digests. The index includes mathematical
reading, priority band, dependency links and provenance digests. The repository
revision and immutable GitHub source link are retained. Operation requests,
raw audits, private review and provider logs remain in the private ledger.

A parent that is not yet complete publishes each child whose own preparation
is complete; the complete handoff check still applies once the parent is
`prepared`. A run whose projection fails validation is withheld with a logged
reason without suppressing other papers' rows; duplicate identities remain a
hard failure.

### Unified target template and statement check

With `whole_paper.template_projection=true`, each prepared row also carries
`template` (`mathesis.formalization-target-template.v1`). It is built only from
the audited handoff, with no model call:

- `role` comes from the inventory entry;
- `status` is `awaiting_formalization` for a written result and `open` for an
  open question;
- `fields` holds the eight audited brief facets (definitions, domains,
  quantifiers, assumptions, conclusions, boundaries, nonvacuity, why_useful)
  plus the entry's prerequisites;
- `coverage` states the actual comparison scope: new relative to the paper
  repository's own targets, with external libraries `not_checked`;
- `lean_check` is the saved statement check.

Enable the flag only after the consuming Mathesis deployment accepts
`template`, because its index parser rejects unknown fields.

### Directly prepared bank

`prepared-batch/<work>.json` (`mathesis.direct-prepared-batch.v1`) holds
targets prepared directly from a paper's public repository, outside the
ledger: a producer with the pinned statement check in its loop, an
independent auditor, one repair round on blocking issues and a separate
bilingual reading. Only entries whose local statement check passed, whose
audit matched and whose reading validated are written; the rest are listed
under `withheld` with reasons, and author claims not made targets under
`excluded`.

The publisher projects bank entries into the same prepared rows as ledger
children. It trusts nothing in the file for the source binding: the work must
be the current public edition and archive, the repository must be the mapped
public paper repository, and the source member is fetched at the pinned
revision and every quoted byte span re-hashed. The statement check is the
independent `prepared-checks/` record: `check-prepared` elaborates bank
statements with the ledger's, a failed record withholds the row and a missing
one publishes it as `pending`. One paper's stale or inconsistent bank withholds
only that paper.

`paper-pipeline direct-run` produces the bank. It runs these stages for each
work in its own directory under `--state DIR/work/<work>/`:

- **input**: the public paper repository is cloned (or reused when its archive
  is the current edition, found at the root, under `versions/vN/` or under
  `versions/vN/publication/`); its manuscript text members, the author-confirmed
  claims of `formalization/nodes.json` and the work's existing registry targets
  are copied.
- **produce**: a producer agent writes candidates with the nine template
  fields, exact source quotes and one `Target.lean` each. It runs
  `direct-leancheck` (the pinned statement check) and `direct-selfcheck` (the
  mechanical checks below) in its loop.
- **fix**: when the mechanical checks still fail, one correction round.
- **check**: the orchestrator's own pinned check of every exact Lean file.
- **audit**: an independent agent reads the whole manuscript and compares each
  statement, the exclusions and omissions.
- **repair**: one producer repair round and a fresh audit, only for a
  candidate gap, a blocking omission or an exclusion gap.
- **reading**: a separate bilingual reading with priority and dependencies.
- **export**: the bank file, re-derived from the exact source bytes.

Every claim must become a target or be excluded with a reason. The mechanical
checks are exact source quotes, the target shape (`import Mathlib`, a closed
`def wishpool_target_prop : Prop`, no forbidden tokens) and claim coverage.
They run in the agents' tool and again at acceptance. Each stage leaves its own
file and is skipped when present, so a rerun resumes; a per-work lock keeps
runs apart and a failure is saved in `error.json` without stopping other
works. When the accepted version changes, the old work directory moves
under `DIR/superseded/` and the new version is prepared afresh. Claude Code (`--agent claude`, default) and Codex (`--agent codex`)
receive identical prompts and tools; nothing an agent reports is accepted
except through these checks. At most three Lean elaborations run at once per
state directory, and a canary elaboration first refuses a cold Mathlib cache.

```sh
MATHESIS_PROOF_HARNESS_BINARY=... mathesis-catalog-control paper-pipeline direct-run \
  --root CATALOG --state DIR --registry FORMALIZATION/index/paper-targets.json \
  --workspace LEAN_WORKSPACE --works all [--stages prepare,reading,export] \
  [--parallel 6] [--agent claude|codex] [--producer-model M] [--auditor-model M] \
  [--reader-model M] [--budget USD] [--repair on|off]
```

The bank is reviewed content: commit the changed `prepared-batch/` files
through the ordinary branch review. The run reads no ledger and publishes
nothing.

`paper-pipeline lean-workspace --output DIR` writes the pinned harness Mathlib
profile. `paper-pipeline check-prepared --workspace DIR [--limit N] [--parallel N]
--apply` then reads prepared children from the private ledger and elaborates
each exact `Target.lean` once with `mathesis-proof-harness elaborate`. That run
applies the closed-`Prop` guard and checks the receipt's target and workspace
digests. It saves one record per target digest and environment under
`prepared-checks/`, outside `jobs/`, so a record never occupies provider
capacity.

- A statement refused by Lean, by the target format or by its deadline is
  recorded as `failed`, and its row is withheld from the public index.
- Infrastructure failures are reported and never recorded, so the next run
  retries them.
- A row without a record is published as `pending`.

`paper-pipeline check-target --workspace DIR --target FILE` runs the same
check on one local `Target.lean` and prints `passed` or the Lean refusal. It
reads no ledger and records nothing; preparation tools use it to iterate on a
statement before it is saved.

Load the workspace's Mathlib `.olean` files into the page cache before a batch
(for example by reading them once). On a slow disk the first `import Mathlib`
can exceed the per-statement deadline and be refused; once cached, a statement
check takes seconds.

The `prepared-lean-check` job runs after each publication in the same
serialized workflow unless `MATHESIS_PREPARED_LEAN_CHECK=disabled`. A passed statement
check is not a proof, owner admission, receipt or credit.

The prepared index lists active preparation opportunities. During the same
publisher pass, the existing sealed paper-target discovery may establish that a
prepared candidate has become ready through protected owner admission and actual
elaboration. A proved target with the same authenticated owner admission and
original proof binding also closes the preparation opportunity. The publisher
removes that duplicate prepared entry only for the same live provider repository
ID, immutable target identity, exact public source edition/member, source scope,
kind and environment. Exact target and preparation/audit digests
establish the direct handoff. If the owner corrected the candidate, the
original target, proposal and audit must all occur at one ancestor commit in
the same authenticated owner PR history, with the final original admission
packets and target verified at the admitted PR head. Missing or mismatched
history leaves the prepared entry available. The original source package
remains published under its existing path and bytes, including when its active
index entry is removed. Proof and credit projections retain their original
receipts.

Catalog may publish a reviewed correction to Chinese credit from its checked-in
`credit-corrections.json`. Each entry cites lines in the immutable manuscript
and binds the target identity, archive, source member, original proposal and
audit, and full credit before and after the replacement. The publisher applies
the replacement after validating the audited proposal and recalculates the
public package digest. Duplicate entries and mismatched evidence fail projection.

`production.json` controls prepared publication and separate CMA preparation.
The `MATHESIS_WHOLE_PAPER_AUTOMATION` workflow variable gates execution. The
scheduled caller checks existing editions and their durable reservations before
starting a new source. One live source preparation occupies the ordinary source
slot. Every fresh production proposal or audit checks that the exact archived
edition is still public in Mathesis and has current archive consent. Existing
operation recovery and cleanup use their saved identities and retain shared
capacity under the existing limits. A completed mechanical rejection or
independent revise audit may advance the original source-first correction chain
within its bounded budget.

The prepared export advances in the ordinary publisher pass after preparation
settles. A projection error leaves the last complete prepared publication in
place and reports a separate receipt. Live withdrawal or a superseding edition
removes the previous prepared rows when the publisher next refreshes. Site
readback compares exact digests for the prepared feed and source packages
separately from ordinary paper and proof readback.

To validate a complete local rehearsal and write the public-shaped files without
starting a model job, run the following command against the existing checkpoints.

```sh
scripts/catalog-control paper-pipeline prepared-stage --rehearsal \
  --workspace WORKSPACE --output NEW_OUTPUT_DIRECTORY
```

Use `paper-pipeline adopt-prepared --workspace WORKSPACE --key RUN_KEY` to
check a completed local source-first rehearsal against the current public
edition and exact provider tree. It verifies the complete correction chain,
both levels of independent source audit, exact artifacts and terminal local
operation receipts. The command reports the selected original files. With
`--apply`, the same command atomically appends those files under their existing
keys to the private production Ledger. An identical repeat is idempotent. A
competing edition reservation or any different existing byte aborts the update.
The original backend, operation identities and cleanup receipts are preserved.
The ordinary prepared publication path then revalidates the adopted records.
