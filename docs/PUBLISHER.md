# Catalog publisher

The workflow runs hourly at **minute 23 UTC** and manually with `workflow_dispatch`.
A manual `dry_run=true` performs staging without minting an App token or writing
GitHub. Runs execute only on the default branch. Organization-wide concurrency
`mathesis-papers-publisher`, with cancellation disabled, prevents overlap.

`GITHUB_TOKEN` has only `contents: read` for checkout and canonical queue reads.
The workflow's phase-boundary App mints use `actions/create-github-app-token` pinned to
`fee1f7d63c2ff003460e3d139729b119787bc349`, the existing App ID/private key, and
owner `mathesis-papers` for papers and `the-omega-institute` for the five fixed
Core repositories. After trusted builds/tests, separate paper and Core
source-reader tokens are minted immediately before staging with only contents
read (metadata read is implicit). The Core source mint covers only the four
public Core repositories. Staging and
apply receive its declared output as `MATHESIS_PAPER_SOURCE_TOKEN`, plus the same
source installation ID, App ID and key through step-local
`MATHESIS_PAPER_SOURCE_APP_*` inputs. The existing Rust App client renews this
separate read-only permission profile before expiry, including during a staging
or projection longer than one hour. Its fact reader permits only GET requests
at `https://api.github.com` and refuses redirects. The existing scoped `gh`
transport may resolve repository metadata navigation; only the owning
`paper-location` check admits continuity. Public/raw/archive/DOI reads remain
unauthenticated. Missing or unusable
authority facts keep paper targets preparing. The collaborator-permission API
requires metadata read, not administration; see [paper target admission](PAPER_TARGETS.md).
Each source token covers only its own installation. Core source renewal uses
`MATHESIS_CORE_SOURCE_APP_*`, never the paper App identity. Dry-run skips both
mints and receives empty source App inputs, with no renewal or publication authority.

The publication write token is minted **after** staging succeeds. It requests administration,
contents, pull-requests, pages, workflows and issues write; metadata read is
implicit. If that mint fails, the existing fallback requests the same permissions
without Issues and disables issue creation. No token requests actions permission.
The projection step also passes that installation ID and the existing App ID/private
key to the Rust client through step-local `PUBLISHER_APP_*` variables. Within
`publish apply`, Rust signs RS256 App JWTs and requests installation tokens with
the exact same explicit permissions, including the selected Issues fallback.
It reads each token's `expires_at`, caches it only in memory, and renews before
the next API request when at most five minutes remain, covering all three bounded
read attempts as well as writes. This also covers a long
sequence of blob writes inside one repository. The first request obtains a token
with a known expiry instead of guessing the seed action token's remaining life.
Other callers supplying only `PUBLISHER_TOKEN` retain their existing interface;
partial App configuration fails closed. The source-fact reader never uses these
write credentials. Core repositories use their separate installation below.

Git blob and tree creation replay the same immutable request body after an
explicit GitHub HTTP 500, 502, 503 or 504. Each object has three retries after
one, two and four seconds. Tree creation shares that budget with recovery
after an uploaded blob becomes readable. Blob receipts must match the locally
computed Git object ID. Failures record the request digest and size.

Projection receives independent paper and Core publisher credentials; its Core
profile grants contents write and PR read on only the five fixed repositories.
After public readback, whole-paper and material reconciliation each mint a fresh
state-only Core token immediately before their caller. Material paper writes keep
their separate paper token. The legacy shared-request curation checkout, mint and
caller are explicitly disabled: no new downstream PR is attempted and the original
private ledger records remain available for a separately authorized recovery.
The whole-paper caller selects `paper-pipeline reconcile --source-first` for
upstream source preparation. Activating it requires the source-first CLI and its
two Core SDK pure APIs to pass the existing native gates and enter the admitted
`publisher.json` SDK pin. Do not enable scheduling or dispatch real jobs while the
pin lacks that capability. Original saved plans and requests remain unchanged;
source preparation does not authorize a new downstream owner PR. Production
currently enables `whole_paper.new_admissions=true`; setting it to false retains
recovery-only behavior. New sources still require a free source slot, exact
current public-source checks and shared atomic workspace capacity. The separate
Lean4Human opt-in remains unchanged.
The CMA-only service probe receives no publisher token. After rendering, fresh
paper contents/workflows write and Core state-only tokens separately serve material
publication and failure checkpointing. Host runtime preparation receives read-only
Core source credentials; the renderer container receives none. Dry runs mint
none of these tokens. Default post-job revocation remains enabled for action-minted
tokens; Rust-minted tokens expire at GitHub's returned one-hour deadline.

An unsuccessful projection apply preserves its original step failure and the
workflow reports it again after independent recovery and receipt collection.
When staging succeeded, material reconciliation uses the native `--resume-only`
mode after that failure. It reconciles only original durable jobs, retaining
their source/version bindings, provider intents, optimistic fences, host QA and
exact public readback. It never admits a new work/version from a partially
applied projection. A successful apply retains ordinary new admission. Failed
staging, dry runs and cancelled jobs cannot enter this recovery path. Material
progress does not establish that the failed projection recovered.

An explicit `hosted-materials reconcile --resume-only --key KEY` reports the
selected original job separately from the ordinary queue observation. A held
recovery exits unsuccessfully after preserving its bounded reason in stdout,
the step summary and
`WORKSPACE/reconciliation/qa-receipt/selected-reconcile.json`, collected by the
existing `paper-factory-receipts` artifact. This is a reconciliation report,
not a host-QA acceptance or proof receipt. A fresh source-restore deferral takes
precedence over the original frozen failure. Historical published products do
not make a currently held job successful. Success means sources are ready for
the existing host build/QA, or the original job is in published phase at the
current checked template pin and passes the existing public readback in this
call. That selected readback runs once, reusing the existing implementation;
its bounded observation binds the publication commit, checked template and
manifest digest. Frozen waiting/error history is preserved and does not override
a fresh successful readback. A failed or pending readback remains held even if
the phase already says published. No-key scheduled and ordinary
queue reconciliation keep their existing behavior and admission rules.

Explicit selected recovery also passes `--wait-for-readback` to the existing
`hosted-materials publish` caller. After source publication acknowledges its
40-character commit, Rust emits `source_committed=true` and checks that same
original publication through the existing Pages/manifest/product readback.
Only a pending `Ok(false)` result is retried; actual readback errors stop
immediately. The default budget is 40 attempts with 15-second intervals;
`--readback-attempts` (1–40) and `--readback-interval-seconds` (1–15) must be
valid before credentials or publication. Individual requests retain their
existing network bounds. Default publication and ordinary scheduling do not
wait or change their arguments.

The single current report at
`WORKSPACE/reconciliation/qa-receipt/publication-readback.json` is retained by
the existing artifact glob, including pending/error results. Successful
completion requires the actual published phase, original checked template and
matching Pages receipt. Exhausting the wait returns nonzero and preserves the
original pending publication for normal reconciliation. The workflow's failure
route skips host-build reclassification only after Rust acknowledges the
source commit; build failures and publication failures before that acknowledgement
retain their original attention behavior. This wait creates no source commit,
provider operation, proof receipt or credit.

Saved-book recovery may replay an already sealed first versioned publication
archive when its saved base predates that archive. It retains every historical
entry and `source_commit`, adds only the exact validated `paper.json`, `paper.pdf`
and `source.archive` for that version, and requires the resulting history bytes
to match the sealed citation hash. Partial archives and any other history change
remain conflicts. Ordinary publication validation and the complete remote-tree
fence still apply before recovery can proceed.

The final catalog write refreshes its Git state after publishing the paper
repositories and site. An intervening default-branch commit is admitted only
when GitHub confirms that it descends from the original preflight and every
generated catalog path and `publisher.json`, `publish.json` and `production.json`
retain their original type, mode and blob SHA. New code
and documentation are preserved as the write's actual base. Generated changes,
including additions and deletions, changes to those controls, a branch change or rewritten history remain
conflicts. This refresh applies only to the catalog's final checkpoint; other
repositories retain their existing fences. The actual ref update is still
non-forced, and a subsequent race or uncertain write is not retried.

The pinned action's [contract](https://github.com/actions/create-github-app-token/blob/fee1f7d63c2ff003460e3d139729b119787bc349/README.md)
states that installation tokens expire after one hour, as does GitHub's official
[installation-token contract](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app).
Its `token` output is a
credential, not a renewing client; expiration is saved privately for post-job
revocation and is not an action output. These phase boundaries prevent earlier
apply/readback/curation/render work from aging the next caller's token. The
projection client additionally renews inside apply. A failed renewal stops before
the next publication request. A write returning 401, or disconnecting with an
uncertain outcome, retains its original error and is never refreshed and replayed.
Existing partial receipts, optimistic non-force refs, saved-job resume-only
recovery and the workflow timeout remain authoritative. Focused native HTTP tests
exercise an 85-minute clock advance, expiry-boundary refresh, both permission
profiles, JWT signature verification and failure handling. They do not establish
that a repaired hosted publication has run; deployment/readback remains caller-owned.

Install `mathesis-papers-publisher` on **all repositories** in the organization,
including future repositories, before enabling publication. Keep
`MATHESIS_APP_ID` in the repository variable and `MATHESIS_APP_PRIVATE_KEY` in
the repository secret. Add **Issues: write** to the App before installation:
the supplied App permissions do not yet include permission to create the
preparation issue. GitHub may require an installation permission update after
changing the App. Organization policy must allow the App to create repositories,
write workflow files and update these repositories' default branches.

## Transferred core repositories

Individual papers, the organization profile and the public Pages repository remain
in `mathesis-papers`. Only these five core repositories have transport routes in
the native client:

| Historical repository | Current repository | Original GitHub ID |
| --- | --- | ---: |
| `mathesis-papers/catalog` | `the-omega-institute/mathesis-catalog` | 1455219990 |
| `mathesis-papers/contribute` | `the-omega-institute/mathesis-contribute` | 1475848738 |
| `mathesis-papers/formalization` | `the-omega-institute/mathesis-formalization` | 1456642364 |
| `mathesis-papers/paper-template` | `the-omega-institute/mathesis-paper-template` | 1455220077 |
| `mathesis-papers/production-state` | `the-omega-institute/mathesis-production-state` | 1464303124 |

Native publication uses the original numeric repository ID after checking its
current full name, private visibility and active state. Production state must
remain private. Saved request bytes, job keys, source URLs, skill pins and proof
identities retain their original values. Public raw/codeload navigation resolves
the same finite set while retaining the exact revision and member path. Private
state is refused by the public reader. Ordinary paper and foreign repository
addresses are unchanged.

The Omega installation must be provisioned separately from the paper installation.
Its native write configuration is `PUBLISHER_CORE_APP_ID`,
`PUBLISHER_CORE_APP_INSTALLATION_ID`, `PUBLISHER_CORE_APP_PRIVATE_KEY` and
`PUBLISHER_CORE_PROFILE`. Profile `state` mints contents write for only
repository `1464303124`. Profile `publisher` mints contents write and pull-requests
read for exactly the five IDs above. Neither profile requests PR, administration,
Pages, Issues, workflows or Actions write. A short-lived static `PUBLISHER_CORE_TOKEN`
is also supported. Core renewal fails before transport and never falls back to a
paper, stale or static token. Template generation verifies the core template,
then uses the separate paper-owner credential to create a paper in
`mathesis-papers`.

Public core GitHub API facts have an independent read-only credential:
`MATHESIS_CORE_SOURCE_TOKEN`, or the renewing
`MATHESIS_CORE_SOURCE_APP_ID`, `MATHESIS_CORE_SOURCE_APP_INSTALLATION_ID` and
`MATHESIS_CORE_SOURCE_APP_PRIVATE_KEY`. That App mint requests contents read for
exactly the four public core IDs and excludes production state. Missing read
configuration permits anonymous public reads; paper-source credentials are never
sent to core repositories. Redirects stay disabled. Raw and codeload fetches stay
anonymous, and all existing source digest checks remain in force.

Workflow callers must pass the appropriate installation step-locally: projection
uses the core publisher profile; delivery checkpoints and
material/whole-paper ledgers use the core state profile; paper creation and paper
material writes keep their paper credential. Source-consuming host steps receive
only the relevant read-only source configuration. No GitHub credential is passed
to a model or renderer container. Core routing does not enable an automation
gate, modify a saved provider operation, or change a mathematical admission rule.

The current upstream-only production run must not call
`curation::propose_maintenance`, which creates a downstream contribution PR.
That legacy path requires a separately authorized Core PR-write capability.
The publisher profile does not provide it, and neither renewal failures nor a
rejected PR request may upgrade permissions or borrow the paper credential.

Provision one private, organization-owned Core App with repository permissions
contents write and pull-requests read, implicit metadata read, no organization
permissions, no webhook events and no user authorization flow. Install it on only
the five repositories above. The same installation supports the narrower state
and public-source token mints. App creation, installation, private-key generation
and repository secret setup are operator steps; Catalog has no App manifest
creation/conversion/bootstrap command. Its native App client only signs JWTs and
mints/renews tokens for an already configured installation.

For workflow provisioning, keep the Core App's numeric ID in a distinct repository
variable such as `MATHESIS_CORE_APP_ID` and its PEM in the corresponding secret
`MATHESIS_CORE_APP_PRIVATE_KEY`; pass the installation ID from the Core token
action's declared output. Map these values only into the native `PUBLISHER_CORE_*`
and read-only `MATHESIS_CORE_SOURCE_APP_*` inputs at their respective callers.
The paper installation's App ID, key and repository scope remain separate.

`publisher.json` pins the exact Mathesis and combined template commits. Publish
those objects before running the workflow. The SDK build uses its checked-in
Rust toolchain and lockfile. The workflow runs SDK tests, builds the release
binary and tests the publisher against a local fake API. `prepare` then:

1. Snapshots all anonymous public Mathesis pages, fetches frozen bytes, renders
   and checks the catalog.
2. Applies the reviewed `publication_selection` policy. `all_eligible` automatically
   includes every current eligible public archive paper, both collected works and
   accepted author papers with exact published-version archive consent. The 39-work
   `publish.json` baseline remains a presence/scope check. Default `allow_list` is
   still supported. Durable mappings are reused without renaming repositories.
3. Fetches mapped repository manifests anonymously from
   `https://papers.trureturing.org/<repo>/mathesis-materials.json`. A 404 means
   no materials yet. An older manifest stays out of the SDK's current-material
   input and is retained separately for historical display and exact readback.
   Its reading, slides, video and request links never count as current products.
   Future versions, malformed data, wrong identity and other non-migration HTTP
   failures abort.
4. Renders and checks again with the proposed mapping and local manifests.
5. Checks out the exact combined template commit, imports its checked-in
   preparation checklist, and fills every new paper offline with `docs/layer-mathesis/mathesis fill`.
   The recorded title is explicitly reused for both edition headings, pending a
   reviewed translation; no translation or reading text is generated. Runs
   `docs/layer-mathesis/mathesis check` and `./tbook check --offline` on each skeleton. The downstream
   legacy-book adapter retains original source bytes inside `manuscript/` and
   writes the required empty visualization registry; the pinned template is unchanged.
6. Writes `factory.json` and `FACTORY.md` beside the checked SDK output, then seals
   all planned publishing bytes and file modes. A failed stage writes
   nothing remotely and does not edit publisher control files.

`apply` verifies the seal, control files and shared repository heads, including
the org site's existing CNAME, before publication. Remote control files are checked again to reject concurrent allow-list/pin changes. For each newly mapped work,
it creates from `paper-template` or detects an existing repository from that
template. A populated paper must match the work identity and contain both
integration manifests; its content is preserved. An unpopulated repository
must have the correct template provenance. It enables Pages with
`build_type=workflow` **before** the initialization commit, so the inherited
Pages probe can deploy that push. It atomically commits the pinned template
and filled skeleton, retaining executable and symlink modes. It opens exactly
one issue titled **Prepare the reading, visualizations and slides**, with the
layer checklist; open, closed and paginated issues are checked to avoid repeats.
It generates no book text, visualizations or slides.

New mappings also receive the pinned native Lean paper harness with an empty
target registry. Before the initial manuscript commit, the publisher authenticates
its App through the signed GitHub `/app` endpoint and installs one repository
ruleset for `main`: the strict **Mathesis paper proof** check from GitHub Actions
(integration `15368`). Only that publisher App and repository administrators may
bypass the rule. Existing mapped papers, classic protections, inherited policies
and owner rulesets are not changed. This does not enable proof auto-merge.

The paper-owned `.mathesis/paper-harness-protection.json` records the exact
bootstrap, App and intended policy before the single settings request. Its Git
ref update must be acknowledged and still be the current HEAD. A lost response
never grants another POST: a later run may only read back the original exact
ruleset, protected branch and effective check. A missing, duplicated or changed
rule requires owner maintenance. A recovered first publication checks original
source bytes, modes and scientific ownership before installing any settings.
An existing populated book without this intent and collection ownership also
requires owner maintenance. A completed intent can recover a lost final mapping
checkpoint by readback while retaining owner-added targets, proofs and notes;
its record is excluded from recurring collection ownership.

The publisher also authenticates the original native bootstrap and its effective
protected `main` before reconciling a repository-local Actions event policy. This
applies only to newly bootstrapped papers and already mapped papers carrying the
same admitted native bootstrap receipt. The policy names exactly
`.github/workflows/paper-proof.yml` and `.github/workflows/paper-publish.yml` and
allows `pull_request_target`, `push`, `workflow_dispatch` and `workflow_run`.
This restores those existing native triggers under GitHub's public-repository
event restrictions; it changes neither workflow bytes nor proof acceptance.

The complete bounded policy inventory includes inherited policies. An exact
existing policy is reported as an observed provider readback without claiming
who created it; unrelated literal-workflow policies are preserved. Inherited,
overlapping stricter, global or unknown policies require owner review. No policy
is edited or deleted. An existing mapped paper retains a bounded `owner_hold`
apply receipt on a cutover failure while other papers and catalog publication
continue; new-bootstrap completion retains its ordinary hard gate. Event policy
authentication checks the exact native workflows, environment and effective
protection independently of later manuscript editions, preserving their original
bootstrap/protection markers and frozen history. A new policy first records the immutable per-paper
`.mathesis/paper-harness-actions-policy.json` intent through the existing Git CAS,
then permits at most one creation request. Uncertain intent or settings responses
permit GET-only recovery, never another POST. The original bootstrap/protection
receipts, manuscript, targets and proof files remain byte-for-byte unchanged.
The existing apply receipt records actual policy identity/body, authenticated
repository identity and exact native workflow hashes; it grants no proof credit.

It then updates only `profile/README.md` in `.github`; the generated org index,
DOI redirects, `.nojekyll` and `CNAME` in `mathesis-papers.github.io`; and catalog
JSON, README, repository mapping and per-work materials in `catalog`. Unrelated
files (including workflows and publisher controls) remain. The org site keeps
its existing Pages publication configuration; its deployed source must be the
default branch root. No commit/ref write occurs when bytes and modes match.
The catalog mapping is committed last, after each paper's issue and Pages setup
succeeded. If a later API call fails, earlier per-repository updates may exist;
there is no cross-repository GitHub transaction. Retry resumes template-only or
already filled repositories and does not create another issue or overwrite
human content. Ref updates are never forced; a concurrent human push causes a
failure and the next run recomputes from fresh heads.

In book mode the publisher preserves existing authored content. Collection
mode refreshes frozen projections with the ownership and version protections
below. Neither mode creates accepted-record repositories, deposits archives,
registers DOIs, writes the Mathesis server or generates research content. The archive index contains
only already published exact-version DOIs and follows `mathesis.archive-index.v1`.
Material output follows the fields documented in the pinned SDK and layer.

The separate native `archive-publications reconcile` stage can produce an archive
for a Mathesis-owned accepted author record before repository allocation. It has
its own step-local Zenodo credential, exact consent/source fences and private
durable receipts. It never produces collected-paper archives on behalf of their
upstream. See [Accepted-paper archives](ACCEPTED_ARCHIVES.md) for the interface,
uncertain-outcome recovery and required publication/index readback. The ordinary
read-only DOI discovery command remains unchanged.

## Local validation

```sh
MATHESIS_CATALOG_BINARY=/absolute/path/to/pinned/mathesis-catalog \
  cargo test --locked
ruby scripts/validate-workflow.rb
bash -n scripts/build-catalog.sh
```

Build the pinned Mathesis SDK first (`scripts/build-catalog.sh <sdk/catalog>`).
The material-queue tests use that real binary; there is no Python policy fallback.

If available, also run `actionlint .github/workflows/publish.yml`. The Ruby
fallback parses YAML, checks the triggers/permissions/action pins, and runs
`bash -n` on every inline run block and shell script. Tests use a loopback fake
GitHub API; they perform no network writes. They cover creation, unchanged
reruns, template-only recovery, issue-failure recovery preserving human edits,
closed/paginated issue deduplication, stale DOI cleanup, executable/symlink
modes, CNAME/unrelated-file preservation, tampering and unrelated-repo refusal,
and preparation failure before publication. An optional seventh integration test
runs the actual SDK snapshot/fetch/render/check and layer fill/check against a
loopback public-API fixture, using a real local paper and template:

```sh
MATHESIS_CATALOG_BINARY=/absolute/path/to/mathesis-catalog \
MATHESIS_TEST_TEMPLATE=/absolute/path/to/combined-template \
MATHESIS_TEST_PAPER=/absolute/path/to/selected-paper \
  cargo test --locked
```

The fixture contains no statement/proof rows and is explicitly a publisher
transport/conversion test, not a substitute research snapshot.

## Publication receipts and readback

The publisher writes per-repository before/after commits and changed-path counts
to an apply receipt outside the sealed stage, including partial failures. The
workflow then anonymously checks each public paper landing and its material
manifest, reading pages and other advertised products. Ordinary collection
publication still checks the prepared landing/manifest and frozen files exactly.

An authored or pending book keeps its root `paper.json`, book mapping, original
PDF/source and all existing products. The ordinary publisher also publishes the
SDK's exact `paper.json`, `paper.pdf` and `source.archive` under `versions/vN/publication/`,
extending the existing collection-history inventory. Earlier projections directly
under `versions/vN/` retain their original identity and paths. Existing version paths are
immutable: different bytes or unowned collisions abort. The book's existing
history hook emits these files; a pending collection receives the same snapshot
under `site/versions/vN/publication/` for its existing Pages copy step. No renderer, authoring
operation or workflow is added.

Current manuscript version and material version are independent identities.
Readback requires every current snapshot file to equal its sealed publication
expectation both in Git and on the anonymous site. Ordinarily that expectation
is the SDK projection. For an already owned snapshot, same-version archive DOI
enrichment retains the original publication metadata bytes, as described below.
Historical material readback requires the
exact observed manifest, an older positive version, the corresponding root paper
identity and original PDF/source hashes, plus reachable advertised products.
A legacy root source declared only as `manuscript/` is a directory reference;
readback does not invent a root archive download. For current materials its
recorded source hash must still equal the current snapshot's source hash, and
the current archive itself must be deployed and match exactly.
It returns no current reading languages for that historical bundle. A missing
or corrupt current snapshot, undeployed files, a changed historical manifest,
or old products relabelled as current all fail. The catalog's existing page and
factory table link the current manuscript separately from explicitly labelled
historical materials; current materials can remain pending.

Same-version DOI attachment does not revise a manuscript. During preparation,
the Rust publisher compares the current SDK metadata to the existing owned
`versions/vN/publication/paper.json`. Only null-to-value changes to `work.doi`
and `work.concept_doi` qualify; every other JSON field must remain exact, and
formatting alone is not an enrichment. The existing Zenodo verifier checks the
exact version DOI, concept relation, title, authors, affiliations, licence and
the actual PDF/source bytes. The existing `archive-index.json` must name that
same work, version and unique DOI. Unsupported registries or conflicting
evidence stop preparation; this is not a general metadata migration.

The stage seal covers the original metadata bytes and their Git/SHA identities,
the unchanged history digest, the fresh projection digest, archive-index digest
and existing DOI verification evidence in the local
`output/papers/<repo>/.mathesis/publication-citation.json` expectation. This file
is stage evidence, not a new publication, queue or credit authority. Apply still
checks all historical files and the original immutable Git identities; it
preserves the publication metadata, PDF, source and unchanged history bytes.
The current DOI remains visible through the existing catalog, factory and
archive-index interfaces. Readback separately checks the original metadata,
both exact binaries in Git and Pages, unchanged history, the published current
archive-index and the actual registry identity/files. Its result distinguishes
the immutable metadata digest from the fresh citation-bearing projection
digest. A DOI string, rerender or newly sealed hash cannot replace history.

The regression fixture `tests/fixtures/publication-doi-enrichment.json.gz`
retains the v6 incident's exact original metadata and reconstructed current
metadata matching run 46562751085's original seal, pinned Git source/history
and authored book bytes, and the checked registry record. It captures selected
owned paths, not the whole runtime. Native integration tests replay ordinary
apply/readback in memory, current guidance preservation, no-op Git transactions
and rejected scientific, attribution, binary, history and citation changes;
they create no public writes, provider operation or proof credit.

Renamed books keep their frozen version snapshots, source, DOI, credit and
request registrations. The existing alias adapter sets `base_url` and the mutable
root `paper.json` repository name to the admitted canonical consumer, updating
only that descriptor's generated ownership hash. It obtains written-proof uses through the admitted
external `tbook requests --json` interface, then reads the canonical issues and
paginated comments. It selects the single source/current repository identity
whose exact marker and exact DOI/source clause occur together in one document
for every use. Valid registrations remain unchanged; missing, split, conflicting
or unsupported identities fail before that book's transaction. No lexical name,
DOI spelling, redirect or alias order establishes registration. Unbadged links
create no written-proof obligation. `site.repo` retains this source/registration
identity, independently of public routing. In particular, the observed Chen
registrations use its historical slug while A320 uses its current slug.
The template owns validation of a root source alias against the hash-verified,
same-work, same-version `versions/vN/publication/paper.json`. The catalog does
not define another alias-validation policy. The completed registration/routing
and Markdown compatibility repair was recorded at template revision
`5cdf555de3c77d55930693454002e3c42b0b3e77`. That historical repair baseline and
its exact replays do not impose a pending template-admission prerequisite on
the current publisher.

`publisher.json.template_commit` currently selects
`a794a7c2bb9f4d45163a5a4ec7cde4d24cfafed9`, the admitted paper-contribution and
guidance template at layer 0.8.2. Ordinary `publisher::prepare` checks out that
revision for apply. `production.json.template_commit` separately remains
`5cdf555de3c77d55930693454002e3c42b0b3e77` for hosted materials.
Hosted `reconcile` passes that production selection to the existing SDK
`adapt_template` policy for a published current-version job; after `resume_build`,
`sources_saved` preparation imports with that pin and `restore_sources` records a separate
source-template adaptation receipt. New preparation uses the same production
pin. Saved `identity.template_commit` (including legacy `88758ae8` identities),
serialized provider request bytes, operation keys, receipts, source archive
hashes, approved recovery records and profiles retain their original values.
Uncertain intents remain under the existing reconciliation policy; a missing
receipt or 404 does not authorize another provider operation.

Paper-owned target discovery, source admission and original proof evidence use
the separate [paper-target contract](PAPER_TARGETS.md). Neither this template
selection nor refreshed participation guides establish target readiness or
whole-paper content completion.

The template's private Rust parser adapter adds blank Div boundaries only to
Pandoc's in-memory input, preserving original book and mapping bytes. Pandoc
continues to read the AST; exact claim, GID, written-proof and source checks
remain mandatory. The admitted external `tbook requests --json` call used by
registration runs on the publisher host with Python >=3.11 and its standard
library alone. It neither invokes Pandoc nor requires renderer dependencies,
credentials or an install. Rust's `registration::resolve` owns selection from
that tool's inventory and the canonical marker/source evidence; the supplied
external parser is not a Mathesis-owned Python control pipeline. Full native
book checking still uses the existing Pandoc executable supplied by the
renderer's tbook dependencies; local parser
and registration replays do not replace online consistency or Pages checks.

The native materials emitter independently validates `site.base_url` against
that existing publication authority, and emits canonical repository, reading,
media and download URLs. Its input manifest still retains the configured
`site.repo`. The ordinary upstream online consistency/Pages gates remain
required; native offline checks and the hermetic class fixture are insufficient
to establish live publication or anonymous material availability.

The ordinary layer updater receives `--to` with the selected publisher template
revision. The historical `5cdf555de3c77d55930693454002e3c42b0b3e77` repair
exercised a changed managed manifest while the native version remained 0.8.0;
the current publisher selection is layer 0.8.2. The existing three-way ownership
preview and native hook recognizer still run.
Local managed edits remain conflicts. No forced update or version substitution
is used. The opt-in regression
`actual_native_consumers_upgrade_same_version_through_ordinary_publisher`
replays captured A320, Chen and current native AKS trees through ordinary apply
and the native site adapter, then checks retry stability and ownership refusal.
Set `MATHESIS_NATIVE_CONSUMER_INPUTS`, `MATHESIS_NATIVE_TEMPLATE` and a matching
`MATHESIS_LAYER_BIN`; the test records the required public commits. It uses
in-memory Git effects and the existing built-site manifest interface, so it
does not render or deploy books or register canonical issues.

Run `cargo test --locked --test native_flows ordinary_publication_` for the
hermetic class regression (no-alias book, renamed book, pending collection and
another version pair), and `successive_collection_versions_` for the existing
history ownership regression. The opt-in incident replay is
`MATHESIS_CURRENT_PUBLICATION_INPUTS=/path/to/captured-inputs cargo test --locked
--test native_flows actual_three_current_publications_ -- --ignored --nocapture`.
Its directory holds the three exact-version public API details and frozen files,
the old repositories at recorded commits, observed public manifests/products,
and the admitted SDK's checked three-work `output/`, with `mapping.json`,
`plan.json`, `urls.json` and per-work provenance. This replay checks source archive
roundtrips through `legacy_projection`, factory/apply/readback and retry
preservation. Git/Pages effects stay in memory; it does not establish deployment.

The checked inventory, seal, plan, publication receipts and live check report are
retained as workflow artifacts for 30 days. `factory.json` and `FACTORY.md` are
also published in this repository for maintenance: they distinguish missing DOI,
bilingual reading, missing exact targets, open proof targets and actual public
receipts. Repository publication itself confers no mathematical proof or credit.

Failed native apply reports also retain an additive `error` string beside the
original per-repository receipts (`null` on success). GitHub HTTP failures include
the request-body digest, bounded response-prefix digest, request ID, numeric
rate-limit/retry headers and up to four validation errors from fixed
resource/field/code vocabularies. Only recognized fixed messages are printed;
other messages are represented by digests. Raw response bodies, custom messages,
arbitrary fields and credential headers are excluded. A 422 still stops apply
without retrying the tree request or advancing that repository's commit/ref.

Production run `46306578131` at catalog `c68ec495339b23373accaba9b3a4c8d9f17c37bc`
lost the response details for a tree POST to `palindromic-density`. Its preserved
artifact SHA-256 is
`8fc13ec6cfee8f5cb86d9d79ece4ef4748d2f10b024a04084b2184c9d126968d`.
All 39 staged paper files were subsequently reconstructed and checked against
that artifact's seal. Applying the existing frozen-file preservation produced
five ordinary blob updates and one owned legacy-file deletion, against tree
`212d7d2f43e4ee8d2c4d2549f129a63626c097f4`. All five blobs already existed.
One authorized OAuth tree POST accepted the exact reconstructed request
(SHA-256 `2305fefa15faa18cfb4bef7665746f93d028a137b220a2065e95d1a510db8322`)
with HTTP 201, producing unreferenced tree
`21c60a27668eee7601d8c666d736c288adfa3776`. All intended entries and all 17
existing frozen entries matched; `main` remained
`ba900549f99e34fb42ce44bb24e8a4b0116952e5` before and after. The public request
fixture in `tests/fixtures/publication-tree-request.json` records that payload.
The fixture error responses exercise diagnostic retention and privacy; they do
not establish why the installation-token request originally returned 422.

Recovery remains owned by the ordinary serialized publisher. Preserve the
original failed artifact and partial receipts; after review and the existing
gates, resume through the existing workflow and fresh optimistic heads. Check
that previously completed receipts remain recoverable, the failed paper's
frozen hashes and unowned files survive, and the resumed apply completes.
Then require the previously skipped hosted-material reconciliation, rendering,
publication and anonymous readback evidence. If the installation returns 422
again, retain its new sanitized error and matching sealed inputs for diagnosis;
neither the OAuth tree acceptance nor a local diagnostic test establishes
successful production recovery.

An unchanged paper has the same content-based generation identity even when the
overall snapshot time changes, so it produces no paper commit or Pages rebuild.
Catalog/profile snapshot dates still advance. Recover failed runs using the same
workflow; no force pushes or manual recreation are needed. A human edit to a
managed file requires review rather than being overwritten.

## Formalization content projection

The updated SDK also emits `output/formalization/`. Prepare runs the SDK's
complete native output check (including formalization),
requires schema `mathesis.formalization-repository.v1`, and seals its files with
the same stage. The profile and org index link `mathesis-papers/formalization`.
A paper mapping cannot use that reserved name.

Apply requires that repository to **already exist**, public and active. Its
head is read with the other shared destinations before any write. This publisher
does not create it. The existing sync mechanism uses a single non-forced ref
update per changed repository and makes no commit for an unchanged tree. It
manages the generated root JSON/Markdown/Lake files, `.gitignore`,
`.mathesis/generated.json`, `.github/workflows/check.yml`, the two generated
scripts, the SDK's exact `tools/projection/{Cargo.toml,Cargo.lock,src/lib.rs,src/main.rs}`
sources, and `targets/`, `curated/`, `proofs/`, `disproofs/`, `index/`,
`environment/` and `ci/mathlib/`. Other files and workflows remain intact.
The projection crate's build cache and other `tools/` paths are unowned.
Prepare and sealed apply share the generated-output guard: new Python files
are refused, while old owned Python paths remain eligible for retirement.
Stale generated files in those namespaces are removed. An apply failure resumes
on retry, under the existing organization-wide workflow concurrency.

Mathesis remains the authority; the content repository is a projection. Exact
sources and original verifier receipts are copied, and the public leaderboards
are displayed without locally computing credit. CI checks integrity and compiles
compatible target propositions with pinned Mathlib; it does not rebuild the
prepared library, compile proof/disproof bundles or replace the independent
Mathesis verifier. See the source checkout's `docs/FORMALIZATION_REPOSITORY.md`.

`publisher.json` pins the Mathesis commit whose `sdk/catalog` renders the
formalization tree. A pin older than that renderer fails formalization staging
before any authenticated write.

Local verification also covers formalization sync, unchanged reruns, stale
source cleanup, preserved unrelated files/workflows, stage tampering and missing
or private formalization repositories failing before any write.

## Independent collection of the existing corpus

`paper_publication: "collection"` in `publisher.json` publishes already public,
CC-BY-4.0 collected papers and exactly consented accepted author papers directly.
The automatic eligibility policy extends the reviewed 39-work baseline to newly
arriving public archive papers. `book_works` preserves the existing Chen–Chen
reading project; its authored content and publication workflow remain intact.
New collection repositories still originate from `paper-template`, but their
first publisher commit contains only the frozen paper projection, public
reading pages, versioned originals and a small static Pages workflow. They do
not wait for book conversion, statement comparisons, CMA or proof jobs.

Before any writes, prepare reads each exact public version anonymously and
checks its work/version against the SDK projection. Only existing English and
Chinese explanations are copied. Missing exposition leaves the abstract and
paper available, without an invented reading. Static pages expose authors,
abstract, PDF, source, citation, an existing DOI and pinned Lean source when
available. The material manifest advertises only actual readings. The regular
publisher discovers these manifests after Pages deployment.

The `.mathesis/collection.json` ownership marker binds generated paths to
SHA-256 values and Git blobs. An existing collection is refreshed only when
its generated files still match the previous ownership inventory. Human edits
cause an explicit conflict; unrelated files are preserved. Old `versions/vN/`
directories are retained when the current version advances. A populated book
without this marker is never converted or overwritten. New and updated
collections use the same stage seal and non-forced commit/ref transactions.
Collection creates no review, proof receipt or leaderboard credit, and needs
no Issues permission. The original book publication mode remains available.

The local `scripts/catalog-control plan-content` planner reuses these collected English and
Chinese readings without requiring a second authored book. Reuse requires
the same paper version, collection ownership hashes and matching built pages;
edited, unowned or stale files fail validation. A missing language still needs
preparation. Derived slides and video input keys include the reading hashes,
so refreshed explanations invalidate their earlier inputs. This is content
readiness planning, not a quality assessment, model scheduler or proof check;
it does not invoke CMA or change any queued proof work.

## Paper repository names and address migration

The opt-in Rust `repository_naming: "doi-title-v1"` mode allocates
`10.5281-zenodo.CONCEPT_ID-readable-title-words` for a newly mapped paper. The
stable DOI comes first. For example,
the synthetic title “Rényi's bound: A / B — an exact result” and verified
concept ID 100 produce `10.5281-zenodo.100-renyi-s-bound-a-b-an-exact-result`.
Unicode compatibility decomposition retains ASCII letters/digits and removes
combining accents; punctuation and other scripts separate words. The title
portion is shortened at a word boundary where possible to fit GitHub's existing
100-byte ASCII name limit, retaining the whole stable identifier. A title with
no supported words requires an admitted readable Latin title; no hash or
invented translated title substitutes for it.

`publish prepare` obtains the identifier through the existing read-only
`doi::discover`/`verify_record` adapter against the first SDK projection. It
checks exact manuscript version, title, authors/affiliations, licence, concept
relation and both frozen artifact hashes. It saves the fresh report in the
sealed stage's `repository-naming-evidence.json`. `plan_repositories` requires
that report's work/title/version/catalog DOI and both artifact hashes/sizes to
match the selected work. Catalog metadata alone does not establish a verified
identifier. The planner uses the concept ID, never the version record ID.
The DOI adapter also accepts an exact declared `version_label`, such as `v1.0`
for numeric edition 1, when the unique matching source-history edition declares
the same label and both its artifact descriptors and the current work's match
the frozen files. Declared archive DOIs must agree with the registry. A label
alone cannot verify a deposit; absent, conflicting or stale bindings fail.
Labels are never inferred or normalized, and numeric versions retain their
existing comparison. Work/version identity and rendered labels stay with the
source model and renderer.
An existing catalog concept DOI, when present, must agree with the verifier.
Different titles for the same newly allocated concept, retained concept names,
case-insensitive name collisions and alias collisions fail rather than receive
order-dependent suffixes. Collision checks recognize the DOI-only name, the
DOI-first prefix and the former unreleased title-first suffix. The unreleased
`title-zenodo-v1` configuration is superseded and rejected. Arbitrary retained
names without concept metadata
cannot establish distinct deposit identity; reconcile that inventory before
cutover.

The durable `repositories.json` mapping remains authoritative after allocation.
It is retained byte-for-byte as a value across ordinary title edits, versions
and naming-mode changes, without fresh DOI lookup for that work. A missing or
unverifiable Zenodo concept, including a non-Zenodo-only DOI, stops new-name
allocation with an upstream DOI gap. A retained mapping remains supported;
legacy `slug`, `objectid-v1` and `doi-v1` behavior remains available. This consumer
neither deposits records nor treats a DOI-shaped string as verification.

Production selects `doi-title-v1` for newly allocated repositories. Existing
entries in `repositories.json` retain their current addresses. Migrating a
retained name uses the existing alias/relocation/redirect path and the protected
owner continuity admission described below; changing this allocation mode does
not rename a repository or rewrite its paper, proof or credit identities.

### Historical address adapter

`repository_naming: "doi-v1"` names new repositories after the paper's concept
DOI (the identifier shared by its versions), falling back to its version DOI.
For example, `10.5281/zenodo.23884900` becomes
`10.5281-zenodo.23884900`. The complete DOI remains unchanged in citations.
Papers without a DOI use their readable work name. Unsafe characters are
replaced with hyphens; collisions and invalid DOI values stop preparation.
A durable mapping is retained when subsequent versions are published.

The earlier reviewed mapping migrated 39 existing repositories in place: 37 use
DOIs, and the two without DOIs use their work names. `repository_aliases` in
`publisher.json` records each earlier address. Repository renaming preserves
Git history, issues, authorship and GitHub redirects. The publisher refuses to
create a second repository if an expected rename is not complete. It accepts
an earlier name in paper metadata only for the explicitly recorded same work.

Public material manifests from the previous address are checked and their
address prefixes adapted to the new repository; reading, slides and
visualization paths are preserved. The organization site publishes redirects
for old landing/reading addresses, preserves old direct PDF downloads, and
handles other old nested paths through its 404 page. GitHub Pages does not
provide server redirects on repository rename, so browser redirects are explicit.

Collection updates keep original version snapshots byte-for-byte, even when
the current address changes. Authored books retain their original registration
keys, which GitHub redirects to the same renamed repository. Their mutable root
descriptor follows the authenticated current repository; the native checker
binds historical registration to the hash-verified same-version snapshot.
Their public
`site.base_url` uses the DOI address. Their legacy material identities are
adapted through the same explicit alias mapping; the existing book contract
and upstream request registrations remain valid. The generated README navigation
uses the DOI address while its frozen catalog prefix is preserved. Chapters, figures, slides, proofs,
Lean evidence, source files and PDFs are preserved. Other user edits remain
protected by the existing ownership checks.

### Migration boundaries, historical baseline and live status

The older adapter establishes navigation and legacy book compatibility. The
newer identity contracts have separate boundaries:

- `paper_targets::inspect` and the `publish apply` pre-write guard consume the
  owning authenticated repository-location adapter described in
  [paper targets](PAPER_TARGETS.md). Ordinary origins remain exact-name strict;
  enrolled locations require the exact current provider ID/revision, installed
  continuity and protected owner admission. Registry/source/proof/receipt identity
  stays original. Current provider URLs are read separately from original evidence.
- The owning continuity contract was introduced at Core revision
  `d3492278e7e9d5aaf7df49c0dd8953dc833aae5e`, including its admitted URL boundary.
  The live `publisher.json` Core pin on 2026-12-04 is
  `7eccaaf39cfc136b7ac516f7017cc637c55c3c5f`. The publish workflow supplies the scoped source
  token and source App renewal inputs to both staging and apply. Single-target
  and whole-paper new intake resolve requested/original navigation before
  authenticating exact installed continuity and normalizing to the immutable
  registry origin; enrollment before physical rename is supported. Saved plans,
  provider operations and receipts retain their original bytes. The d349
  owning-adapter/history opt-ins passed in native CI
  [46725353355](https://github.com/mathesis-papers/catalog/actions/runs/46725353355)
  and [46725240310](https://github.com/mathesis-papers/catalog/actions/runs/46725240310),
  with both ignored tests selected explicitly. Live caller and post-enrollment
  elaboration evidence is recorded in [paper targets](PAPER_TARGETS.md#live-continuity-status-on-2026-12-04).
- `publisher/citation.rs::compatibility` now handles the catalog-owned
  same-version address boundary through the existing sealed expectation at
  `.mathesis/publication-citation.json`. It requires the old name in this
  work's explicit `repository_aliases`, the destination in the sealed plan's
  mapping, collision-free aliases, and exact equality of all remaining
  metadata. It separately checks both frozen binaries and the original
  history-owned metadata hash. The adapter returns the **original bytes** to
  `publication_snapshot`; it never rewrites `versions/vN/publication/paper.json`,
  history, root scientific metadata or proof records. The plan's authorization
  is rechecked when the expectation is consumed. An address-only expectation
  uses `mathesis.publication-navigation.v1`, reports navigation separately from
  verified citation, and makes no new DOI claim. Simultaneous absent-DOI
  enrichment still requires the existing registry/artifact verifier and archive
  index binding. A plain renamed SDK projection without that expectation still
  fails. Matching aliases alone cannot establish identity: work, version,
  scientific/source/proof/attribution metadata, artifact bytes and history must
  also agree. Physical GitHub repository-ID continuity remains a caller gate.
- An archive's explicit `repository_url` takes precedence over the catalog
  mapping during paper-target discovery. The existing scoped navigation reader
  resolves actual metadata and current raw source for all owners, including an
  external archive's original address after rename. The exact archive
  association must belong to the authenticated origin or admitted destination;
  changing only the generated mapping cannot migrate it.
  Saved provider operations, bootstraps, source-tree/publication intents and
  receipts retain their original repository and exact request bytes. A naming
  policy change does not authorize rewriting or restarting them.

At the finite implementation base `01aed9f`, all **266** durable mappings have a
matching work row, distinct names ignoring case, and a factory entry: **203**
paper-mode entries and **63** authored books. **257** now declare Zenodo concepts
and **9** do not. These are metadata counts, not fresh deposit verification or
266 rename approvals. All mappings were unchanged at that baseline. The four paper-owned
targets belonged to `mathesis-papers/hanna-a381355` (three ready) and
`mathesis-papers/mccormack-zelinsky-2023-question-38` (one verified, one original
proof). Both required a supported identity migration before renaming. The archive
also explicitly associated `human-in-the-loop-automated-research` with its slug
repository while its generated mapping used a DOI name. The baseline required
both addresses to be inventoried before selecting its destination. These observations are local snapshot facts,
not a claim about current live remote state.

The earlier `1d2aaf9` snapshot's **12** missing-concept works remain explicitly
accounted for. Nine still lack a declared concept at `01aed9f`:
`aks2610-twin-free-theta-separation`,
`graffeo-gubbiotti-remark77-generic-nambu-cremona`,
`granvik-2024-a292273-real-part`, `hagele-2026-refined-bmv-33-all-dimensions`,
`hagele-2026-refined-bmv-84-all-dimensions`,
`he-tubbenhauer-2025-null-tensor-summand`, `kurk396563`, `kurkov-a248667`, and
`manna-mandal-tura-2026-cograph-distance-left-gap`. The other three now declare
concepts: `bohac-2025-qram-count-statistic-insufficiency` declares
`10.5281/zenodo.24695147`, `hanna-a181080-integrality` declares
`10.5281/zenodo.24407817`, and `hardin-barker-a209723-edge-differences` declares
`10.5281/zenodo.23903300`. Each still needs fresh exact-artifact verification
before a new migration name is admitted. Their retained mappings
remain usable; this observation establishes neither absence of a deposit nor
authority to invent one. In particular, the existing captured Hardin–Barker
citation test already shows why stale catalog absence cannot settle registry
existence.

The original cutover checklist at this historical baseline recorded the
following prerequisites for future migrations.

1. Ordinary publisher `46600081609` succeeded. Its successor `46618157279`
   was reported pending or active at the baseline. Future migrations require
   the active publisher to reach a verified safe terminal boundary before
   changing sources, mappings or resources. Check durable active/recoverable provider operations
   at that boundary and retain their exact identities/receipts. The original
   implementation left both runs under caller control.
2. Obtain current exact artifacts, fresh verified concept identities and the
   complete physical repository/alias inventory, including explicit archive
   associations. Reconcile missing/non-Zenodo identities through the existing
   upstream DOI owner; retain supported mappings until then. Use
   `plan_repositories` for candidate names without deleting the durable mapping
   used by production. Reconcile concept/name/alias collisions before applying.
3. Use the admitted Core/harness repository-location contract,
   then run the catalog consumer's remaining native/remote gates and actual provider checks
   described in [paper targets](PAPER_TARGETS.md). The consumer implementation
   authenticates through `paper-location`; an alias string or serialized packet
   supplied by a contributor never grants continuity. Validate real
   post-enrollment elaboration at the active registry revision, original source
   admission, unchanged historical target/proof/environment bytes, original
   receipts/provider operations and credit readback. Supply the existing scoped
   fact-reader capability at migrated prewrite. The integrated intake resolver
   authenticates requested/original navigation without rewriting saved plans,
   the registry or original source packets. At the baseline, `hanna-a381355`
   and `mccormack-zelinsky-2023-question-38` retained their physical names
   pending these gates. Legacy book helper
   success establishes no paper migration acceptance.
4. After those gates, review one same-repository mapping/alias change preserving
   all earlier aliases and record provider repository IDs before/after physical
   renames. Never create replacements. Exercise collection, authored-book and
   paper-owned-proof cases, repeat/recovery and failure behavior through the
   ordinary publisher. Verify old GitHub and Pages paths (including nested
   readings/assets/PDFs, query/hash), current Mathesis links, exact feed/receipt
   bytes and contribution deduplication/credit before global cutover. Use the
   existing redirects; GitHub's repository redirect alone does not cover Pages.
5. Run the existing native CI gates, then switch naming config and mapping only
   in the caller's separately authorized cutover. Local ordinary caller
   regressions cover pre-rename enrollment, external old-address navigation,
   repeated reads and failure recovery. The admitted owning-adapter/history
   opt-ins passed in the native CI runs linked above; captured provider execution
   does not replace the actual live cutover and final behavior gates.
   The original implementation ended before the physical renames and mapping
   update.

On 2026-12-04, live readback confirmed both physical renames and corresponding
catalog mappings and aliases with the original provider IDs, stable registry
origins and original McCormack receipt and contributor attribution. The public
feed and Core exposed six ready Hanna targets and one verified McCormack target
with genuine post-enrollment elaboration records. Existing landing pages and
alias PDFs remained accessible. The fresh Hanna Pages build is still held by
the native template's routing-versus-registry-origin check. See the exact
[repository and receipt identities](PAPER_TARGETS.md#live-continuity-status-on-2026-12-04)
and [failed Pages run](https://github.com/mathesis-papers/hanna-a381355/actions/runs/47140950521).
The existing publisher and source-authority gates continue to govern fresh
publication, deployment readback and repeated recovery.

# Operational contribution guidance on existing papers

An authored paper's scientific root and historical versions stay frozen when
only contribution instructions change. Ordinary `publish apply` checks the
current SDK's README contribution section and `CONTRIBUTING.md` against the
reviewed output in `controls/guidance/`, verifies the installed publisher
inventory and every owned input's bytes, and updates only these two guides and
their `.mathesis/generated.json` hashes. It preserves the README's title,
abstract, citations, version, statement table and appended native book guide.
The current SDK projection may describe a newer manuscript; none of that
scientific README content replaces the selected root edition. Existing Git
optimistic-ref fencing, stage seals, partial receipts and retries still apply.

The admitted guide bytes were rendered by the corrected SDK, compiled offline
once with one job. `controls/guidance/producer.json` records its renderer and
binary SHA-256. A different producer policy requires reviewing new output in
that directory. An old SDK projection, unknown contribution section, missing
inventory, changed owned bytes or changed modes fails before the book's
transaction. This is a finite transition from the recorded legacy SDK guide,
not a facility to adopt arbitrary owner-edited guide bytes.

Owners can prepare the same checked transition directly, without manuscript
rendering, CMA, another model, a new scientific version or a DOI:

```sh
mathesis-catalog-control guidance plan \
  --root /path/to/clean/paper-owner-checkout \
  --output /path/outside/the/checkout/guide-patch
```

This native command reads the committed tree of a clean checkout, invokes the
same planner as publication, and writes `plan.json` plus the changed files under
`files/`. It does not modify the checkout or publish anything. The plan binds the
exact base commit and before/after file identities; the owner applies all three
files together through their existing reviewed maintenance process, after
checking that base. Never reset hashes by hand to bypass a refusal. An optional
`--projection /path/to/current-sdk-output/papers/REPO` additionally checks actual
rendered output. Without it the command uses the already reviewed producer bytes.

The current source regressions capture Hanna at
`cabdbe110aaebdf62c0054cbdcc53650f12a2826` and McCormack–Zelinsky at
`15dca6f308c910298382eb631f428d19f4c9eac7` in
`tests/fixtures/owned-guidance.json.gz`. They check all untouched captured
science, proof, environment, workflow, book and history bytes, a newer-current
projection against an older selected root, edited-input refusal, unknown-policy
refusal and no-op retry. The ordinary caller test uses the real authored Hanna
data with layer machinery omitted; existing native runtime tests cover that
separate boundary. No hosted acceptance is claimed by these local tests.

```sh
cargo test --offline --locked --test guidance
# With clean real owner inputs, exercise the actual executable as well:
MATHESIS_GUIDANCE_OWNERS=/path/to/hanna:/path/to/mccormack \
  cargo test --offline --locked --test guidance native_owner_entrypoint \
  -- --ignored --test-threads=1
```
