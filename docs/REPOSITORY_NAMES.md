# Historical DOI and title names

New repositories already use the verified Zenodo concept DOI followed by readable
title words (`doi-title-v1`). Historical mappings deliberately remain stable until
an owner-operated navigation migration completes. The native
`mathesis-catalog-control repository-names` command performs that migration without
creating another repository, changing manuscript bytes or rewriting proof credit.

Run the existing native gates before using the tool. Use the existing publisher
credential transport; the command neither stores credentials nor creates DOI
deposits. The `--state` file is a frozen, resumable migration plan and `--receipts`
is its recovery journal. Preserve both until the normal publisher and public
readback complete.

```sh
mathesis-catalog-control repository-names prepare --root CATALOG --state PLAN.json
mathesis-catalog-control repository-names redirects --state PLAN.json --output NEW_ALIAS_TREE
```

Preparation reads the catalog's current work/version descriptors, each exact
repository, immutable Git head and original `paper.json`. It uses the existing DOI
verifier to compare Zenodo metadata, authors, affiliations, licence, exact edition,
frozen PDF and original source bytes. Missing or inconsistent DOIs remain explicit
blocked rows with their existing names. Per-work checkpoints avoid redownloading
completed discoveries after an interruption; a changed catalog context needs a
new plan. Proposed names are checked together for namespace collisions.
Original paper metadata may predate DOI registration and contain null DOI fields;
the exact frozen repository PDF and source must still match the verified deposit.
Their original metadata bytes are preserved. A conflicting non-null DOI is held.
An earlier bibliographic title may likewise differ from the current exact-version
Zenodo title. The plan preserves both titles and the original metadata hash;
work identity, version, authors, licence and both actual frozen files must still
agree. The name uses the independently verified current deposit title.
Some book repositories preserve an older root manuscript and store later exact
editions under `versions/vN/publication/`. The migration reads that exact current
edition's `paper.json`, PDF and original source archive when the root is older
or has legacy incomplete descriptors. It pins both the untouched root metadata
and selected edition metadata, and rechecks their bytes before renaming. A
missing edition, changed frozen file or mismatched version remains blocked.
The original public root PDF is pinned separately by hash, byte length and Git
blob identity. Compatibility `paper.pdf` paths retain those original bytes even
when the selected current archive contains a newer PDF. Versioned plans prepared
without this pin must be refreshed before staging aliases or applying renames.
For a snapshot whose DOI is still null, preparation can read a later authoritative
Mathesis archive sidecar at the configured public origin. It requires the same
work, source version, licence and PDF/source hashes and lengths, preserves the
exact public response, then independently verifies the existing Zenodo deposit
through the ordinary verifier. The frozen snapshot and manuscript are untouched.

Empty enrolled Lean registries still have immutable semantic origins. They
require the existing compatible checker and protected owner PR admitting
`lean/repository-continuity.json`. Installed continuity is authenticated through
the owning native `paper-location` adapter and scoped GitHub fact-reader
credential. No empty-registry exception, mapping alias or DOI declaration replaces
that admission. Non-enrolled collection repositories require no synthetic source
admission.

Publish the generated compatibility paths in the existing organization Pages
repository, preserving its unrelated files. The generated tree adds old
root/English/Chinese landing paths and byte-identical PDFs, and extends the
publisher-managed `404.html` with both historical and new aliases so old deep
reading links navigate to the corresponding new path.
Complete that repository's ordinary Pages build before any physical rename.
GitHub repository redirects alone do not preserve project Pages paths.

```sh
mathesis-catalog-control repository-names apply --state PLAN.json --receipts RECEIPTS.json --work WORK --apply
```

Omit `--work` for the native sequential batch, optionally with `--limit 25`.
It resumes only unfinished rows from the same journal and shares one authenticated
immutable compatibility tree. Generated HTML and the already SHA-256-verified
PDF are matched by their exact Git blob identities; the live hub branch is checked
before each rename. Actual current paper identity, source bytes and DOI evidence
remain checked separately for every repository. A changed source, provider error
or new publisher stops the batch with its completed receipts retained.

Apply refuses an active ordinary catalog publisher. It independently rechecks the
DOI evidence, immutable provider ID, exact source head/tree, enrolled origin and
the compatibility source at the successful current Pages build. It writes intent
before PATCH and observes the same provider ID and unchanged Git content afterward.
After a lost response, rerun the exact command with the original plan/journal: it
reads `/repositories/ID` before deciding whether any write remains necessary.
Repository replacement, another destination, source drift and missing admission
fail closed. This operation issues no proof, release, publication or credit.
Run one owner migration at a time. GitHub's rename API has no atomic Git-head CAS;
the command rechecks the ordinary publisher immediately before writing and checks
the unchanged head/tree afterward. A completed rename returning to its old name
requires explicit owner investigation, rather than overwriting the original
receipt. To retry blocked discovery after restoring its actual prerequisite,
use `repository-names retry-blocked` with the same `--root` and `--state` before
publishing aliases or performing any rename. This preserves the prior discovery
in each row's history. A different catalog context requires a new plan. Any
existing journal remains bound to its exact original plan digest.
If another owner task advanced one repository before the first rename, use
`repository-names refresh-work --root CATALOG --state PLAN.json --receipts RECEIPTS.json --work WORK`
before staging the final aliases. The original discovery stays in history;
the selected current head and frozen files are independently checked again.
This action refuses an existing journal and can resume an interrupted discovery
under the same original catalog context.

After every ready row has its observed rename receipt, prepare the reviewed
publisher controls in an isolated catalog checkout:

```sh
mathesis-catalog-control repository-names controls --state PLAN.json --receipts RECEIPTS.json --root CATALOG
```

This updates `repositories.json` and appends the old routes to the existing
`repository_aliases`. It also records the actual provider-ID and source-bound
pre/post observations under `publisher.json.repository_material_locations` for
the native material consumer. That consumer independently authenticates current
navigation, original ancestry and exact frozen inputs while preserving original
job, request, archive and receipt identities. An existing material location cannot
be silently replaced. Each observed rename also retains `original_alias_pdf`,
bound to the original receipt and immutable Git revision. Ordinary publisher
staging fetches these PDFs through the admitted current repository name, checks
their byte lengths, SHA-256 hashes and Git blob identities, and restores the
historical aliases before sealing. Ordinary public readback checks each original
alias PDF as well as the current edition. Archive files are not redownloaded for
alias staging; DOI verification remains an independent migration admission gate.
Enrolled proof identities retain their separate owning
continuity gate. Blocked/owner-admission rows retain their names. Merge through
the ordinary native checks, then run one normal publisher from that revision.
Its source, origin, historical receipt, frozen-file and public-readback checks
remain mandatory. Observe old and new Pages/PDF routes, application paper links,
target identities and original winning proof attribution before cleaning the
temporary aliases tree and completed worktree. Preserve the original plan and
journal as migration evidence.
