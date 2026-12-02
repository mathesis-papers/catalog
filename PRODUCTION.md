# Exact-version paper materials

The ordinary hourly publisher still archives eligible public manuscripts and
refreshes the catalog. The material adapter extends that workflow after the
core publication and readback. It does not run another review, deposit a DOI,
certify a proof or award credit. The source envelope separately controls whether
the content worker may register existing shared-queue formalization requests.

A material job uses the existing `mathesis.paper-production-envelope.v1`,
Mathesis-owned production skill, template fill interface, fixed serial renderer,
EPUB checks, browser checks and product checks. Visualization is assessed;
`not_useful` with a reason is a completed assessment. Reading remains Chinese
and English, selected by the website's existing global language switch. New
presentations and speaker notes are English only (`editions=["en"]`, whose
first source is `slides.tex`). Existing checked Chinese presentations can be
reused without another generation. Reading, slides and video
have separate publication states. A missing video remains pending.

## Initial paper proof engineering

The ordinary publisher stages the fixed native proof harness for every newly
allocated paper repository, both collection and book forms. Before sealing, the
Rust adapter invokes the already built, checker-pinned `paper-init` installer:
`lean/targets.json`, the locked Mathlib environment, `lean/README.md`, proposition
and proof-submission guides, and the trusted paper proof/receipt workflows are
included in the first repository publication. The registry starts with no
targets, no primary theorem and automatic merge disabled. Actual source-bound
targets, independent review, pinned elaboration and protected owner admission
continue through their existing interfaces. No target or proof receipt is
invented by installation.

The bootstrap receipt binds the work/version, original PDF/source hashes,
checker revision and exact initial file hashes. Its files are covered by the
publisher stage seal but become paper-owned, outside periodic collection
ownership. Later target, proof and contributor-note changes therefore survive
ordinary collection refresh. If the paper ref was committed but the final
catalog mapping checkpoint failed, the same receipt and unchanged policy/profile
allow the original repository to be recovered without replacing owner work.
A different workflow, environment or bootstrap identity requires explicit owner
maintenance. If a public manuscript version or SDK pin advances before the first
mapping checkpoint is recovered, that changed bootstrap also stays held with
its original receipt; same-input recovery does not authorize a version upgrade.
A new mapping alone never authorizes installing over an existing
paper, book or independent registry.

This adds the existing SDK's two workflows only to newly allocated paper
repositories. Its normal push check exercises the pinned offline proof sandbox;
proof PRs use the trusted base workflow and fixed target. Default-branch
protection and optional merge settings remain owner controls. Existing paper
repositories, their current checks, saved-material recoveries and the two pilot
registries are not migrated by this operation. Source archive extraction and
whole-paper discovery retain their own completeness and admission gates; an
empty harness is available engineering infrastructure, not a ready research task.

## Durable ownership and credentials

`mathesis-papers/production-state` is private. It holds exact mutation intents,
original CMA operation IDs, immutable source packs, build receipts and public
readback receipts in Git transactions. It is operational state, not another
mathematical request queue. Work/version/source identity owns one model job;
a template update cannot silently start a second authoring attempt. Existing
manual cohort versions are reserved in `production.json`; a later manuscript
version becomes a new candidate in its original repository.

GitHub's organization App token is read only by the publisher. CMA receives
only public, hash-bound source inputs and immutable repository/template/skill
pins. Its separate bearer credential is stored in the Actions secret
`MATHESIS_MATERIALS_CMA_TOKEN`. The material adapter uses CMA's official
`https://cma.nyxid.ai` lifecycle API. NyxID-issued owner access tokens are accepted
by that API; its authorization still applies. The former NyxID proxy origin
remains an explicit compatibility option. That proxy currently rejects adding
an agent to an owned workspace created directly in CMA, so new internal work
pins the official endpoint in its original intent. Pre-migration intents retain
the former broker, including uncertain creates; changing a default never
replays one of those requests through another admission system. Tokens are sent only to the allowlisted CMA/NyxID
origins; credentials in URLs, alternate ports, queries and redirects are refused.
No publisher credential is copied to CMA. Rotate it before the expiry recorded
in the operator's credential receipt. Configure `CMA_COLLECTION_WORKSPACE` and
`CMA_EXTERNAL_WORKSPACE` for the two existing Mathesis workspaces. Production
enables both lanes with `execution_mode=isolated` and `authoring_concurrency=6`.
The configured capacity applies independently to each assigned workspace, using
GPT-6.2 Sol with high reasoning effort. Material authoring and source preparation
in the same workspace share that limit. A saturated external workspace does not
consume the collection workspace's slots. Original jobs with no complete,
consistent workspace binding remain counted conservatively in both pools; they
are never deleted or relabelled to free capacity. Official CMA and its legacy
proxy do not create separate pools for the same workspace. Actual sandbox memory
and provider limits may further constrain concurrency. Before a new agent is
created, both workspace records must resolve to distinct active sandboxes.
Recovery uses this same fence without
replacing the original request, workspace, operation, body or idempotency key.
Saved recovery of an existing book seeds its disposable authored copy from the
exact held original Git revision. The frozen input packet still defines the
original authoring identity; a preview generated from that packet cannot replace
the book's tracked originals or publication history. Collection-to-book recovery
continues to seed from the admitted converted preview. Dirty original checkouts
and changed source revisions remain refused before import.
Existing admitted tasks
keep their original model and operation; model changes apply to new admissions.
Host rendering and publishing remain serialized. Finished
sources waiting for the renderer are also bounded by their workspace's capacity.
The pinned renderer performs the complete source, EPUB, browser and media checks.
Publication reads back its successful receipt and exact source/site inventories;
it does not rerun container tools on the runner or overwrite the check log.
The operator assigns two fixed sandboxes: internal collected-paper materials
use `CMA_COLLECTION_WORKSPACE`; materials for external accepted papers use the separate
`CMA_EXTERNAL_WORKSPACE`. Both observed allocations have 8192 MiB memory.
Each job keeps its original context; processes inside one assigned sandbox
provide concurrency. `lanes=["collection","external"]` admits both public
collected papers and eligible accepted external papers with archive consent.
This material producer does not own external manuscript review. No route creates
a new sandbox.

Use the existing `Publish Mathesis papers` workflow with `probe_only=true` for
a read-only lane check at a selected revision. It only builds the native controls
and reads workspace/sandbox facts. It starts no agent and has no publisher token,
private-ledger access or GitHub write permission. Its separate concurrency group
keeps this check from replacing a queued publisher run.

Set `MATHESIS_MATERIALS_AUTOMATION=probe` to verify private state-repository
access and CMA credentials without calling a model. Production requires both
`production.json.enabled=true` and the variable set to `enabled`. The existing
hourly publisher observes the original operation, builds finished sources, then
publishes and checks the exact public version. Enabling does not restart a
completed authoring attempt. A failed stage keeps its source and reason for
inspection while later eligible papers can progress on subsequent runs.
This does not change open registration, author submission limits or BYOK policy.

`allow_request_registration=true` authorizes the content worker to register
deduplicated requests only in `trureturing-requests` using its existing GitHub
service access. It does not grant publisher credentials, upstream code changes,
DOI deposits, proof certification or credit. Missing service permission remains
an unresolved stage; no request URL is invented.

## Resume, validate, publish

1. Reconcile existing operations before admitting a missing public version.
   Persist the complete provider intent before its POST. Retry an uncertain
   POST with the original body and idempotency key. Terminal provider failures
   remain `needs_attention`; they do not restart authoring.
2. Retrieve the exact source pack and validate its identity/hashes. Preserve it
   in the private ledger before requesting agent deletion. The importer accepts
   book content and its mapping; frozen manuscript bytes and managed template
   files cannot be changed. Read-only template symlinks must match the baseline;
   authored content cannot introduce symlinks.
   CMA's file API reads paths relative to retained `/home`. The adapter binds
   the provider's assigned worktree path to the admitted sandbox, then reads
   `mathesis-content/<key>` inside that worktree. A changed worktree stops
   retrieval; a missing old checkpoint binding is recovered from the original
   agent without creating another job.
   The statement-comparison record is authored data alongside the book mapping.
   The host regenerates the README guide and cited-declaration index using the
   installed `docs/layer-mathesis/mathesis front` and `tbook pin --refresh` interfaces, requiring
   their bytes to match the handoff. The frozen README prefix, library repository
   and admitted library revision cannot change through this route. A worker's
   proposed declaration metadata is never copied over the independently resolved
   index.
   Agent cleanup stops the original agent and waits for its stopped state before
   deleting it. Each operation persists its own idempotency key. An uncertain
   reply reuses that key; acknowledged operations are observed without issuing
   another mutation, and the deletion receipt is retained until completion.
3. Attach immutable version history before building. New versions preserve the
   prior manuscript, DOI metadata and exposition sources in the same repository.
   Template manifests detect human edits; conflicting source changes stop for
   an explicit rebase. No whole Trureturing build is downloaded.
4. Render one paper with the pinned public toolchain image. The container gets
   no CMA or publisher token. Run the existing bilingual reading, English slide/notes,
   EPUB, browser, visualization and actual-film checks. Preserve a build failure
   without asking CMA to write the paper again.
5. Check the source inventory against the fixed build. Fence the repository
   head, reserve the authored work from collection refresh and atomically update
   its source ref. Save the exact intended Git tree before the ref update. A lost
   publication receipt is recovered by comparing that tree, including modes;
   an intervening human edit is not overwritten.
6. A later bounded reconciliation requires a successful Pages run at the checked
   source commit, then checks the exact deployed material manifest
   and actual reading/media responses. Only public readback marks those products
   published. The existing hourly catalog/material sidecar reconciliation then
   exposes them in Mathesis.

The hourly publisher concurrency group also serializes material publication.
Book publication and saved-material recovery use the same Rust deployment
planner for the exact manuscript snapshot, admitted native layer and owned
operational guides. Recovery still compares the complete planned tree and file
modes with the actual remote tree; independent source, target, proof or workflow
changes require their own integration. A parked recovery keeps its original
diagnostic and single-use authorization; deploying a planner fix does not itself
start another authoring operation or consume a new recovery authorization.
Saved-source preparation can select the publisher stage's exact clean template
after checking its seal, current controls, work/version and renderer inputs
against the admitted production template. The original Git checkout stays
pristine; import and adaptation use a disposable authored copy. An older pack
may omit files that the original publication later added. Only unchanged tracked
originals at the bound source revision are retained, with their hashes and modes
listed in the adaptation receipt as import-time provenance. Incoming changes
still pass source, template and pin checks. Stage, template and source bindings
must agree in fresh host QA, the adaptation and the publication receipt; an old
QA record cannot be relabelled for a new template. Parked job transitions remain
subject to the SDK's recovery policy.
For an original legacy `needs_attention`/`source_restore` job, the pinned native
SDK can admit one source-only recovery after the actual saved archive, raw
handoff and complete remote deployment pass preflight. The SDK preserves the
original request, model, source, failure and receipt fields; a conditional ledger
write must succeed before a ready marker exists. This route has no provider
operation. Failed preflight or a competing ledger update leaves the original job
parked and removes its disposable source copy. A consumed capability is never
granted again, including after a later host-build failure.
A resumed `sources_saved` job may recheck a fresh sealed publisher stage in the
same immutable source and environment scope. The original key, identity, archive,
source revision, native template/manifest, production template, toolchain image
and all eight renderer inputs must agree with the consumed capability. Current
controls, mapping, allow-list and the complete remote tree are checked again.
Fresh envelopes, adaptation and actual QA bind that unchanged capability by
digest; old QA cannot acquire the new stage seal. A changed source or template
scope remains held rather than consuming another capability.
Failed core public readback is retained in `paper-factory-receipts` and makes
the run fail after independent material work finishes. It does not mark a
paper published, waive a file or version check, or prevent other preserved
material jobs from being observed, rendered and published under their own gates.
Generated collection workflows use the released Pages v5 upload/deploy pair
and bind the artifact name to the run and attempt. Retrying a deployment cannot
select an older attempt's artifact or collide with another Pages workflow.
No PR validation, required check, verifier environment or upstream workflow is
changed. Its job budget permits one serial film render; a fresh organization
App token is minted after rendering because the earlier token may have expired.

Run `scripts/catalog-control hosted-materials plan --workspace /tmp/material-plan`
for an anonymous, zero-model plan. `reconcile`, `build`, `publish` and `attention`
are workflow steps. A model's `prepared` output means source prepared; it does
not assert QA, publication or formal verification. Use the saved job and source
pack to repair failures. Do not remove a checkpoint or use a fresh key to get
around a failed stage.

### Communication diagnostics and saved-build recovery

CMA display names are bounded to its 64-character/80-byte limit, with a source
key suffix. An older oversized name is corrected only after an observed 422
`invalid_request` explicitly identifies the name field, before any lifecycle
receipt exists. Preserve the rejected request and replay key, then save the
name-only correction with a new key. Timeouts and other uncertain requests
always retain their original body and key.

Provider waits retain the HTTP status and allowlisted problem code/field, never
raw provider payloads, headers or credentials. Each reconciliation reports phase
counts, waiting jobs and parked failures in its Actions log and step summary;
`needs_attention` must not be described as up to date.
Material reconciliation additionally reports each configured lane's workspace,
capacity, in-flight and buffered counts, available slots and conservative
unscoped reservations, using the same pinned Rust resource policy as admission.

The production toolchain digest must match all eight recorded template input
hashes, including `requirements.txt`. The 2026-11-21 recovery selects the already
published matching image rather than rebuilding or editing upstream. Its
`saved_build_recovery` entries bind an operator-authorized retry to one immutable
source archive and that exact image. Each recovery ID runs once. Another build
failure remains parked; it never asks CMA to regenerate completed mathematics.

Before entering that image, the publisher's Rust `hosted-materials prepare-runtime`
reuses the exact selected template's admitted native Mathesis helper. It records
the helper's source identity and executable SHA-256 against the envelope, original
source inventory and renderer digest. The existing container mounts only that
executable read-only and disables native bootstrap. Before `paper front`, the
Rust build entry checks those bindings and executes both the selected-template
and paper launchers inside the actual renderer. A missing loader or incompatible
ABI is therefore an explicit preflight failure. Both runtime receipts enter the
existing private QA evidence; host execution alone is not container validation.
No renderer input, upstream template or image is changed by this adaptation.
When saved-source import installs a native layer into an older book, the ready
boundary derives its control argv again from the restored book and selected
template before binding the runtime receipt. The original authoring identity
and source-restore marker retain their exact values.

The `2026-12-02-bala-host-native-runtime` saved-build recovery applies only to
original job `82f8e60db628e64bcf325401613d906da35ca229ae8202202eb0981776e9546b`,
its original `d001e411…` source archive and the unchanged `bfd5d789…` image.
It uses the existing one-shot `resume_build` contract after the original
source-restore capability was consumed. Previous build history, source-restore
marker and failed QA receipts remain intact; this authorizes fresh full host QA,
not another source restoration or model authoring attempt.

Host QA failures retain the exact failed command, exit code and bounded final
output in the existing job checkpoint. Publication failures name their own
stage while preserving the successful build receipt. The private ledger keeps
each diagnostic bundle under its content digest and points the job at its latest
failure; retries never overwrite previous checks or an immutable source pack.
Long builds also announce each stage's start and completion in the live workflow
log. The same checkpoint retains completed stages and the active stage, including
when a later check fails. Exact command paths remain in the private ledger.

The default-branch publisher checks out current controls when its serial job
starts, rather than the event's older queued commit. A preceding publication
can therefore reserve a completed book without making the next queued run's
controls stale. Existing optimistic remote-write fences still reject changes
that occur after that checkout. PR validation and source/template pins retain
their existing behavior.

### Late DOI discovery

`archive-discovery-index.json` extends the SDK's unchanged archive index with
published version DOIs found after a collected paper arrived. Only a unique
match for the exact title, ordered authors and affiliations, version, license,
PDF and source archive enters the candidate index. Missing or failed lookups
remain unconfirmed and never create a deposit or edit frozen delivery bytes.
Point Mathesis's existing `WISHPOOL_ARCHIVE_INDEX_URL` at
`https://raw.githubusercontent.com/mathesis-papers/catalog/main/archive-discovery-index.json`.
Mathesis independently checks the registry and both source hashes before
attaching each citation. No additional model run or operator token is needed.

Browser readiness checks have finite deadlines for navigation, font loading,
video playback, screenshots and cleanup. The existing private browser receipt
is written before each operation and on failure, so a stalled renderer retains
its precise page/action and completed checks. A 15-minute process-group bound
covers a browser that stops responding entirely; it terminates inspection children
and records the timeout without losing authored sources. Workflow-level interruption
still records the active check even if the worker could not write an exception.
These are inspection failures, not failures of the mathematical manuscript.
