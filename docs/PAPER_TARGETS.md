# Paper-owned proof target projection

The hourly catalog publisher discovers an opt-in `lean/targets.json` in the GitHub repository already associated with each eligible public Mathesis archive work. An explicit archive `repository_url` takes precedence over the generated `mathesis-papers` mapping. An absent registry contributes zero rows. A valid registry can contain an optional primary theorem and multiple targets.

The publisher builds the existing pinned proof harness through `scripts/build-catalog.sh`. Discovery pins the protected default-branch commit, reads the exact registry, checks the paper source and target with `paper-targets`, and compares the installed CI files with the admitted harness templates. Every projected row binds the manuscript member to the exact current Mathesis archive. An explicit `versions/vN/manuscript/` path must match the published edition N. The archive digest (`source_sha256`) identifies the Mathesis edition while `source_blob_sha256` identifies the cited Git manuscript file. The `source_url` and `target_url` retain their immutable source and target revisions. Source-policy admission belongs to the paper owner. A ready target requires independent correspondence review and a successful closed-Prop `paper-elaborate` execution at the pinned registry revision. The publisher preserves the original elaboration bytes and the exact execution metadata in a `paper-elaboration-REVISION` release. Discovery checks the trusted run, job steps, artifact identity, original record and environment/target digests. Missing or stale evidence leaves the source-bound target preparing with an actionable gap. A ready target provides its repository and solution path for one proof PR.

The existing paper proof publisher preserves the original `plan.json`, `receipt.json`, `record.json`, and `kernel.log` release assets. Discovery verifies their identities, original hashes, trusted workflow run, exact candidate/base, PR author and source-bound target. It reads the **original base registry** and re-derives the exact historical plan through `paper-history-plan`, then uses `paper-aggregate` without rerunning Lean. The original checker must be admitted; the installed harness must support and exactly reconstruct that protocol/profile. Current titles, readings, checker and environment metadata do not replace historical evidence. The same exact source/proposition/kind remains checked even when current environment readiness differs. Maintenance and unrelated workflows confer no new proof evidence. A written-result disproof displays `source_conflict`; an open-question disproof displays `disproved`.

Source admission follows core `docs/contract/36-paper-target-contributions.md`: preserve the actual independent source proposal/audit packets, their hashes and their real protected owner maintenance PR. Discovery invokes `paper-source-review` against the current Git source and checks the provider's actual owner merge, permission, original PR head/registry/packet bytes and merge ancestry. Review labels and elaboration are insufficient. A missing or stale source admission leaves the target preparing. This uses each author's own repository and requires no shared issue. Ordinary conforming proofs after admission preserve evidence automatically.

Live organization authority checks require authentication: the collaborator-permission endpoint is not an anonymous public fact. After trusted builds/tests and immediately before staging, the normal publisher mints a separate short-lived, read-only installation token from the existing Mathesis App. Staging and apply receive its declared `token` output as `MATHESIS_PAPER_SOURCE_TOKEN` and the same source installation's `MATHESIS_PAPER_SOURCE_APP_*` inputs. The existing Rust App client renews only contents read and implicit metadata read before expiry. The native fact reader permits only literal GET requests at `https://api.github.com`; redirects are refused. Public/raw source, manuscript archives, DOI reads and release-asset downloads remain unauthenticated. No publisher-write-token or general GitHub-token fallback is selected. An absent, expired, inaccessible or rejected credential confers no source authority; unavailable permission facts leave the target preparing under the existing admission checks. Dry runs mint no token and supply no source App authority.

GitHub documents installation-token **Metadata: read** for [Get repository permissions for a user](https://docs.github.com/en/rest/collaborators/collaborators#get-repository-permissions-for-a-user). The pinned token action requests only `contents: read`, with metadata read implicit; no administration or write permission is requested for this reader. This workflow mints a token for the `mathesis-papers` installation, which grants no restricted authority access in another organization. An external organization would need to install/authorize the App on its opted-in repository and supply a token for that separate installation through the scoped credential interface; installing the App elsewhere does not expand this workflow's existing installation token. Such multi-installation credential provisioning is outside this repair. Public visibility or OWNER/MEMBER labels do not grant that access. A personal repository retains the existing validated public owner-ID shortcut. This transport change adds no per-proof approval gate and changes no source, target, checker, artifact or historical proof policy. Actual hosted admission with a real installation token remains a separate acceptance check; native HTTP fixtures do not establish installation access.

Every source path is a ZIP manuscript member, in preparing and ready states alike. There is no direct whole-archive source consumer or type. Equal archive/member hash declarations still require successful exact-member extraction. The matching manuscript/edition prefix is normalized; explicit other editions are refused.

The producer supplies actual GitHub user facts (`github_user`) plus `original_registry_revision`, `original_harness_revision`, and `original_environment` on each proof. It makes no social identity inference from display names, reviewer operation labels, repository ownership or OWNER/MEMBER association. Core resolves established author and agent-owner identities and eligibility; attribution survives unknown eligibility. A proof may be eligible without a shared issue or library export. Original assets and receipts remain unchanged.

## Public contract

The normal sealed stage publishes identical `paper-targets-index.json` at the catalog repository root and `https://papers.trureturing.org/paper-targets-index.json`. The public readback check compares the exact staged feed bytes and uses the existing publication retry path. The application consumes that URL via its existing paper targets index setting. The document schema is `mathesis.paper-targets-index.v1` with RFC3339 `generated_at`, `targets`, and optional discovery `pending` diagnostics containing actionable reasons. Target identities have the form `OWNER/REPOSITORY/TARGET`. An existing shared-request identity can be linked by the optional `request_alias`, which binds the request number, canonical source digest and exact target digest for the application's existing global task and credit projection. Target rows and proof rows match the `PaperProofTarget` and `PaperTargetProof` wire models in the core application. `elaboration` links the original elaboration record and execution evidence. `proofs` retains the original decoded receipt and execution metadata, the original asset digests, exact source links, and actual contributor identity. The linked releases own the original bytes. This feed is a replaceable projection of the paper repositories.

When the complete v1 wire representation exceeds 8 MiB, the producer uses `mathesis.paper-targets-index.v2` to share identical full repository-location packets. The top-level `repository_locations` object keys each complete packet by the SHA-256 of its recursively key-sorted compact UTF-8 JSON value, without a trailing newline. Each affected target has a `repository_location_ref` pointing to that packet. Other target fields retain their original values. References and inline locations cannot coexist in v2. The shared reader validates the table digests, usage and exact target revision, repository and origin bindings, and restores the original packet for the selected target. All original registry strings and provider facts survive this framing. The same 8 MiB wire and 10,000-target bounds apply to both versions. The existing v1 bytes are preserved whenever they fit.

See `tests/fixtures/paper-targets/inputs.json` and `feed.json` for a synthetic preparing target and its exact public wire shape. The fixture awards no contribution credit. The preserved historical request queue and formalization projection remain available through their existing interfaces.

The ordinary template updater owns the Mathesis layer controls. The opt-in `lean/` tree and its CI workflows remain paper-owned. The publisher's captured-book replay has a preservation regression case covering these paths and immutable manuscript files. The runtime replay requires the matching admitted native template helper.

Repository-address aliases do not authenticate paper-owned proof identity. The
catalog consumes the owning Core `PaperRepositoryContinuity` /
`PaperRepositoryLocation` contract through the existing read-only
`mathesis-proof-harness paper-location` command. It implements no replacement
continuity validator. Ordinary repositories without an installed continuity file
retain the exact-name route and unchanged feed shape. An installed continuity
file, including enrollment before rename, requires fresh authentication at the
actual current provider revision. Discovery and `publish apply` use the same
boundary. The current metadata ID, original registry origin and exact installed
continuity bytes must match the adapter result. A missing command, scoped
credential, owner admission or revision match closes the gate.

An archive's explicit repository association remains authoritative. Discovery
uses the existing scoped `source_repository` navigation reader to resolve actual
provider metadata before reading the current raw registry, including for external
owners whose archive still names the original address. The existing Mathesis
mapping remains a same-owner fallback hint; hints and redirects grant no identity. The actual
provider metadata, owning adapter and archive association must all resolve to
the exact admitted origin or destination. External authors retain their explicit
repository association. No alias map is added to the scientific protocol.

The additive feed field `repository_location` carries the unmodified authenticated
packet. `identity` remains `ORIGIN/TARGET`; source and target URLs keep the origin
spelling and exact source/current-registry revisions. `repository_url` and the
open proof action use the actual current location. Source admission still checks
the original proposal/audit bytes and original protected owner PR, using the
current authenticated provider repository to read the facts; the exposed source
admission PR link keeps its origin. Existing source/audit/harness checks remain
necessary. Deserializing a contributor's location object never grants authority.

The active elaboration is the original successful execution at the row's exact
`registry_revision`, with that same `repository_location.checked_revision` when
enrolled. A metadata-only or human-guide update at the current protected head H
may retain an already checked ancestor R. The row then keeps the actual R
registry revision, registry hash, target URL, original record, run, attempt and
release assets. It does not describe the old execution as an execution at H.
The contribution action still starts from the repository's current main branch.

Retention requires R to be an ancestor of H and every actual validation input
to have identical Git bytes, entry types and modes: the entire registry
(including mathematical and review pins), all registered `Target.lean` files,
the complete environment/foundation directory, the original proposal/audit
paths, cited manuscript paths, the installed continuity file and both native
workflows. The existing native `paper-targets` command must independently read
R and H and export identical target files, environment and environment-file
digests. Collection metadata and human instructions outside those inputs do
not require another Lean execution. A changed validation input requires its
own successful elaboration.

Discovery first completes the release inventory and preserves the existing
original-proof lineage holds and solution guard. Current protected policy,
current native source checks and current authenticated owner admission remain
necessary. The retained revision separately passes the existing original
elaboration and historical owner-admission checks. An enrolled repository also
authenticates the location at R through the owning `paper-location` interface;
the H packet is never relabelled. Unauthenticated or pre-enrollment evidence
cannot become active through retention. Among fully validated candidates the
consumer chooses the closest ancestor (fewest commits to H), then its exact
revision, independent of release ordering. Original elaboration/location checks
are cached once per candidate; each target checks its own original owner
admission and tries the next candidate if the nearer one is not admitted for
that target. If none pass, that target remains held without changing the other
targets or inventing new evidence. Retention awards no proof or credit.

The source-delivery exporter keeps the same true R pins. If main has advanced,
it reruns this complete discovery path against the current source edition and
requires the exact ready retained row before exporting. A newly preserved
solution, unresolved proof release, changed owner/source policy or changed
validation input therefore closes export as well as public proof intake.
The first active migrated projection still needs real post-enrollment
elaboration. An old elaboration at R cannot be relabelled M or made current by
changing navigation. Its original record and execution links remain original.
Proof recovery instead reads each original base registry, event repository,
checker/environment, plan and receipt, replays `paper-history-plan` and checks
`paper-aggregate`. Original plans with continuity restore both repository IDs;
pre-enrollment plans keep their original input format. Current provider PR/run
facts must have the admitted repository ID; original proof/receipt/release/run
links remain bound to that proof's own receipt repository. No historical asset,
provider operation, target, proof or credit identity is rewritten. Duplicate
original targets are refused. Each original historical-head release is fully
authenticated before projection. Several valid heads from the same provider PR
remain one contribution: they must agree on the exact target, source, kind,
contributor's numeric provider ID and outcome. Conflicting lineages, or divergent
assets for the same head, leave the affected target pending. Every release page
must be available before choosing representatives. A failed historical-head
authentication holds that PR's entire known target, including other PRs for
that target, so a later proof cannot inherit the original winning credit. If
the failed PR has no authenticated sibling, its target is unknown and the
repository's proof projection remains pending. These holds grant no authority
from a release tag, preserve complete independent targets, and close proof
intake until the missing evidence is restored. The feed retains the
exact original proof with the lowest authenticated Actions run ID and attempt;
release ordering and receipt timestamps cannot replace it. Original historical
releases and assets remain unchanged and accessible on GitHub. Repeated successful
recovery preserves the same original bytes and eligible contribution identity.

Both staging and migrated prewrite require scoped source authority. The same
Rust App client now renews the source installation using
`MATHESIS_PAPER_SOURCE_APP_ID`, `MATHESIS_PAPER_SOURCE_APP_INSTALLATION_ID` and
`MATHESIS_PAPER_SOURCE_APP_PRIVATE_KEY`; an existing source token remains usable
for callers without App inputs. Partial/invalid App configuration or failed
renewal fails explicitly and never falls back to that seed or a publisher/login
token. The child owning adapter receives the selected source credential as
`GH_TOKEN` with host `github.com`. The publish workflow exposes these inputs only
to staging and apply. The publisher does not reinstall `lean/` assets;
if owner template maintenance is needed, the owning `paper-init-at-location`
interface retains the original registry and exact installed continuity bytes.

The owning continuity contract was introduced at Core revision
`d3492278e7e9d5aaf7df49c0dd8953dc833aae5e`. The live `publisher.json`
pin on 2026-12-04 is `7eccaaf39cfc136b7ac516f7017cc637c55c3c5f`. The contract
is defined in
`docs/contract/36-paper-target-contributions.md`,
`api/crates/layer2-core/src/model/paper_origin.rs` and the harness's
`publisher.rs`, `paper.rs`, and `paper/install.rs`, including the admitted URL
boundary. Unsupported installed harnesses fail closed.

Caller validation uses the existing single native slot/cache: run the catalog
`paper_targets` tests, then the ignored
`owning_adapter_authenticates_provider_owner_admission_and_rejects_bad_facts`
and `original_release_survives_unmerged_reading_checker_and_environment_maintenance`
tests with `MATHESIS_PROOF_HARNESS_BINARY` and
`MATHESIS_PROOF_HARNESS_SOURCE` from that admitted revision. The ignored cases
compose the real owning CLI with captured provider reads and actual Git-history
plan/aggregate recovery; they run no Lean and confer no mathematical credit.
Ordinary source/archive and elaboration consumer tests also compose exact ZIP
members, active revision/environment checks, feed readback and repeated recovery.
The ordinary caller regressions exercise actual intake resolution and complete
discovery/feed generation before rename and through an external old-address
navigation result, including repeated reads and missing, foreign and stale facts.
Their captured command responses do not establish native owning-adapter or live
provider acceptance. The d349 owning-adapter and history opt-ins passed in native
CI [46725353355](https://github.com/mathesis-papers/catalog/actions/runs/46725353355)
and [46725240310](https://github.com/mathesis-papers/catalog/actions/runs/46725240310),
with each ignored test selected explicitly. Those executions use captured
provider reads and historical assets; they do not establish live cutover.
A live cutover also requires current native and remote gates, fresh provider-ID
and owner-admission checks, post-enrollment elaboration, old and current link
readback, original receipt and credit readback, publisher reconciliation and
repeated recovery. Single-target and whole-paper intake now resolve requested/original
navigation through the existing scoped reader, authenticate the installed
continuity at the exact base revision, and normalize only new input to the
immutable registry origin. Enrollment before physical rename is supported;
the admitted destination need not exist yet. Saved plans and provider request
bytes retain their original repository and identity.

### Live continuity status on 2026-12-04

Both physical renames are complete. The catalog mapping and historical aliases
use the admitted destinations, and live GitHub reads confirmed the same original
provider IDs and protected main branches. The immutable registry origins remain
`mathesis-papers/hanna-a381355` and
`mathesis-papers/mccormack-zelinsky-2023-question-38`, respectively.

| Original repository slug | Provider ID | Current repository under `mathesis-papers` |
| --- | ---: | --- |
| `hanna-a381355` | 1467591223 | `10.5281-zenodo.24406599-prime-index-divisibility-in-hanna-s-oeis-a381355-revision-13-comments-and` |
| `mccormack-zelinsky-2023-question-38` | 1474307536 | `10.5281-zenodo.24579321-mccormack-and-zelinsky-s-question-38-and-a-carry-graph-for-strongly` |

The public catalog feed generated at 00:54 UTC on 2026-12-04 and Core snapshot
229 at 03:22 UTC projected six Hanna targets ready at the actual post-enrollment
revision `d9b3d4ce5556ee7c1dad9ad26fcea9595c8a4b44`, with contribution links to
the current repository. McCormack retained one verified target with active
elaboration at `05af27d944f65d3684731dbc55e3a9e945d21337`. Its original successful
proof PR 4, contributor ID 50111876 and receipt SHA-256
`67dc9cf76fee54c4afdda4c1ab93d2b329bb12e8a090a292587cf751efe965ab` remain
bound to the original proof. The old-name receipt download returned those exact
bytes, and Core preserved the attribution with the internal-account ranking
exclusion. See the original
[Hanna elaboration](https://github.com/mathesis-papers/hanna-a381355/releases/tag/paper-elaboration-d9b3d4ce5556ee7c1dad9ad26fcea9595c8a4b44),
[McCormack elaboration](https://github.com/mathesis-papers/mccormack-zelinsky-2023-question-38/releases/tag/paper-elaboration-05af27d944f65d3684731dbc55e3a9e945d21337)
and [McCormack proof release](https://github.com/mathesis-papers/mccormack-zelinsky-2023-question-38/releases/tag/paper-proof-pr-4-4a3fe52383951ffdf2a4710e9c19010ffab547ad).

The old GitHub addresses resolve to their admitted destinations. The public
root aliases, historical PDFs and Hanna bilingual readings were accessible.
Fresh Hanna Pages deployment remains held. Its exact-head Pages run failed
with `Mathesis: paper proof registry does not match the paper site` because the
admitted native layer at `a794a7c2bb9f4d45163a5a4ec7cde4d24cfafed9` derives the
new routing repository from the site URL, then requires that name to equal the
immutable registry origin in `docs/layer-mathesis/native/src/proof.rs`.
The template owner needs to support this legitimate location binding before a
fresh Pages build can pass. Registry origin and authenticated navigation retain
their existing contract. Final deployment and repeated recovery readback remain
separate acceptance gates. See the [failed Pages run](https://github.com/mathesis-papers/hanna-a381355/actions/runs/47140950521).

### Frozen-PDF text as an explicit source basis

A complete readable source package keeps the original member path, bytes and
existing source-first protocol. PDF-only and opaque packages can instead use
Core's cached `mathesis.paper-source-reading.v1` receipt and exact UTF-8 text.
The reader binds the raw archive independently from the frozen published PDF,
records the actual extractor/options and page byte anchors, and performs no
model, OCR or proof check. Cache absence and extraction/preparation size limits
remain source gaps before paid admission; original paper publication continues.

SDK staging puts reading artifacts under `source-readings/<work>/derived/vN/<receiptSHA>/`.
This subtree is sealed separately from every paper projection. The publisher
appends only the canonical two objects to the owning paper Git repository at
`derived/vN/<receiptSHA>/source-reading.{txt,json}`. Existing bytes must match,
and later cache misses or editions cannot delete these objects. Before adding any
missing object, the publisher rereads Core's bounded current-source metadata and
requires the exact edition, raw archive, PDF and receipt binding. A private or
advanced source, changed reading or unavailable response defers new derivative
objects while established manuscript publication and identical archived objects
remain available. Paper metadata,
generated paper manifests, immutable collection history, citation enrichment and
the upstream template remain unchanged.

Preparation reads Core's current cached receipt/text and compares them with the
exact authenticated Git reading, receipt and original frozen PDF. Its optional
`source_preparation.pdf_reading` is included only for new derived plans. Original
plans, prompts, operation keys, provider handles and receipts are never rewritten.
The mathematical proposal and audit remain packet-only: the PDF pin is provenance,
not inspected visual evidence. Missing symbols, figures, tables or ambiguous
mathematics must remain explicit source gaps.

Public prepared targets carry a compact optional `source.reading` binding. The
source URL still identifies the pinned Git derivative; the original-manuscript
link opens Core's exact-version frozen public PDF for every viewer. Core imports
only text that joins its own cached reading. Read-only exports retain the raw
archive separately and label the derived audit scope `pdf_text_layer`; they do
not describe the text as an original archive member or claim visual coverage,
Lean verification, admission or proof credit.
