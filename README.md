# Mathesis catalog

This catalog is generated from public Mathesis records at snapshot time `2026-12-02T04:53:08.940522759Z`. It contains 266 public papers and 1706 registered statements. The organization is `mathesis-papers`.

The source authority is Mathesis; GitHub repositories are projections. See the profile for scope and counting rules.

## Deliver a waiting formalization to Lean4Human

The native Catalog control prepares one public, independently source-audited, waiting target from `paper-targets-index.json` and its current archival record. It checks the live public edition, archive digest and exact manuscript member, source repository registry, target bytes, original proposal/audit and protected owner evidence, and independently checked environment pins. The initial export uses explicit CC BY 4.0 collected sources. Existing proof and credit records remain attached to their original target.

The receiver contract is `mathesis.source-delivery.v1` in [Lean4Human PR #38](https://github.com/the-omega-institute/lean4human/pull/38). Configure a dedicated authorized NyxID producer subject and a service definition UUID plus its specific organization connection UUID. The state directory must be persistent, owned by the sender, and outside generated catalog output. Use the `mathesis-catalog-control` native binary.

```
mathesis-catalog-control lean4human-delivery prepare \
  --root CATALOG_CHECKOUT --state-dir DELIVERY_STATE \
  --identity OWNER/REPO/TARGET --service-id SERVICE_UUID \
  --connection-id CONNECTION_UUID
mathesis-catalog-control lean4human-delivery status \
  --root CATALOG_CHECKOUT --state-dir DELIVERY_STATE --key EXTERNAL_KEY
mathesis-catalog-control lean4human-delivery resume --apply \
  --root CATALOG_CHECKOUT --state-dir DELIVERY_STATE --key EXTERNAL_KEY
```

For `status` and `resume`, provide the dedicated NyxID service account client ID in `MATHESIS_LEAN4HUMAN_NYXID_CLIENT_ID` and client secret in `MATHESIS_LEAN4HUMAN_NYXID_CLIENT_SECRET`. The native control requests the `proxy` scope through NyxID’s client-credentials grant and renews its in-memory access token before expiry. Existing manual callers may supply `MATHESIS_LEAN4HUMAN_NYXID_TOKEN` when neither machine credential is configured. Partial machine configuration or failed renewal stops delivery. Prepare writes the immutable request bytes and destination IDs before any external effect. Resume reads the original identity first, submits only the saved bytes if missing, and resumes the receiving repository's preparation using the existing number. An uncertain response leaves the original key and request available for reconciliation. It repeats recovery only while current source evidence agrees with the saved request. Status reads the accepted key even when the source has since advanced. Exact response bytes are stored by SHA-256, and subsequent responses must retain the accepted number, provider repository ID, admitted target, and previously observed checked evidence.

A queued or preparing delivery remains awaiting native receiving admission. The exact destination target and its owner merge and independent elaboration are checked before readiness is recorded. The receiver's verified outcomes are retained as evidence for separate Mathesis validation, deduplication and credit. Current publication, contribution and ranking routes require their own coordinated cutover and source withdrawal reconciliation.

The hourly publisher calls `lean4human-delivery reconcile --apply` after publishing a checked stage and successful exact public readback when `MATHESIS_LEAN4HUMAN_AUTOMATION=enabled`. Set the repository variables `MATHESIS_LEAN4HUMAN_SERVICE_ID`, `MATHESIS_LEAN4HUMAN_CONNECTION_ID`, `MATHESIS_LEAN4HUMAN_NYXID_CLIENT_ID`, and the dedicated secret `MATHESIS_LEAN4HUMAN_NYXID_CLIENT_SECRET`. The existing App receives only `production-state` contents write for this operation. Every request, state and raw receiver receipt persists in `lean4human/<external-key>/` in the private production-state repository. Git CAS protects checkpoint writes. Each run reconciles the oldest saved deliveries before admitting one new eligible unaliased waiting target. A changed current source is read-only, and a previously delivered claim must undergo explicit supersession before a different version is submitted. The existing paid-material jobs and capacity accounting use their original `jobs/` namespace.
