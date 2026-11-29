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
| hosted_materials.py | `hosted-materials plan/probe/reconcile/build/publish/attention`; hosted.rs | publisher, pinned rendering container, operators |
| plan_content.py | `plan-content`; content.rs | fixed build + local operator |
| serial_content.py | `serial-content prepare/run/video/status/check/preview`; content.rs | existing serial local/CMA source envelope and fixed QA |
| produce_video.py | `produce-video` / `serial-content video`; content.rs | missing-film-only source task |
| promote_content.py | `promote-content`; content.rs | local checked collection/book migration |
| paper_products.py | `paper-products <repository> <evidence-output>`; products.rs | fixed pinned-container QA |

The external boundaries are Git and GitHub/Pages REST, CMA's documented HTTP/file interfaces, the template's native `docs/layer-mathesis/mathesis --root ROOT ...`, `tbook` and its container prepare/film engine, Java EPUBCheck, Poppler, ffmpeg/ffprobe and the existing Node/Playwright browser inspector. The one remaining Python invocation in the publisher workflow is `/opt/tbook/container/prepare.py`, owned by the supplied external book engine. No Mathesis Python module or generated Python bootstrap executes on a new operation.

## Shared interfaces and source pins

The catalog uses the existing versioned JSON CLI protocols:

- `mathesis-catalog material-plan`: `mathesis.material-policy.v1`, actions `admission`, `adapt_template`, `resume_build`.
- `mathesis-proof-harness preparation-check`: `mathesis.preparation-check.v1`, actions `source-bindings`, `request`, `reading`, `validate`, `priority`. The priority action receives `registry`, optional source-binding `evidence`, and `priority`.
- `mathesis-catalog snapshot/fetch/render/check` retains its existing arguments. `check` validates formalization output through the SDK's native checker. Staging rejects any generated `.py` file, so the old SDK pin cannot silently keep Python production controls active.
- `docs/layer-mathesis/mathesis --root ROOT fill/check/front` is the I3 native template interface. Legacy saved templates can use `MATHESIS_LAYER_CONTROL` (the current admitted native adapter) with their original layer assets for source restoration. New paper pins require the native installed launcher. A saved Python site hook is refused before rendering; the existing exact `validated_handoff`/layer-migration route must supply the native controls while retaining the original archive, identity and receipts. No legacy Python executes as a fallback.

`publisher.json` and `production.json` pins remain caller-owned. Admit the I1 SDK and I3 template commits first, update these exact pins in dependency order, then build this catalog revision in clean remote CI. `build.rs` records that catalog Git revision in generated collection locks. Each generated paper workflow checks out and builds the minimal Pages client from that exact catalog revision before invoking `deploy-pages`; it never follows mutable catalog `main`. Explicit distribution builds may provide `MATHESIS_CATALOG_CONTROL_REVISION` with the admitted revision. Never supply an unrelated revision or build release binaries from uncommitted changes.

`target-priorities.json` is a protected editorial sidecar. The SDK validates its target ID, exact accepted target digest and canonical source digest, bilingual explanation, dependency graph and prerequisites. Catalog preflight validates it when present; it never adds fields to accepted target records or derives readiness from priority. I5/I4 own staging/admitting the reviewed cohort sidecar and projecting its ready ordering to the public consumer.

## Recovery and original identity

All ledger values retain unknown JSON fields. Serial operation identity retains Python's historical UTF-8 sorted JSON with default spaces; compact content keys and pretty preparation hashes retain their distinct conventions. Existing `request`, `idempotency_key`, lifecycle/agent IDs, source packs, receipts, authorship and credit are never regenerated. Saved `request_serialized` is replayed verbatim and checked against its JSON value. Legacy records without that field retain the original JSON order/ASCII transport convention. Missing `cma_origin` remains the old NyxID CMA proxy. A missing legacy operation receipt is uncertainty, including the five unresolved historical intents; it does not authorize another paid task.

A curation source read failure after saving output keeps `sources_ready` and reads the original durable bytes on retry. Invalid source or semantic evidence is separate `needs_attention`. Changed canonical inputs become `stale`. Existing authoring is observed before new admission. Both material and curation lanes ask the same SDK admission policy over the same ledger/capacity; only one new target preparation process is admitted per pass.

Queue enumeration fixes a created-ID cutoff and records it in an observation file outside the published curation pages. It includes all open/closed requests below that cutoff, rejects duplicate/incomplete pagination, and reports a bounded observation rather than a transactional GitHub snapshot. Current source digests fence maintenance and public readback.

Maintenance returns `open`, `merged`, `closed_unmerged` or `no_change` with a concrete next action. It does not reopen/recreate a rejected PR or call a closed-unmerged PR pending. Its branch is content addressed and optimistic. Existing targets cannot be replaced through candidate maintenance.

Publication saves the exact intended Git tree before updating a ref. A lost response is resolved by comparing that entire original tree, while a human edit fails the optimistic fence. The narrow collection-control rebase accepts only exact current publisher deployment controls (and independently checked display metadata); retirement of the former deploy-pages.py is additionally pinned to its exact SHA-256 over unchanged frozen paper/statement/history bytes. Version and alias moves preserve old version paths and source identity.

For catalog#60, host publication reads `checked_run` and source/site hash bindings without reopening renderer logs or rerunning container-only tools. The renderer still records all mandatory EPUB/browser/PDF/video stages and the workflow restores this task workspace's UID/GID on failure or success. Rendering errors retain bounded diagnostics in the same private ledger. Publication uncertainty never starts authoring again.

## Caller/gate blast radius

Changes affect this repository's default-branch hourly/manual publisher and scoped native PR validation, its material rendering invocation, the Mathesis catalog display-monitor repair paths, operator commands/documentation/skill instructions and newly generated collection Pages workflows. Workflow schedules, runner defaults, concurrency, permissions, branch protections, required external checks, upstream workflows, canonical claim/completion, accepted target/proof/environment records and proof/credit authority are unchanged. SDK tests and the native publisher tests run before production staging; all original source/receipt/readback gates remain required. Generated Pages still use the exact artifact/run/source binding and one deployment POST; an uncertain POST is never automatically repeated.

## Validation handoff

I6 integration repaired the nine compiler errors reported by native CI run `46297711755` and executed the full native suite: **22 passed, zero failed or ignored**. Rust 1.95 ran locked default tests/build, minimal `check` and minimal build sequentially with one build job, incremental compilation disabled and debug information disabled. Shared-policy tests used read-only SDK source `8fdc3cff7fda88092c502713c26fff19d8a1d71d`, built as two helper binaries in the same disposable cache. That snapshot is local integration input, not an admitted production pin. No SDK test suite was repeated.

The suite exercises current repository mapping, the request-78 source packet, fully rehashed source-specific negative audit fixtures, queue cutoff/duplicate cases, saved-output retry, original legacy operation identities, Git ledger conflicts, exact publication recovery and Pages uncertainty. Provider/Git/Pages recovery cases use fixtures; they do not establish real provider recovery or publication. The native CLI also checked the current public request #78 (updated `2026-11-16T15:11:21Z`), preserved target digest `2744ee5688cd651f30097be2907e058c821c7071d6f11180268327b7f7d627ae` during staging, and kept it awaiting pinned elaboration/owner review. A changed canonical-input replay was refused as stale.

GitHub's context-availability table excludes `runner` from job-level `env`. The publisher now exports the same `MATHESIS_LAYER_CONTROL` path through `GITHUB_ENV` in its first step, with a runner-local working directory before checkout. The existing workflow/shell validator checks this precise caller contract; actual shell execution also verified the export with a path containing spaces. Triggers, default-branch fence, permissions, App boundaries, runner, timeouts and publication gates retain their original values. Ruby YAML/shell validation and rustfmt passed. I6 did not execute Python tests, Lean/Mathlib, paid authoring, provider/GitHub writes, publication, deployment or a local renderer/media build.

The caller must run the existing remote gates against the final admitted SDK/template/catalog commits, test the native binary in the pinned renderer (including Java EPUBCheck path and libc compatibility), exercise the production dry-run and real authorized contribution/publication flows, perform source/owner admission and read back production. Proposal/audit packets require their separate protected admission evidence; the I6 checks do not elaborate or admit any target. No full-goal satisfaction or release claim is made here.
