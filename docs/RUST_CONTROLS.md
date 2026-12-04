# Native catalog controls

`mathesis-catalog-control` owns catalog effects. The existing pinned `mathesis-catalog` and `mathesis-proof-harness` own shared policy; the existing private `production-state` Git ledger owns durable checkpoints and original provider identity. There is no Python fallback, new queue, scheduler, database or service.

Use Rust 1.91 or newer to build the locked crate from the admitted catalog revision, then set `MATHESIS_CATALOG_CONTROL_BINARY` or use `scripts/catalog-control`. `cargo test --locked` is the native acceptance suite; it needs the two SDK binaries selected by `scripts/build-catalog.sh` for shared-policy cases. Legacy `tests/test_*.py` are retained only as historical behavior specifications against the previous Git revision; the production workflow does not import or execute them.

| Former module | Native control and owner | Actual callers |
|---|---|---|
| publish.py | `publish prepare/apply`; publisher.rs + github.rs | hourly/manual publisher |
| factory.py | `factory`; publisher.rs | prepare and operator inventory |
| collection.py | `collection prepare/legacy-projection/deployment-files`; collection.rs | publisher, content staging, generated paper Pages |
| pins.py | `pins`; cli.rs | publisher before SDK checkout |
| verify_factory.py | `verify-factory`; publisher.rs | publisher live readback |
| discover_paper_doi.py | `discover-paper-doi`; doi.rs | publisher archive discovery, source envelopes, operators |
| deploy_pages.py | `deploy-pages`; pages.rs | generated collection workflow at exact admitted catalog pin |
| check_monitor_repair.py | `check-monitor-repair`; scripts/check-monitor-repair.sh | owned display-monitor target |
| request_curation.py | `request-curation inventory/stage/check/request/priority`; curation.rs | operators, authoring instructions, curation |
| curate_targets.py | `curate-targets`; curation.rs + cli.rs | publisher canonical queue pass and operator audit seeding |
| material_policy.py | `material-policy`; common.rs | hosted + target lanes call the existing SDK material-plan interface |
| cma_content.py | `cma-content export/import/bootstrap`; provider.rs | hosted reconciliation and NEW embedded CMA bootstrap |
| hosted_materials.py | `hosted-materials plan/probe/reconcile/build/publish/attention/evidence`; hosted.rs + material_evidence.rs | publisher, pinned rendering container, operators |
| plan_content.py | `plan-content`; content.rs | fixed build + local operator |
| serial_content.py | `serial-content prepare/run/video/status/check/preview`; content.rs | existing serial local/CMA source envelope and fixed QA |
| produce_video.py | `produce-video` / `serial-content video`; content.rs | missing-film-only source task |
| promote_content.py | `promote-content`; content.rs | local checked collection/book migration |
| paper_products.py | `paper-products <repository> <evidence-output>`; products.rs | fixed pinned-container QA |
| Source-first paper discovery | `paper-pipeline resources --whole-paper`, `plan/run --input`, `reconcile --source-first --stage`, `resume/status --key`; paper_pipeline/whole.rs + whole_paper.rs | existing hourly/manual publisher after sealed staging; explicit Rust CLI/API callers |

The ordinary publisher runs `paper-pipeline reconcile --source-first` against its
sealed stage. Production enables `whole_paper.new_admissions`; actual effects also
require `MATHESIS_WHOLE_PAPER_AUTOMATION=enabled` and the non-dry-run `--apply`
gate. Reconciliation recovers original jobs first, retains an existing edition's
reservation, and selects at most one new source while the source slot is free.
Every new paid operation still requires the current public edition, archive
consent and the shared atomic workspace-capacity gate. An unresolved original
provider intent retains its reservation and can leave a selected source waiting.

Fresh material jobs use the current production skill and do not authorize new
Trureturing Requests issues. They retain source-bound statement comparisons and
useful gaps in the existing result report; the independent source-first paper
pipeline prepares propositions from the exact manuscript. Existing canonical
request links remain readable. Saved material jobs retain their original request
authority, exact skill hash/bytes and serialized provider request; current
configuration does not rewrite those identities. Ordinary attributed prose or
unbadged `.remark` blocks support new material without inventing a request or
claiming a written-proof badge.

This entry reuses the existing local-Codex/CMA lifecycle, native source validators,
private Ledger and original operation recovery. It retains full source/plan/raw
discovery/audit/handoff and serial candidate links. Prepared propositions enter
the ordinary publisher's exact-source feed and public readback; source preparation
does not establish a verifier-passed proof or earned contribution credit. The
separate owner-registry path retains protected maintenance, pinned elaboration
and its existing publication/readback gates. See
[PAPER_PIPELINE.md](PAPER_PIPELINE.md) for commands, exact wait/repair boundaries
and caller-owned native/real-provider validation. Material/legacy ownership and
saved handles remain unchanged. Enabled scheduling does not establish that all
papers have completed preparation or that a fresh provider operation has run.

Private native source-anchor failures report one bounded batch after checking
the existing 64-entry/1,024-clause inventory limits. At most 16 details identify
the entry/clause, escaped source-path prefix, zero-based occurrence and quote
SHA-256; the total and omitted counts include every invalid anchor. Quote bytes
are never printed and exact UTF-8/occurrence matching is unchanged. Saved
mechanical rejections remain immutable: revision selection checks their exact
current or historical first-error text against the same retained proposal.

`paper-pipeline owner-stage` is the explicit native bridge from an independently
audited source-first preparation into owner maintenance. It reads the complete
retained source/operation history and actual terminal receipts, checks the current
eligible publication and clean Git checkout, and delegates installation and source
policy to the pinned owning `paper-init` and `paper-validate` interfaces. It stages
a deterministic no-clobber patch, preserving the original finalized proposal and
raw audit. Original jobs and owner files are read only. A numbered PR creates a
review candidate, while actual pinned elaboration and owner admission remain the
existing authority. No provider, proof, credit or upstream change is introduced.

The explicit engineering entry also enrolls existing pure paper collections
without converting them into books. New V3 records bind the exact collection
ownership marker, original manuscript/PDF and unchanged Pages workflow. They
preserve the complete original Git tree, install only the owning SDK's ten-file
empty proof environment, and require a real owner merge and real native CI on
that merge before proof policies. Existing V2 book enrollments keep all their
original host-CI requirements. Partial hosts, proof-file collisions, uncertain
original writes and conflicting owner settings remain holds. This changes no
template or shared workflow, starts no model and grants no proof credit.

Published material compares its checked template to the current authenticated
factory stage, including exact controls, clean template and unchanged renderer
inputs; a distinct production bootstrap pin alone does not schedule a render.
The two known December 3 false-requeue records have a finite metadata repair:
their exact source-recovery marker and final publication-history snapshot must
match, then immutable Git evidence and live Pages/products are checked before a
single checkpoint CAS restores the original intent. Original dates, errors,
history, receipts, source/provider identities and credit stay unchanged. The
consumed source-revision guard remains strict; this repair grants no render,
provider operation or new publication.

The external boundaries are Git and GitHub/Pages REST, CMA's documented HTTP/file interfaces, the template's native `docs/layer-mathesis/mathesis --root ROOT ...`, `tbook` and its container prepare/film engine, Java EPUBCheck, Poppler, ffmpeg/ffprobe and the existing Node/Playwright browser inspector. The publisher workflow explicitly invokes `/opt/tbook/container/prepare.py`, owned by the supplied external book engine; its `tbook` calls also execute that existing tool's Python implementation. Mathesis orchestration, registration selection, migration policy and publication controls remain Rust. No legacy Mathesis Python module or generated Python bootstrap executes on a new operation.

The ordinary publisher's metadata-only ownership preview, hook recognition,
template update and `tbook requests --json` inventory run through the private Rust
`metadata_process` boundary. Each has a conservative 180-second deadline, at most
8 MiB of captured stdout and 256 KiB of stderr. Both pipes are drained without
blocking; the deadline also covers descendants retaining a pipe after the parent
exits. Completion or failure terminates the process group and reaps the direct
child, allowing at most five seconds for cleanup. Timeout or excess output fails
the existing per-repository preflight before its metadata, Pages or Git writes;
the ordinary apply report retains earlier repository receipts. Successful output
bytes, arguments, working directory and environment retain their existing meaning.
Runtime resolution and compilation, rendering, video, models and Lean keep their
own existing execution boundaries and do not use this metadata deadline.
Exit observation uses `waitid(WNOWAIT)` so the leader retains its PID until the
group has been signalled; no group signal follows a reap. On Darwin, `EPERM` from
a zombie-only group is accepted only when an untruncated native group listing
contains exactly that unreaped, exited leader. Other members or uncertain group
evidence retain the cleanup failure.
If pipe closure races the leader's exit, bounded WNOWAIT observation first lets
that terminal state settle before checking the same complete group evidence.
The observation and final reap share the existing five-second cleanup budget;
the leader stays unreaped throughout the proof, and other group errors remain
failures. A verified cleanup preserves the original timeout or output-cap error.

The pinned template's `requirements.txt` supplies `epubcheck==5.3.0`. Its wheel exposes `epubcheck = epubcheck.cli:main`; the image prepends `/opt/tbook/venv/bin` to `PATH` and smoke-tests `epubcheck <EPUB>`. Native validation uses this installed external command when no explicit `EPUBCHECK_JAR` or existing cached JAR is supplied. The package owns locating its bundled `epubcheck/epubcheck.jar` and `lib/` dependencies; Rust owns the configured edition loop and requires each validator process to exit successfully. An invalid override, missing executable, package/Java error or validator rejection fails the build. Neither optional upstream validation nor a missing tool counts as a successful native check.

Material build, checked publication and attention capture the current checkpoint,
`qa/browser.json`, `qa/pdfs.json`, `qa/videos.json`, and source/site SHA-256
inventories through Rust. The existing private ledger's `latest_checks` points
to immutable JSON/log bytes and a `mathesis.material-qa-receipt.v1` receipt.
Historical `build_receipt`, product/publication/credit fields and the original
provider operation/archive retain their identities. `qa-receipt/` beside the run
contains the same JSON plus only referenced slide/film contact sheets, addressed
by SHA-256; pictures never enter the Git ledger or paper repository. The existing
default-branch hourly/manual publisher uploads this bounded directory in
`paper-factory-receipts`, including on failure. Other workflows are unaffected.
Container capture reads the image pin from the existing `MATERIAL_CONTROLS`
publisher mount, since that caller runs from the paper repository; standalone
operators can select their admitted controls with `--root`.

Each JSON file is retained whole up to 8 MiB; missing, invalid, unreadable or
oversized evidence remains explicit and makes required evidence partial. Only
the operator log is tailed (2 MiB), with original length and truncation recorded.
Contact sheets are limited to 64 files, 8 MiB each and 64 MiB total; omitted or
unsafe references remain explicit. Native product reports start partial and
advance as inspection completes; each slide sheet records its product and page
numbers. A new build clears generated current reports/inventories so an
interrupted retry cannot certify itself with an earlier build's reports.

Automated build success leaves visual review pending. After actually inspecting
the products/contact sheets, the caller can save `qa/visual-review.json` beside
the reports, then run `scripts/catalog-control hosted-materials evidence
--workspace WORKSPACE --run RUN` against that same retained run. This local
command reuses `checked_run`, exports the receipt and does not render, author or
write GitHub/provider state. The existing publish/attention caller retains the
submitted report in `latest_checks`; no visual-approval service or publication
gate is added. The review uses schema `mathesis.material-visual-review.v1`, the
receipt's exact `binding_sha256`, a nonempty `reviewer`, RFC3339 `reviewed_at`,
`notes`, and status `accepted` or `changes_required`. Its `products` object must
cover every `binding.product_sha256` path with the exact `sha256`, a status and
nonempty inspection notes; `accepted` requires every product accepted. Its
`contact_sha256` object maps every `binding.contact_sheets` name to that sheet's
SHA-256. A changed source/site inventory, product, sheet, run, image pin or
operation binding invalidates the review. An incomplete/unrevalidated capture
retains the submitted data as unverified, never as visual acceptance.

After runner teardown, inspect the downloaded artifact and submit the same
review through `hosted-materials evidence --workspace WORKSPACE --key JOB_KEY
--record RECORD_DIGEST --visual-review REVIEW.json`. `RECORD_DIGEST` is the
`records/<digest>/` selector in the exported `latest.json` (choose the complete,
passed build record if a later attention record is unrevalidated). This mode
uses the existing publisher credential and private ledger. It loads only known
report names under that original job/record, checks every byte hash and the
record inventory and requires its binding to match the current `latest_checks`,
then saves the supplied review plus those same reports in
`latest_checks`. It preserves the original receipt and all publication/credit
fields. It reads no paper filesystem, does not change publication phase, and
cannot mark a partial or unrevalidated build accepted. The retained artifact
remains the contact-sheet byte store; its hashes are bound by the receipt.

## Shared interfaces and source pins

The catalog uses the existing versioned JSON CLI protocols:

- `mathesis-catalog material-plan`: `mathesis.material-policy.v1`, actions `admission`, `adapt_template`, `resume_build`.
- `mathesis-proof-harness preparation-check`: `mathesis.preparation-check.v1`, actions `source-bindings`, `request`, `reading`, `validate`, `priority`. The priority action receives `registry`, optional source-binding `evidence`, and `priority`.
- `mathesis-catalog snapshot/fetch/render/check` retains its existing arguments. `check` validates formalization output through the SDK's native checker. Staging rejects any generated `.py` file, so the old SDK pin cannot silently keep Python production controls active.
- `docs/layer-mathesis/mathesis --root ROOT fill/check/front` is the I3 native template interface. `MATHESIS_LAYER_CONTROL` can read legacy layer assets through the admitted native adapter. Saved material sources automatically stage the exact `production.json.template_commit` during ordinary reconcile, including first-publication recovery after the existing SDK `resume_build` gate. The saved provider identity retains its original template pin. Imports retain the admitted template's managed files, apply saved content and independently approved pin repairs, and invoke that template's native `migrate --version 0.8.0` hook migration. Original and operator-validated archives remain immutable. A surviving Python site hook is refused before rendering; no legacy Mathesis Python executes as a fallback.

An original published book may already contain the native hook while its exact
saved pack still contains an admitted legacy hook. Source recovery retains the
published `site.toml` only when its bytes and regular-file mode still match the
authenticated original tree, the site is not frozen, and the template adaptation
is approved. Before any source writes, the admitted native runtime migrates only
the saved site in a disposable directory: version 0.3.1 must reproduce the entire
published file byte for byte, and version 0.8.0 must retain it. The runtime owns
legacy-hook recognition; no saved hook or launcher executes. Other site fields,
custom commands, modes and frozen inputs retain their ordinary fences, including
for operator-approved packs. Repository URL relocation remains a separate exact
`stage_book_rebase` check. This preview creates no job transition, QA, publication
or credit receipt. The four public configuration fixtures and opt-in
`provider::source_recovery_tests::actual_admitted_native_saved_site_restore_preserves_original_and_refuses_other_changes`
exercise the actual admitted runtime with `MATHESIS_NATIVE_TEMPLATE`, its matching
`MATHESIS_LAYER_BIN`, and `MATHESIS_LAYER_NO_BUILD=1`; full factory QA still follows.

First-publication collection conversion has no prior published `site.toml`. Its
separate existing preparation owns the site creation. The published-book hook
comparison applies only when the recovery context contains original book files.
For an approved collection template adaptation, the existing native README
generator may add its exact 0.8.1 proof-contribution guide line to the previous
saved README. The entire remainder and frozen front must match, and lock
regeneration retains its exact comparison. The opt-in
`actual_collection_first_publication_saved_site_restore` reads the original
Velez and Spin-one saved inputs and archives and runs the admitted native
preparation and source import in disposable local storage.

Collection restore uses the existing validated collection migration and remote
publication control rebase. When they pass, it records the checked remote Git
revision and tree and the actual retained-originals digest for the existing
one-time SDK source-restore admission. A renamed collection can additionally
replay the ordinary checked collection projection against its saved source and
complete current Git tree. The original scientific record, node identities,
proof metadata, artifact bytes, version history and Git modes are fenced.
The reviewed same-provider rename anchor must descend from the saved source,
precede the current collection, and match the current SDK metadata except the
admitted repository alias. Legacy schema defaults and absent DOI enrichment
are checked against that immutable anchor. DOI enrichment uses the existing
registry and binary verifier. The current SDK's frozen record and native guide
are installed before host QA, and the existing request parser and canonical
issue evidence preserve the original registration address.

The ordinary publication-snapshot owner materializes the anchor's exact three
files under `versions/vN/publication/` when converting the collection to a book.
This is the first archive at that address, with the anchor revision and file
hashes recorded in the adaptation receipt. Its original history source commit
and every earlier version remain intact. The native history interface can then
resolve the original request registration and current public routing. The
unchanged SDK consumes the exact original saved handoff and the checked current
tree. The publication path replays both the collection and archive guards
against the fresh remote ref and checked authored source. Full native host QA
and the existing publication/readback fences still apply.

The cumulative publication intent retains its original source revision until the
exact intended book commit has been observed. It binds the checked write-base
revision/tree, rebase paths, source tree, manifest and original build receipt.
On failure before the paper write, retries authenticate the same base and
reconstruct the same intended source and manifest. Any change holds the intent.
The catalog book reservation follows the exact paper commit, whose existing
book/history ownership already fences the ordinary collection publisher.
A failure during reservation or ledger acknowledgement retains the intent for
another exact observation. Publication errors preserve the original recovery
capability and do not require another host-build grant.

Material reconciliation and checked-material publication use the `material`
Core App profile. Initial issuance and Rust renewal grant `contents: write`
on `mathesis-catalog` (1455219990) and `mathesis-production-state` (1464303124).
Archives, whole-paper work and Lean4Human delivery use the state-only renewal
profile. The material failure callback receives the App signing inputs and
mints a state-only token without inheriting the material caller's bearer token.
If the catalog reservation
response is lost, reconciliation reads the exact intended paper tree and
current `book_works` membership before deciding whether a reservation write
is required. It then acknowledges the original publication intent.

Set `MATHESIS_COLLECTION_CUMULATIVE_TEST=1` with the existing real collection
source-restore opt-in, pinned SDK binary and the renderer's pinned Pandoc to
exercise both immutable public collection histories, current DOI and citation,
native complete checks, original SDK source-restore transition and future
ordinary publication-snapshot/navigation compatibility. The opt-in reconstructs
the two selected public SDK projections from their published files, and uses
live public collection detail and artifact verification.

A saved build recovery may additionally require `required_checkpoint` in the
Catalog control. Its exact compact JSON digests bind the historical paper-check
failure and previously admitted source restoration, and its production template
pin must match that receipt. Admission requires the current work version and a
checked factory stage. The consumer verifies the original key, identity,
archive and toolchain against the receipt before passing the existing three-field
recovery to the SDK's one-use `resume_build` transition. The original receipt
and complete build history remain in the aggregate. Source restoration, exact
Git-tree checks, fresh host QA and public readback still follow. The Copeland
grant binds the original paper-check failure at `f7e894f` and its source restore;
the current protected tree at `da8ef44` is reproduced by the existing native
publication replay with reviewed repository routing. The two opt-in tests
`actual_copeland_cumulative_restore` and `actual_copeland_host_recovery_policy`
use the public original/updated Git objects, admitted a794 runtime and read-only
canonical issue facts, or the original private ledger checkpoint and admitted
SDK decision, respectively. Neither starts a model or publishes source.

The current template selections are separate caller contracts:

| Manifest | Selected template | Consumer |
|---|---|---|
| `publisher.json.template_commit` | `a794a7c2bb9f4d45163a5a4ec7cde4d24cfafed9` | `publisher::prepare` checks out this admitted paper-contribution/guidance template (layer 0.8.2) for ordinary apply |
| `production.json.template_commit` | `5cdf555de3c77d55930693454002e3c42b0b3e77` | Hosted material preparation and saved-source adaptation |

The latter is also the historical combined registration/routing and Div-boundary
repair baseline used by the exact replays below. It is not the current ordinary
publisher pin or a pending admission prerequisite for that publisher.
`hosted::reconcile` reads `production.json` for new preparation and
saved-source recovery after SDK policy approval; published current-version
jobs enter through `adapt_template`. `hosted::prepare` selects the current pin
for `sources_saved`, and `restore_sources` records adaptation separately from
the immutable saved identity. Provider observation/bootstrap retains the
original request's template and serialized body until sources are saved.
Publication-pending readback retains its exact existing receipt. A manifest pin
does not rewrite ledger jobs, recovery approvals, provider profiles or source
archives. See [the publisher contract](PUBLISHER.md) for the external parser and
host dependency boundary, and [paper-owned targets](PAPER_TARGETS.md) for the
separate source/admission/proof-evidence contract. A template pin or guide update
alone establishes neither target readiness nor completion of paper content.

For a checked saved-source adaptation, the completed publication's
`last_published_template` comes from
`build_receipt.source_template_adaptation.template_commit`. The immutable
`identity.template_commit` records authoring, while `template_adaptation`
records the SDK's older migration plan; neither can override that execution
receipt. Readback requires the original job/archive binding, successful
checkpoint and checked source digest, exact expected manifest, successful
Pages run and every existing product check. It reads the immutable
`published_commit`, compares its complete tree (path SHAs and modes) with the
saved publication intent, and hashes that tree's template manifest against the
build's adaptation receipt. An ordinary publisher advance to the default branch
does not invalidate this historical receipt. The adaptation's import-time source
inventory can differ from the checked inventory after rendering measures
narration or updates generated sources; the checkpoint binds the latter.

Normal reconcile verifies a stale published stamp through this same readback
before calling SDK `adapt_template`. Correction changes only the stamp through
the existing optimistic ledger save, preserving `published_at`, history,
receipts, products and original operation/source/credit data. Failed or pending
verification defers adaptation. A matching stamp requires no repeated public
read or metadata save; the original SDK still owns same-pin no-op and future-pin
adaptation. Top-level restored inputs and `latest_checks` cannot certify a
published template. Receipts without saved-source adaptation retain the legacy
pending-publication fallback to the planned/authoring pin; they cannot authorize
a correction of an already-published stamp.

`hosted::publication_template_tests` replays the supplied original/planned/
executed pins and archive/key with the exact 5cdf template manifest. Its Pages
completion and product responses are explicitly synthetic fixtures that run
the production readback, including negative cases. The
`sdk_reconcile_after_publisher_advance_acknowledges_repairs_and_adapts_once` test
also needs the existing admitted SDK helper supplied by ordinary CI; it runs
normal reconcile after a publisher advance with a provider that rejects every
call. It checks pending acknowledgement, stale-stamp repair, repeated same-pin
no-ops and exactly one real SDK future-pin transition before the existing
source-restore guard. These local fixtures do not establish live publisher
completion or replace real consumer verification.

Prepared content envelopes include `paper_control`, the native control argv for their selected paper and assets. When a saved book lacks native controls, preparation, the author process and host validation reuse the run's pinned template through the existing `--layer-assets` adapter. The prompt supplies that argv for subsequent worker commands; new source bootstraps also export `MATHESIS_LAYER_CONTROL` for the pinned template. This does not rewrite legacy content or change the production identity. Saved provider requests retain their original serialized bytes and operation keys.

### Existing published books: ordinary native cutover

`publisher::apply` also adapts an existing book's installed Mathesis layer during ordinary manuscript publication. Previously this branch only added `versions/vN/publication/`; the existing Pages workflow still called `tbook build`, whose configured `site.post_build` ran the old Mathesis Python site/history policy. Saved-source restoration already handled its separate source-import path and retains that implementation.

The 2026-11-30 public GET inventory covered all 63 unique configured `book_works` and their current repository mappings, among 253 mappings in total. Each configured repository was checked for layer configuration/hook, book/collection ownership, active site configuration and Pages workflow. This is a bounded observation of public `main`, not an atomic GitHub snapshot:

| Observed class | Count | Actual caller and adaptation |
|---|---:|---|
| Installed authored book, Mathesis 0.7.4 | 41 | Pages `tbook build` → `site.post_build`; ordinary apply installs admitted owned files and native hook |
| Installed authored book, Mathesis 0.7.3 | 3 | Same caller; actual aks and hexagon source replays exercise the migration |
| Installed authored book, Mathesis 0.5.0 | 1 | Chen–Chen; existing v0.6.0 and v0.8.0 migration bridges run native policy |
| Pending collection/book, no installed Mathesis layer/site/book mapping | 18 | Existing collection ownership and Pages `deploy-pages`; no Mathesis hook to migrate; actual Okada replay retains the current-publication contract |

All 45 installed books' actual `site.post_build` arrays equalled their published `site-hook.json` and one of the admitted template's exact legacy hooks. Their parsed layer configurations matched the admitted configuration apart from version. All 45 Pages workflows used the existing tbook build interface; all 18 collections used the existing native Pages interface. The runner-owned `caller-inventory.json` retains URLs, response statuses, source digests and bodies for those 378 GETs. Configuration alone does not establish whether a repository has already become a book: apply also recognizes `.mathesis/book.json` plus `.mathesis/collection-history.json` in collection-classified mappings. These and aliased books enter the same existing-paper `!is_collection` branch. New books still use native template fill; true collection publication retains its existing path.

`book_runtime::plan` makes a disposable projection of the layer-owned machinery, ownership metadata and native migration inputs. It invokes **the pinned template's** external `tbook template update --layer mathesis --source TEMPLATE --to COMMIT --dry-run`, its native exact-hook recognizer, then the same updater without `--dry-run`. It never runs a legacy book's owned Python policy or its local launcher. The updater owns three-way conflict decisions and the five released `migrate(root)` Python ABI bridges; those bridges delegate all migration policy/effects to Rust. External tbook remains Python. Describing this boundary as zero Python execution would be inaccurate.

One `publisher::apply` invocation shares a `book_runtime::Runtime` across its book plans. On first use, the admitted launcher resolves/builds its exact `runtime-identity`; the planner then validates the selected executable again through that launcher's existing `MATHESIS_LAYER_BIN` interface. An existing nonempty user-provided `MATHESIS_LAYER_BIN` takes precedence and must pass the same source check. Without one, the executable comes from the pinned launcher's existing `.cache/mathesis-layer/<source-identity>/target/release/mathesis-layer` location, after the launcher has successfully resolved it. This adds no persistent runtime registry. A different template path/revision cannot reuse the invocation's selection.

Both updater calls and the exact-hook recognizer receive that executable with `MATHESIS_LAYER_NO_BUILD=1`. The migration ABI inherits these variables, so each temporary fetched template checks its source identity and reuses the executable instead of compiling identical Rust again. Every book still gets fresh ownership/configuration/file/mode/customization checks and a fresh projection. Same-version retries also run the hook recognizer with the selected runtime; a new apply invocation resolves its runtime once again, using the launcher's existing valid cache or the supplied binary.

The result must exactly match the admitted Mathesis manifest, including executable modes; all retired manifest paths must disappear. Unknown layer files, conflicting managed-file edits/deletions, customized layer claims/configuration comments, orphan hooks and custom workflows calling retired scripts require the correct owner's repair. Custom `site.post_build` is rejected by the template's existing recognizer, without relabeling or discarding it. A collection's unrelated custom hook is preserved. The planner performs only reads and disposable local work. Failures precede metadata/Pages changes for that book; successful additions/deletions share the existing optimistic Git transaction with its manuscript snapshot. A retry retains installed native files and original history.

Only owned layer files/metadata, `site.toml`, and the generated README suffix can change. The README's frozen catalog prefix is compared byte-for-byte. The existing v0.6.0 migration may also create its empty `books/<selected>/films/.gitkeep`; it cannot replace an existing marker or authored file. Paper/source/proof/pin/credit/provider data and historical version bytes are excluded from the migration transaction. The admitted template launcher checks Rust `runtime-identity` against its installed sources; no Mathesis Python fallback is installed.

The following opt-in commands retain their original repair pins and captured inputs; they do not select the current publisher template. Repeat the real-input tests with `MATHESIS_NATIVE_TEMPLATE` set to template commit `d4dbffed13e867a6e67e938689ee159f477b47c8`, `MATHESIS_LAYER_BIN` set to its matching native binary, and `MATHESIS_LAYER_NO_BUILD=1`. Set `MATHESIS_CURRENT_PUBLICATION_INPUTS` to the existing aks/hexagon/Okada captured inputs (including admitted SDK output), then run `cargo test --locked --test native_flows actual_three_current -- --ignored --nocapture --test-threads=1`. It exercises production apply/factory/readback, native operator history, the actual captured external `tbook.site.post_build` function, same-version native retries, runtime identity refusal and custom ownership failures. Renderer manifests/landing HTML are bounded fixtures; no media rebuild or deployment is claimed. The v3/v5/v3 current manuscripts remain separate from original v2 materials, and missing/wrong/stale readback still fails.

For the cold-build reuse check, unset `MATHESIS_LAYER_BIN` and `MATHESIS_LAYER_NO_BUILD` and run `cargo test --locked --test native_flows actual_native_runtime_reused_across_consumers_and_retry -- --ignored --nocapture --test-threads=1` with those same template/input variables. It clones the admitted template into disposable storage, plans/installs both captured aks and hexagon consumers through the production planner and external migration ABI, then repeats with a new invocation-scoped runtime selection. It verifies exact installed files/modes, retained original bytes and a stable retry, and prints the source identity/executable digest. Observe Cargo/Rust compiler invocations when measuring build counts; elapsed local replay time does not establish future production latency. Ordinary `cargo test --locked` also runs a deterministic boundary regression using the byte-identical pinned launcher fixture and a counting compiler stand-in: one build/resolution shared across fresh consumers and retries, valid supplied/cache reuse, wrong/stale/missing supplied binaries, source changes and a changed template revision.

For the observed 0.5.0 class, set `MATHESIS_V050_BOOK` to the Chen–Chen source tree at `eb60a9fadf7b683db08319f342748b1693994c05` and run `cargo test --locked --test native_flows actual_v050 -- --ignored --nocapture --test-threads=1`. The captured codeload archive SHA-256 was `a918e683fa163403721f037f26be1b6736e06567dce08fa4306689461afc7b7b`. This exercises the real updater/migrations and verifies preservation and native retry. Ordinary hermetic tests also cover orphan ownership, unrelated custom collection hooks, configured-book mapping completeness and existing publication/history negatives.

That repair changed no shared workflow, runner, permission, required check, source pin or provider identity. At its handoff, remote CI, three-seat review, commit/PR/merge and live cutover remained caller-owned; publisher run `46329177262` was left on immutable `0064e461fc1dd2d8e9e9624d6e25d4c39d3eb8d2`. The public hook inventory records the gap at that observation time; the local staged migration alone does not establish a completed live deployment or describe later runs.

The shared HTTP transport sends `application/vnd.github+json` on GitHub API calls and `application/json` on public and CMA reads. This permits DataCite and Zenodo DOI discovery while retaining per-request credentials, redirect refusal and response bounds. DOI confirmation still requires the exact manuscript version, metadata, and both frozen artifact hashes. The bounded native transport regression covers the GitHub/public/CMA media types, credential isolation on a reused client and oversized public responses.

`publisher.json` and `production.json` pins remain caller-owned, with the current template selections listed above. The I1/I3 rollout required dependency-order admission and clean remote catalog CI; that historical sequence is not a pending cutover or a request to align the two manifests. `build.rs` records the actual catalog Git revision. New collection locks select that revision; each generated paper workflow checks out and builds the minimal Pages client from its exact lock before invoking `deploy-pages`, never mutable catalog `main`. Explicit distribution builds may provide `MATHESIS_CATALOG_CONTROL_REVISION` with the admitted revision. Never supply an unrelated revision or build release binaries from uncommitted changes.

For an existing collection, Rust may retain the complete original lock bytes when its pinned catalog revision has exactly the same non-generated inputs as the compiled publisher revision. It authenticates immutable commit/tree identities, explicit non-truncation, every recursive subtree's Git hash, and every non-tree path/type/mode/blob SHA. Only the existing `catalog_managed` outputs are excluded; configuration, contracts, resources, scripts and tests remain conservative inputs. One apply retains one compiled identity and at most three old identities. A malformed or nonregular old lock uses the staged current pin. Missing, uncertain or malformed Git evidence fails the read-only per-repository preflight before metadata, Pages or Git writes. Actual source/control changes select the new pin. A saved sealed stage whose target differs from the executing binary keeps its original behavior without this optimization.

The authenticated retention helper also supplies the expected controls in saved collection source restoration. Mathematical source, frozen metadata, target and receipt guards remain exact. Offline `SavedBook` replay and book deployment planning acquire no new network dependency. New sealed `plan.json` records `publisher_revision` separately; readers still accept older plans without it, and actual HEAD provenance in material QA is unchanged. Retaining an equivalent Pages client never rewrites a provider identity, source digest, checkpoint or proof receipt.

The regression was observed in two ordinary publications: McCormack commits [`955a62d`](https://github.com/mathesis-papers/mccormack-zelinsky-2023-question-38/commit/955a62d043f462023d4898518220525c46d16cc2) and [`0284e36`](https://github.com/mathesis-papers/mccormack-zelinsky-2023-question-38/commit/0284e3635794b7edfe85c1f8a23854e97e984c34) changed only that lock and its ownership hashes, triggering successful Pages runs despite identical catalog Rust/control Git objects. Ordinary tests exercise two data-only generations through the real no-op `Api::sync`, independent native Git tree construction, code/control/mode changes, incomplete/forged evidence and strict source restoration. A read-only live replay is `cargo test --locked --lib actual_historical_catalog_git_objects -- --ignored --test-threads=1`, using the existing authenticated `gh` CLI; it invokes no models, Lean, publication or workflow mutation.

`target-priorities.json` is a protected editorial sidecar. The SDK validates its target ID, exact accepted target digest and canonical source digest, bilingual explanation, dependency graph and prerequisites. Catalog preflight validates it when present; it never adds fields to accepted target records or derives readiness from priority. I5/I4 own staging/admitting the reviewed cohort sidecar and projecting its ready ordering to the public consumer.

## CMA authentication and origin configuration

The hourly/manual publisher passes the existing `MATHESIS_MATERIALS_CMA_TOKEN` secret as `CMA_TOKEN` to queue curation, material probing and material reconciliation. Each of those three callers now also passes the repository variable `MATHESIS_MATERIALS_CMA_ORIGIN` as `CMA_ORIGIN`, defaulting to `https://cma.nyxid.ai` when the variable is absent. Operator commands use the same `CMA_TOKEN` and optional `CMA_ORIGIN` environment interface. The only public origins accepted are the direct CMA origin and the existing NyxID service proxy `https://api.nyxid.ai/api/v1/proxy/s/cma`; existing HTTP loopback support remains available for native transport tests. Invalid configuration fails before provider dispatch. A successful `hosted-materials probe` returns `setup_ready` and its selected `cma_origin` after checking the configured workspace and sandbox, without creating an agent. The probe requires no publisher credential or private-ledger access; a bounded subprocess integration test exercises the actual native command with only synthetic CMA credentials against a local HTTP fixture, including success and `401`.

Direct CMA already has a durable Agent Key authentication contract in [CMA's verifier at revision 14be8e24](https://github.com/ChronoAIProject/cma/blob/14be8e24191ff70c360e101e358b4e8ab1f36aaf/api/crates/cma-am-auth/src/auth/agent_keys.rs). It recognizes NyxID keys, performs confidential-client introspection with CMA's configured service ID, and requires active evidence with the matching service audience, `token_type=api_key`, `proxy` scope and valid expiry (or provider-verified nonexpiry). [NyxID's corresponding introspection contract at revision 2299fd7b](https://github.com/ChronoAIProject/NyxID/blob/2299fd7b253b621d8059d4ba3912dfb152bad37d/backend/src/services/agent_key_introspection.rs) additionally requires a registered resource-server client, an eligible service, an ordinary General key, a current permitted owner-bound connection and compatible approval policy. Active key metadata alone does not prove these conditions. Source support does not prove that this exact revision or configuration is deployed.

Prefer keeping the direct origin when the existing production key satisfies that contract. An interactive user JWT is not a replacement automation credential. If root instead verifies the existing production key through the proxy, root can set `MATHESIS_MATERIALS_CMA_ORIGIN` to the existing proxy URL; Mathesis sends only that NyxID bearer credential and leaves downstream authentication to NyxID. [CMA's signed-proxy contract](https://github.com/ChronoAIProject/cma/blob/14be8e24191ff70c360e101e358b4e8ab1f36aaf/api/crates/cma-am-auth/src/auth/nyxid_proxy.rs) preserves that admission separately. This consumer setting does not configure CMA or NyxID, rotate a key, introduce token refresh custody, or infer a credential type from its bytes.

The original production-secret probe `46314184797` returned direct-CMA HTTP `401` with code `not_authenticated`. The actual Actions credential was subsequently checked on both transports: `47210566182` returned proxy `setup_ready` for both original Workspaces and distinct active Sandboxes; `47214174736` returned direct-CMA HTTP `401 / not_authenticated` with request ID `08dee691-2d60-4787-9b0b-0b96d5197cff`. Both were read-only probes. The repository origin variable was restored to the original proxy after that direct check. These observations establish current proxy reads, not Agent-creation admission or direct credential compatibility. The direct-origin default also exists in the pre-Rust `a29b52c^:scripts/cma_content.py`; this incident is not established as a Rust regression.

The original Agent-creation requests still retain HTTP `404 / not_found / 1003` without saved lifecycle identities. Their outcomes require the provider's original dispatch/recovery evidence; inventory absence and successful GET probes do not authorize another creation or reservation release. The HTTP diagnostic retains one additional fixed `reported_reason` only for the exact NyxID `404 / not_found / 1003` message `Sandbox was not created through NyxID`, as defined by `assistant_cma_sandbox_service::missing_creation` at `dc8a4492`. Other messages, prefixes, identifiers and private response fields remain excluded. This reports the received refusal category; it does not identify the caller, establish historical non-creation, change typed error/retry behavior, or reroute an original operation. Direct authentication still requires the credential/service owner's effective grant and serving introspection evidence before any rotation or configuration change.

Origin selection applies only to probes and newly admitted material, proposal and independent-audit operations. Their origin is saved before the first provider call. Existing jobs replay their stored `cma_origin`; an omitted legacy origin remains the original proxy. Changing the configured origin never rewrites or reroutes those jobs, including an uncertain create, and `401` never triggers automatic fallback. Saved direct-origin work still requires working direct authentication. Original request bytes, operation keys, idempotency keys and provider receipts must remain intact because the direct and proxy paths can carry different admission identities. Native regressions cover both new operation kinds, unchanged identity across origin selection, original-origin replay after uncertain responses, credential confinement and bounded private-body-free `401` handling.

This change affects only the three existing publisher CMA callers and native operator commands. The publisher's schedule, permissions, concurrency, runner, publication/proof gates and secret names retain their existing values. Required PR validation remains the existing `native-controls.yml` job.

## Recovery and original identity

All ledger values retain unknown JSON fields. Serial operation identity retains Python's historical UTF-8 sorted JSON with default spaces; compact content keys and pretty preparation hashes retain their distinct conventions. Existing `request`, `idempotency_key`, lifecycle/agent IDs, source packs, receipts, authorship and credit are never regenerated. Saved `request_serialized` is replayed verbatim and checked against its JSON value. Legacy records without that field retain the original JSON order/ASCII transport convention. Missing `cma_origin` remains the old NyxID CMA proxy. A missing legacy operation receipt is uncertainty, including the five unresolved historical intents; it does not authorize another paid task.

A curation source read failure after saving output keeps `sources_ready` and reads the original durable bytes on retry. Invalid source or semantic evidence is separate `needs_attention`. Changed canonical inputs become `stale`. Existing authoring is observed before new admission. Both material and curation lanes ask the same SDK admission policy over the same ledger/capacity; only one new target preparation process is admitted per pass.

Fresh paid admission is `Ledger::admit(intent, capacity)`. It reads the actual
`production-state` head once, requires the new job path to be absent, and evaluates
the existing SDK `material-plan admission` policy over every job blob in that
snapshot, using the existing `capacity_phase` projection. It writes the intent
using that same snapshot as the commit parent. The existing non-force Git ref
update rejects a competing commit; it never rereads a newer head and carries an
old capacity decision forward. Each admission attempt has a random discriminator
in its Git commit message, so identical intents at the same parent produce
different commits even if GitHub assigns the same timestamp; this does not change
the saved operation, request or idempotency identity. Admission resource reads do not advance the
optimistic expected versions of unrelated checkpoints. No job schema, operation
key, provider wire format, receipt or resource policy changes.

| Current owned caller | Fresh paid boundary | Recovery/serialization |
| --- | --- | --- |
| `paper-pipeline run/resume`, per-target proposal and audit | `stage_output_with` → `Checkpoints::admit` → `Ledger::admit` | Saved operations bypass fresh admission and retain the original local/CMA lifecycle. |
| Whole-paper proposal/audit and discovered target children | The same `stage_output_with` | Coordinator records consume no slot; original stage and child keys are retained. |
| `curate-targets`, proposal and automatic audit | `curation::reconcile` → `Ledger::admit` | Existing jobs are observed first; at most one new operation per pass. |
| `curate-targets --audit-proposal` | CLI → `Ledger::admit` | Existing request/source/proposal identity checks still precede fresh admission. |
| `hosted-materials reconcile`, collection and external material lanes | `hosted::reconcile_with_readback` → `Ledger::admit` | Original material jobs and lane/sandbox checks remain under the existing provider lifecycle. |
| Isolated paper rehearsal | `Rehearsal::admit`, when a bound is supplied | Its existing exclusive directory lock spans policy, absent-key check and save. Production always supplies the configured bound. |
| Local `serial-content` / `produce-video` | Existing synchronous `content::run_author`, outside the private Ledger/provider admission domain | `serial_cli` holds its existing workspace lock across the synchronous child; this is per-workspace serialization, not a reservation in `production-state`. |
| `bootstrap` / `cma-content bootstrap/export/import` | No new paid provider admission | Bootstrap prepares the existing CMA worker's inputs; import/export move the original source handoff. |

The shared bound assumes these current consumers use the same configured
`authoring_concurrency` and the same private ledger/default branch. The publisher
workflow's existing concurrency group serializes that workflow, but live CLI
invocations need the conditional Ledger transition as well. Existing intents,
provisioning, authoring and sources awaiting the renderer remain counted by the
SDK, including jobs belonging to other owners. Unknown phases refuse admission
without changing their bytes. Full capacity returns no admission; a changed head
returns a conflict; an uncertain ref response requires recovery of the original
key before any provider call. Neither state change nor provider uncertainty
authorizes replacement authoring. Unrelated head changes may conservatively
conflict and can be retried by resuming the same operation.

`paper_pipeline::tests::admission_tests` provides controlled real-Ledger schedules
through the default `Api::state`, `blob` and `sync` implementations. The storage
fixture retains Git objects and applies the actual non-force fast-forward rule.
Its negative control restores the old separate enumeration/create-only sequence
while keeping Q1, demonstrating the distinct-key extra launch. Cases use current
production capacity six and other configured bounds, both paper routes and
stages, competing owned materials, curation, full/unknown state and lost-ledger
response recovery. The existing `intent_tests` retain same-key local launch,
original-byte preservation and ordinary/repeat/resume coverage. These are
transport/resource regressions; they confer no manuscript, mathematical, Lean,
real-provider or production-success evidence.

Queue enumeration fixes a created-ID cutoff and records it in an observation file outside the published curation pages. It includes all open/closed requests below that cutoff, rejects duplicate/incomplete pagination, and reports a bounded observation rather than a transactional GitHub snapshot. Current source digests fence maintenance and public readback.

Maintenance returns `open`, `merged`, `closed_unmerged` or `no_change` with a concrete next action. It does not reopen/recreate a rejected PR or call a closed-unmerged PR pending. Its branch is content addressed and optimistic. Existing targets cannot be replaced through candidate maintenance.

Publication saves the exact intended Git tree before updating a ref. A lost response is resolved by comparing that entire original tree, while a human edit fails the optimistic fence. The narrow collection-control rebase accepts only exact current publisher deployment controls (and independently checked display metadata); retirement of the former deploy-pages.py is additionally pinned to its exact SHA-256 over unchanged frozen paper/statement/history bytes. Version and alias moves preserve old version paths and source identity.

For an already published authored book, hosted recovery replays the ordinary publisher's `publication_snapshot` and `book_runtime::plan` from the immutable saved publication base. The latter retains the admitted template updater's ownership and hook checks. The complete replayed Git tree, including modes and deletions, must equal the observed remote tree. Source, map, proof, credit, unowned files and custom hooks receive no additional overwrite permission. Reconcile stages these admitted changes before host QA; publication repeats the comparison and requires the changed paths to be present in the checked source inventory. An advance after QA that changes those inputs requires rebuilding from the same saved archive. The existing SDK `resume_build`, checked-run receipts, uncertain-publication reconciliation and optimistic ref update remain the authorities.

The public regression fixture `tests/fixtures/native-book-publication.json.gz` binds the original Khesin collection `e0e21e4`, prior published book/base `e9ef90f`, and native deployment `575ce4c` by complete Git blob/mode inventories. Its tests reproduce the original collection-only rejection, check the real four-file publication snapshot and admitted template bytes, and refuse source/metadata/hook/mode/deletion/unowned changes. To execute the complete real updater composition, supply the clean template checkout at `5cdf555de3c77d55930693454002e3c42b0b3e77` as `MATHESIS_NATIVE_TEMPLATE` and its matching prebuilt `MATHESIS_LAYER_BIN`, set `MATHESIS_LAYER_NO_BUILD=1`, and run `cargo test --locked --test book_publication actual_book_updater -- --ignored --nocapture --test-threads=1`. This performs disposable source replay without rendering or remote/provider writes; it does not replace actual host QA and publication/readback.

When an original parked source restore fails its read-only/local preparation, the
original ledger job records one `source_restore_observation` slot with the latest
bounded deferred reason, error class and observation time. Raw stage seal/plan
hashes correlate the attempt; they assert no validated stage or recovery grant.
Missing or oversized context is explicitly unavailable. Identical context and
error retain their first timestamp and make no checkpoint write. A changed
observation uses the ordinary original-key CAS. Historical `last_error`, phase,
waiting stage, provider requests, source identities and receipts remain intact.
The SDK preserves this extra observation across its existing one-time admission.
An SDK admission, ledger commit or ready-file failure never triggers a fallback
observation write. This observation is not proof of a successful host build or
publication and cannot authorize another attempt.

For catalog#60, host publication reads `checked_run` and source/site hash bindings without reopening renderer logs or rerunning container-only tools. The renderer still records all mandatory EPUB/browser/PDF/video stages and the workflow restores this task workspace's UID/GID on failure or success. Rendering errors retain bounded diagnostics in the same private ledger. Publication uncertainty never starts authoring again.

Saved-source template adaptation writes `source-template-adaptation.json` in the run and copies it into the existing job's `source_template_adaptation` and subsequent `build_receipt`. It binds the original key/identity/archive, the actually consumed original or validated archive and prefix, the exact template commit/manifest, and the restored source inventory. It is a migration receipt; it does not replace authoring, verification or publication authority. Existing published jobs retain the SDK's `publication_history` and optimistic publication fence. Jobs for a superseded paper version still require the existing version decision rather than silently switching to a newer manuscript.

## Caller/gate blast radius

The optional `production.json.saved_host_preflight_recovery` map is keyed by the
original material job key and is absent by default. An entry is an explicit
`resume_host_preflight` SDK intent: `id`, `key`, `source_archive_sha256`,
`toolchain_image`, compact sorted-JSON SHA-256 pins for
`source_restore_recovery_sha256`, `source_template_adaptation_sha256` and
`failure_sha256`, the exact `failure_observed_at`, and the last consumed
`previous_build_recovery_id`. The only supported migration is the saved legacy
`citation immutable history differs` preflight failure after a consumed source
restore and later host-build grant. It does not renew either original capability.

The Rust adapter reads the original ledger's `sources/KEY/handoff.json` and
`sources.tar.gz`, verifies exact bytes/hash/identity and the entire bounded native
archive inventory, then asks the pure SDK for an authorized candidate. Before any
ledger change it runs the existing saved-source import, fresh sealed stage,
consumed-marker native-scope check and complete remote-tree preflight with that
candidate. A preparation failure drops its disposable attempt and leaves the
original state, failure and marker untouched. Only then does one ordinary CAS
save the SDK transition and prepare host QA. A conflict creates no ready marker.
The SDK appends one `host_preflight_recovery_history` entry and preserves all
original fields except phase/blocked-stage; any existing new history permanently
consumes the migration even under a different ID. No provider/model operation,
source generation, publication or credit is available at this boundary. Existing
QA, publication and readback remain required. No default control is activated.

For one existing material job, the operator can use the same native recovery
with a fresh workspace and an exact already checked publisher stage:

```sh
scripts/catalog-control hosted-materials reconcile --root CONTROLS \
  --workspace RECOVERY_WORKSPACE --factory-stage SEALED_STAGE \
  --resume-only --key ORIGINAL_JOB_SHA256
```

This is a mutating operator command, limited to the existing original job.
`--key` requires `--resume-only`, a full lowercase SHA-256 key and that exact
material checkpoint in the private ledger. Unknown, ambiguous or foreign-protocol
keys fail before observations or writes; a workspace with another job's ready
marker is refused. Nonselected jobs are read for unchanged global capacity
accounting but receive no provider calls, checkpoint writes or ready handling.
The selected job retains its original provider/source/owner permissions and all
ordinary stage, full-tree, host QA, publication and readback gates. The default
publisher still reconciles the complete existing queue. No new job or capacity
waiver is available through this selector.

The existing `Publish Mathesis papers` workflow accepts optional manual
`material_key`. With that input, ordinary sealed staging, public projection and
readback still run first; the same native material caller receives the quoted
key and `--resume-only`. Whole-paper work and its provider credentials are skipped,
and legacy curation remains disabled. The selected saved source then uses the
unchanged pinned renderer, QA, publication and receipt collection. Empty input
retains the normal hourly/manual behavior. A key selects a saved job; its exact
recovery intent must still be admitted separately in the existing controls.

Changes affect this repository's default-branch hourly/manual publisher and scoped native PR validation, its material rendering invocation, the Mathesis catalog display-monitor repair paths, operator commands/documentation/skill instructions and newly generated collection Pages workflows. Workflow schedules, runner defaults, concurrency, permissions, branch protections, required external checks, upstream workflows, canonical claim/completion, accepted target/proof/environment records and proof/credit authority are unchanged. SDK tests and the native publisher tests run before production staging; all original source/receipt/readback gates remain required. Generated Pages still use the exact artifact/run/source binding and one deployment POST; an uncertain POST is never automatically repeated.

## Historical I6 validation handoff

I6 integration repaired the nine compiler errors reported by native CI run `46297711755` and executed the full native suite: **22 passed, zero failed or ignored**. Rust 1.95 ran locked default tests/build, minimal `check` and minimal build sequentially with one build job, incremental compilation disabled and debug information disabled. Shared-policy tests used read-only SDK source `8fdc3cff7fda88092c502713c26fff19d8a1d71d`, built as two helper binaries in the same disposable cache. That snapshot is local integration input, not an admitted production pin. No SDK test suite was repeated.

The suite exercises current repository mapping, the request-78 source packet, fully rehashed source-specific negative audit fixtures, queue cutoff/duplicate cases, saved-output retry, original legacy operation identities, Git ledger conflicts, exact publication recovery and Pages uncertainty. Provider/Git/Pages recovery cases use fixtures; they do not establish real provider recovery or publication. The native CLI also checked the current public request #78 (updated `2026-11-16T15:11:21Z`), preserved target digest `2744ee5688cd651f30097be2907e058c821c7071d6f11180268327b7f7d627ae` during staging, and kept it awaiting pinned elaboration/owner review. A changed canonical-input replay was refused as stale.

The I6 recovery closure additionally replays two actual private `production-state` records through ordinary Rust reconcile with a local ledger and the real public paper/template sources:

- Morken v3, key `e92fff68…`, failed job at ledger commit `a685a3940ca34e1e6c14c356c6f4c1e1dbcd9f26` (job blob `d1c947fd0799424cdda6c2a5eb55f1cb5cd10db2`), original source archive SHA-256 `129947afa12f5b3e0d2243c09f90a92f673bc58ff236472015a0f0bcca1ae47c`.
- Delgado–Süer–Yeşil v2, key `096f242a…`, failed job at ledger commit `03ea24612427dd163f60e3a8cab602dbe4e67781` (job blob `0473bd91a3b9f22067ce351422a9d63198b63709`), its existing `validated/…/2026-11-23-library-pin/` manifest and archive SHA-256 `a1c14f212cb80e41f6f9a68b5f047252a087aa462d01d9231ad0f5ed46868763`.

Both source rehearsals used native template `d4dbffed13e867a6e67e938689ee159f477b47c8` and reached `ready_for_host_qa` with zero provider creates. They preserved original request bytes/key/origin/receipts, all frozen and book bytes, the operator's approved formalization pin, and respectively 16 and 15 historical files. Every installed Mathesis managed file matched the native manifest; fully rehashed PDF alterations were rejected without changing the staged inventory. The real API also exposed decimal-string revisions, and real Git archives exposed global PAX metadata; both consumer format incompatibilities are repaired. These tests use the original frozen inventory version, including Delgado v2 rather than today's v5. They perform native layout checks; Pandoc and full renderer checks remain required in the existing pinned renderer.

Private records are not published as repository fixtures. To repeat the opt-in tests, obtain those immutable job snapshots as `morken-failed-job.json` and `delgado-failed-job.json` under `MATHESIS_SAVED_RECOVERY_DIR`, retaining their `sources/<key>/` and validated archive paths. Set `MATHESIS_RECOVERY_TEMPLATE` to the exact native template Git checkout, `MATHESIS_LAYER_BIN` to its matching native binary with `MATHESIS_LAYER_NO_BUILD=1`, and `MATHESIS_CATALOG_BINARY` to the admitted SDK helper. Run `cargo test --locked --test native_flows actual_saved_ -- --ignored --nocapture --test-threads=1` and `cargo test --locked --test native_flows actual_validated_ -- --ignored --nocapture --test-threads=1`. The tests verify exact original job blobs and archive digests before replay. Their local ledger cannot mutate GitHub or the provider.

Issue #60's historical Morken operation subsequently published commit `e7fdf0bd02e7b124a738fbe9b4d925804b81b308`; actual Pages run `45957916647` succeeded. The native anonymous readback was also executed against those existing public products: exact saved manifest, bilingual HTML, audience and notes PDFs and MP4 all passed. Its opt-in test is `actual_existing_issue60_publication_passes_native_anonymous_readback`, using current job blob `20ee6a12d33a2921bc295c32706e89a9c630e29e` from ledger snapshot `56a4d5e06dbfd0dc400959b8c76b2e09c2bda18b` under `jobs/<key>.json`. This verifies the actual historical publication and current public products; it does not establish a new native renderer/publication run.

For that I6 repair, the remote acceptance procedure after pin admission and merge was `gh workflow run publish.yml --repo mathesis-papers/catalog --ref main -f dry_run=false`. This records the existing automation interface, not an instruction to dispatch another run. It uses the existing automation configuration and serialized publisher; no new recovery workflow or paid authoring is needed for a saved operation. Acceptance requires an actual native render, host `checked_run` publication, the resulting exact paper commit/Pages receipt and anonymous product readback. After that Pages run succeeds, the next hourly reconcile performs the existing publication readback. The historical publication evidence and source rehearsal above alone did not establish that native composition.

GitHub's context-availability table excludes `runner` from job-level `env`. The publisher now exports the same `MATHESIS_LAYER_CONTROL` path through `GITHUB_ENV` in its first step, with a runner-local working directory before checkout. The existing workflow/shell validator checks this precise caller contract; actual shell execution also verified the export with a path containing spaces. Triggers, default-branch fence, permissions, App boundaries, runner, timeouts and publication gates retain their original values. Ruby YAML/shell validation and rustfmt passed. I6 did not execute Python tests, Lean/Mathlib, paid authoring, provider/GitHub writes, publication, deployment or a local renderer/media build.

The I6 handoff required caller-owned remote gates against the admitted SDK/template/catalog commits, native binary checks in the pinned renderer (including Java EPUBCheck path and libc compatibility), production dry-run and real authorized contribution/publication flows, source/owner admission and production readback. These requirements define the limits of that local evidence; they are not a current run-status assessment. Proposal/audit packets require their separate protected admission evidence; the I6 checks do not elaborate or admit any target. No full-goal satisfaction or release claim is made here.
