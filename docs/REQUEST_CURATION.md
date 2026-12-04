# Source-bound request and target preparation

`the-omega-institute/trureturing-requests` owns task IDs, imported GitHub discussion, claims and
completion. The repository remains issue-only. `mathesis-papers/catalog` owns
source adaptation, periodic preparation and the existing private operation ledger.
`mathesis-papers/contribute` owns protected fixed-target admission and proof intake.
Mathesis owns its public presentation and durable, authenticated first-party mathematical discussion. Local comments use server-derived Mathesis profiles, not GitHub identities, and create no task/claim/completion or proof credit. Proof verification, shared-library
admission and original author credit keep their existing independent authorities.
No new service or upstream `trureturing` output is required.

## Register a meaningful request

Use `contracts/formalization-request-v1.schema.json` and run:

```sh
scripts/catalog-control request-curation request --proposal request.json > issue.json
```

The result supplies exact Markdown, title and a prefilled canonical issue URL.
Inspect ALL open and closed canonical issues before registering; retain an existing
ID when the mathematical scope matches. Existing request bodies and historical
markers remain compatible. The contract names source version, actual source-byte
hash, original authors and earlier credit; definitions, domains, quantifiers,
hypotheses, every conclusion and boundary cases; the target's specific use and
what its proof adds; exact reusable evidence, coverage limits and dependencies.
A registration is not a semantic audit, fixed target or proof receipt. A citation
to an original open problem must distinguish a later note's derived result.

## Whole queue, including non-proof requests

```sh
scripts/catalog-control curate-targets --contribute ../contribute --output /tmp/curation
```

This performs anonymous bounded paginated reads of all canonical issues, including
closed IDs, prior-credit requests, verifier requests and proof improvements. It
keeps canonical state separate from preparation. Every record binds
`SHA256(UTF8(issue.title + "\n" + issue.body))`; comments/claims/completion remain
live canonical projections. `curation/index.json` binds every page's SHA-256,
size and count. At most 64 pages of 512 KiB and 10,000 records are accepted.
The index records the actual full-queue count at each read cutoff. Every open,
claimed and historical issue is accounted for; source extraction and supplied
preparation audits remain distinct from admitted Lean targets. Missing
mathematical definitions and specific value remain named gaps. A Lean source URL
never discharges coverage. Exact issue edits invalidate their reading immediately.

Extracted reference links are best-effort navigation hints only. For every
unreviewed formalization request, source verification remains required regardless
of the presence, host, scheme, spelling, nesting or parseability of any locator.
A locator alone establishes neither retrievability nor complete written-source
coverage, and a lexical miss does not establish that a source is absent. The exact
canonical title/body and its digest remain authoritative input; source/credit
text retains supplied locators. A named derived-note location adds instructions
to verify that note separately from the posing article, without inferring which
source is missing. Only the existing host-read bytes, separate correspondence
audit and protected admission path can advance source review.

Every association with an admitted target, including a target whose proof has
already been submitted, also needs its reviewed canonical-input identity.
New targets carry `request_source_digest` from their protected preparation audit.
An older target without that field is **unbound**, never implicitly compatible.
Protected `contribute/source-bindings.json` may add a later source-association
review without changing any admitted target, original review, Solution or
environment bytes. The versioned shape is
`contracts/target-source-bindings-v1.schema.json`. Each entry retains the complete
canonical title/body, its digest, the original admitted revision, hashes of the
whole admitted target record and environment, opened-source hashes/locators, and
an actual scope/boundary/credit review. This records a review of those inputs now;
it does not reconstruct unrecorded historical issue revisions or issue a proof receipt.

The same Rust `mathesis-verifier::source_binding` resolver serves producer
preflight and the public importer. A missing, malformed or mismatched entry
withholds that association with a source-review gap; an edited title/body requires
renewed scope review and cannot acquire the old reading under its new digest.
Claim/comment/assignee/timestamp changes leave the binding unchanged. Both cached
and refreshed imports independently fence even an old retagged inventory.
Historical proof links, credit and receipts stay available with an explicit
preparation gap; they do not label the revised request proof-submitted or ready.
Protected maintenance checks every supplied entry and only permits appending
reviewed bindings, preserving existing evidence. It never automatically hashes
live issues into this file. A fresh hash without the actual source review is not
admission evidence. Revised accepted statements still require a new target.

Fixed-target registry reads use immutable Git blobs, bounded to 32 MiB/2,000
independent targets, instead of the Contents API's 1 MiB inline ceiling. This
retains the existing registry format and proof authority. The whole preparation
inventory uses separate digest-checked pages and contains no duplicate proofs.

The bounded request contract, bilingual-reading checks and complete preparation
source/audit fences are authoritative Rust in the existing
`mathesis-proof-harness::preparation` module. Protected maintenance calls the same
validator as producer preflight. The native catalog control retains source adaptation,
pagination, transport and staging; it delegates `request`, `reading` and `validate`
to `mathesis-proof-harness preparation-check`, with no Python policy fallback.
Build the existing pinned binary and set `MATHESIS_PROOF_HARNESS_BINARY`; the
publisher's existing source-build step now builds/tests it from the same Mathesis
pin as the catalog binary. `MATHESIS_CATALOG_BINARY` still owns material capacity.
Neither transport nor string/excerpt validation establishes semantic truth.

## Automatic preparation and independent review

The hourly publisher invokes `scripts/catalog-control curate-targets --apply` before media admission.
The same `production-state` ledger and existing collection workspace are reused.
Target and material operations share the configured author-process capacity;
there is no additional sandbox or allocation pool. Each run resumes existing
handles, observes completed work and then admits new operations while the shared
`Ledger::admit` capacity reports a free slot, so a batch fills the configured
author-process capacity in one pass instead of one operation per hour. A provider
start failure stops admission for that run after saving state. The exact
source/request/stage owns its identity across control updates. Changed input
fences publication; old operations remain inspectable and are never silently
restarted. Missing provider results do not justify another paid operation.

The first operation prepares `mathesis.target-proposal.v1`. A different saved
operation reads the complete source and produces `mathesis.target-audit.v1`.
Their machine-readable shapes are in `contracts/target-preparation-v1.schema.json`.
Every proposed clause has an exact source excerpt and actual Lean fragment. `reading.en` and `reading.zh` each explain the complete statement, mathematical motivation, proof contribution and source credit; checked readings survive admission and reach the public consumer. The
audit explains each clause's domains/quantifiers, definitions, hypotheses,
conclusion, boundary cases, realizable hypotheses, dependencies, scope and credit.
It must separately argue that the complete source request has no omitted clauses.
A `revise` audit preserves precise gaps and receives no target admission.

The host independently retrieves bounded immutable raw GitHub text sources and
checks their hashes and every excerpt. Other source formats remain a concrete
preparation gap until supported by a tested reader; a model's copied text does not
qualify as host-read evidence. The host validates request and proposal digests and
operation identity. These are evidence fences, not mathematical algorithms.
Only the independent source reading and protected owner's review establish the
semantic judgment. Do not manufacture an audit by filling fields, checking
string lengths, accepting a model boolean, or observing successful elaboration.

Curation and downstream maintenance are separate steps. The scheduled
`curate-targets --apply` run prepares, audits, validates and publishes the
upstream inventory only; it never calls `curation::propose_maintenance` and
reports `maintenance_pr: {"state":"disabled"}`. Its Core App credential uses the
dedicated `curation` profile (`contents:write` on the formalization projection and
the production-state ledger, no pull-request permission). Only an explicit
operator invocation with `--maintenance` builds the protected registry update and
opens the downstream PR described below.

Supported proposals are handed off through a content-addressed maintenance PR.
The existing contribution workflow elaborates the exact proposition with the
pinned toolchain, Mathlib and closed-`Prop` guard. New ready targets require the
full proposal, separate clause-level audit and exact source bytes in
`preparation/<target>/`. Maintainer CODEOWNER review remains required; this
producer cannot merge or approve. Already accepted targets and proofs are immutable.
Ordinary inventory is published directly, atomically and without force to the existing
`mathesis-papers/formalization` projection, under `curation/`. That separate path
is outside the renderer-managed proof/receipt tree and is preserved by ordinary
projection refreshes. The Mathesis consumer reads every page at one exact Git
revision, checks sizes/counts/digests and fences each record against live canonical
issue bytes. It never obtains a fixed target from curation. `contribute/main`
changes only for actual protected target/proof maintenance. Queue-only discoveries
therefore need no statement/proof owner approval and cannot invalidate a proof
plan's exact `identity.base`; `publish-receipt.py` retains its strict base check.
The importer supports existing contribution-resident curation until the first
separate projection publication. New proposals stay preparing in the projection
until protected target admission, even after a supported audit.

Creating a protected contribution PR through `curation::propose_maintenance`
requires separately authorized `pull_requests:write` authority, the explicit
`--maintenance` flag, and must not bypass protection. The current upstream-only
production run does not invoke this path: its Core `curation` profile requests
only `contents:write`.
Neither an authorization failure nor a missing PR may trigger a permission
upgrade or fallback to another credential. Future downstream PR automation needs
an explicit permission decision before activation. Update the catalog's immutable
Mathesis pin and contribution checker's immutable pin only after the corresponding
source commits are admitted. The implementation worker does not change these
operator-owned configuration pins.

## Real next request and remote validation

Request #563 is an admitted fixed target, not an unadmitted next candidate and not a proved result. Its accepted `Target.lean`, proposition/proposal, source audit and source binding remain immutable. A future contribution must prove that exact target through the protected contribution harness; a target elaboration record is not a proof receipt. The reviewed Chinese statement is an editorial reading of that same admitted proposition.

The current source-preparation cohort contains twenty separately audited proposals (requests #565, #570, #827, #841, #839, #581, #622, #590, #552, #78, #843, #844, #845, #846, #848, #849, #554, #274, #275 and #251). At this implementation boundary they are **unelaborated and unadmitted**. I5 must re-read their current canonical bindings, run the actual pinned elaborator, assess the independent whole-source audits and obtain protected owner admission before offering them for proof contributions. A supported source audit alone does not open a target.

For an actual preparing candidate, the caller can seed its existing complete source proposal into a separate hosted audit without another authoring operation:

```sh
scripts/catalog-control curate-targets --contribute ../contribute \
  --output /tmp/curation --audit-proposal /path/to/preparing/proposal.json --apply
```

This checks the live canonical digest and actual source bytes, shares existing
capacity and retains the original reviewer operation on retry. If the existing
slots are occupied it reports that normal wait without allocating another slot. No `audit.json` is fabricated.

Stage and elaborate in the existing prepared Linux proof environment:

```sh
scripts/catalog-control request-curation stage \
  --proposal /path/to/preparing/proposal.json --output /scratch/targets
mathesis-proof-harness elaborate /scratch/targets /opt/lean-workspace /scratch/elaboration.json
```

Run the binary built from the finished Mathesis source under the existing
offline, unprivileged, memory/CPU-bounded contribution container. Reuse its pinned
Mathlib image and source locks. Never install/build Lean or trureturing on the
local implementation machine. The elaborator writes `elaboration.json` only
after all actual compilers and the hidden-parameter guard succeed; it is a target
elaboration record, not semantic admission or proof verification. Existing CI
must rerun against the final maintenance PR and the owner must review the source
audit before merging. Actual proof submissions retain their Comparator, kernel,
NanoDa, receipt, original-author and library-admission requirements.

After admission/deployment, fetch `/api/v1/formalization-requests`, require all
canonical IDs and compare live source digests; inspect ready, preparing and
contributed routes in both interface languages. For request #563, check the
complete coefficient statement, explicit composite/one boundary and exact proof
submission link. A preparation PR, successful model turn or local website test
is not production readback. Provider dispatch, immutable pins, remote Lean,
protected owner admission and deployment are operator obligations in this run.
