# Accepted-paper archives

The Catalog owns the archive producer for Mathesis publication submissions. It
uses the public accepted-paper archive projection and the existing private
production-state ledger. Collected papers remain upstream-owned: consume their
published DOI and original receipt, and report an absent DOI without creating a
concept or version on the upstream's behalf.

Run the native producer before allocating a new DOI-and-title repository:

```sh
scripts/catalog-control archive-publications reconcile \
  --output /absolute/run/accepted-archives.json

scripts/catalog-control archive-publications reconcile \
  --output /absolute/run/accepted-archives.json --apply
```

Without `--apply`, this reads public records and plans. With `--apply` but no
`MATHESIS_ZENODO_ACCESS_TOKEN`, missing archives report `configuration_required`;
neither Zenodo mutations nor production-state intents occur. An already published
exact DOI can still be verified without the publication credential. A configured
applying caller additionally needs the existing Core **state** GitHub capability
for `mathesis-production-state`. Never pass this token to Core, a paper repository,
a model, a renderer or a public workflow output. Do not put a token in CLI options
or URLs. The Zenodo token needs `deposit:write` and `deposit:actions`.

The hourly/manual publisher maps the dedicated repository secret
`MATHESIS_ZENODO_ACCESS_TOKEN`, falling back to the historical `ZENODO_TOKEN`
secret, into this one step. Ordinary staging/publication never receives it. The
repository variable `MATHESIS_ACCEPTED_ARCHIVES=enabled` is an additional
activation gate. Keep it disabled until Core's additive canonical
`source.archive` reader is deployed (Core PR #212, compatibility change
`7009c795`). Older ZIP archives remain supported. A raw `.tex`, `.tar.gz` or PDF
upload retains its original bytes under `source.archive`; it is never renamed to
pretend it is a ZIP.

Each archive operation binds the accepted `WP-<year>-NNNN` record, current public
publication version, original PDF/source SHA-256 and byte lengths. It requires the
exact `public-archive-2026-11-12` receipt, its consent time and CC BY 4.0; a licence
alone grants no archive authority. Title, abstract, author names, affiliations and
ORCID values come from the confirmed public record. The producer does not invent
an institution or reconstruct metadata from a model. It checks those fields and
the current version/consent again before publication.

The deposited files are `paper.pdf`, `source.archive` and a small
`mathesis-archive.json` source/consent manifest. The PDF and source are the exact
downloaded bytes. Zenodo metadata additionally carries a stable archive-operation
keyword, a work keyword and the Mathesis paper URL. These identify the original
deposition during recovery; they grant no mathematical verification or credit.

The private ledger saves the request digest and intent **before** each registry
mutation. Bounded response status/digest/size receipts survive retries; rejected
attempts retain their earlier receipts. An interrupted create or publish is
`uncertain`. A later run reads the original draft, keyword search, publication
state and public exact-version record. An empty recovery search does not establish
that creation failed, and never authorizes another create. A definite
validation/auth/rate rejection may retry the same request; draft metadata and
bucket PUTs may recover idempotently with exact-byte readback.

For a new version, a saved intent and inherited parent keywords are insufficient
to claim a draft after a lost response: an unrelated manual draft can look the
same. The exact acknowledged draft ID and mutation receipt are saved together.
Without that identity or the exact new source marker, recovery remains uncertain
and does not replace metadata/files. A pending or uncertain publication also
permits reads only; asynchronous acceptance never races fresh draft writes.

A subsequent manuscript version uses `newversion` on the latest completed
Mathesis-owned archive operation. It keeps that original concept DOI. An unknown
concept, an unfinished earlier operation, changed bytes under the same version,
foreign draft, duplicate deposition or changed consent requires reconciliation.
The producer does not silently create another concept to bypass a problem.
Reusing a legacy exact DOI records a reference-only checkpoint. It grants no
provider ownership; a later edition waits for adoption of the original lineage
instead of creating a second concept simply because no producer intent existed.

Public readback mirrors Core's unique PDF/source file selection and exact size
and SHA checks, in addition to the existing metadata verifier. Producer-created
records must contain exactly the two frozen files and matching source manifest.
The requested record ID, exact/concept DOI, `submitted` and `done` fields must
agree. A source becoming private or superseded prevents fresh registry writes,
while an already published original intent may still settle through read-only
verification of its immutable saved source and receipt.

The output contains per-record states and an ordinary `mathesis.archive-index.v1`
under `archive_index`. Only independently read-back exact public versions enter
that index. Publishing this index through the existing Catalog route lets the
Core archive adapter validate and store the DOI using its established checks;
the Core never needs a Zenodo write credential.

`archive::naming_evidence` joins a completed producer receipt to the frozen SDK
paper and repeats the existing Zenodo metadata/file verifier. A caller may use
that verified evidence for `doi-title-v1` before DataCite indexing catches up.
`archive::merge_index` preserves existing exact-version DOI entries and rejects
replacements. Callers must first revalidate produced entries against the current
frozen projection; a report's status flag is not an admission authority. A
missing collected DOI should defer that repository alone and remain explicit in
the factory report.

`publish prepare --archive-report /absolute/run/accepted-archives.json` consumes
the result before repository naming, then revalidates each produced index row
against the final snapshot and current source/consent. Previously published index
entries are preserved and cannot be replaced. Missing or unconfigured new author
archives and missing upstream-owned collected DOIs appear in
`factory.json.deferred_repositories`; other papers keep publishing. Applying a
saved stage repeats the live checks before repository bootstrap and the Catalog
index commit. A stale source requires a fresh stage.

The native command writes the complete report at `--output` and a whitelisted
`.summary.json` sibling, and prints that summary. It states the actual `apply`
and credential-`configured` booleans and each record's outcome without arbitrary
error text or provider data. A successful stage alone establishes neither token
configuration nor archive publication. The existing `paper-factory-receipts`
artifact retains these pre-stage files and both the original and revalidated
stage reports/summaries even when later publication fails. `factory.json` is the
public repository inventory; credential state remains in operational receipts.
`configured` reports that this process received a credential; registry permission
and publication success are established separately by the recorded outcomes.

No live Zenodo write is exercised by the unit tests. They cover successful exact
publication, unchanged reruns, lost create/publish recovery, invisible uncertain
creation, definite rejection retry, idempotent file recovery, new-version concept
continuity, source/consent changes, absent credentials and real Git-ledger fencing.
Production enablement additionally needs the dedicated credential and actual
published-record/index/API readback.
