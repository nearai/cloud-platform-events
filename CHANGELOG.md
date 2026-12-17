# Changelog

## 3.4.0 - 2026-12-16

Not additive for readers: a 3.3.1 reader refuses a usage record with the new top-level keys and refuses `bi_request`.

Rollout rule: every consumer of usage and telemetry records must run 3.4 before any producer emits 3.4 records.

- `UsageRecord` has optional top-level `occurred_at` and `org_id` beside `header` and
  `payload` (optional now, required in a future major; absent is accepted, null is refused). A 3.4 reader accepts a record with or without them. When present, each must
  equal the header value, or the reader refuses the record (`DecodeError::KeyMismatch`).
  `UsageRecord::new` sets both from the header, so a 3.4 producer always emits them. A later
  major may make them required once every producer is upgraded.
- New flat event type `bi_request` (`schema_version` 1): `event_type`, `schema_version`,
  `event_id`, `occurred_at`, `org_id`, `env`, `producer{service, build}`, then the fields
  of the telemetry payload with the same types and classes. No `header` or `payload`;
  either key is refused as an unknown field. Telemetry v1 is unchanged.
- New `receipt` module: `receipt::validate` checks the structure of a stored inference
  receipt for ECDSA, Ed25519, ML-DSA-65 and ML-DSA-87 (signer kind, field bounds, the signed
  array layout) without changing the signed bytes. The client still verifies the signature.
- New lake row `BookedUsageRow` (not a wire event, no `EventType`). `charged_nano` and
  `credit_split` are final at posting; each `source` is the ledger's numeric credit-source
  code. `validate()` checks every bound of the lake schema, that shares are non-negative, name distinct sources and sum to
  `charged_nano`, and that `charged_nano` is at most `gross_nano`. Its schema is in
  `schema/lake-rows.schema.json`, kept apart from `schema/events-v3.schema.json`.
- `EventType::BiRequest`, `RecordKind::BiRequest` and `Record::BiRequest` added; all three
  enums are `non_exhaustive`.
