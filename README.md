# cloud-platform-events

Shared Rust types for usage reports and versioned message envelopes.

- `InternalUsageReport` carries usage facts and optional admission correlation.
- `admission_id` identifies a reservation; the provider identifier remains separate.
- `AudioTranscription` carries a rounded-up duration in seconds.
- `UsageEnvelope` and `parse_message` provide a versioned envelope and tolerant reader.

## Identifiers and money (v3 schema)

- `ids`: the `NS_*` namespaces and the derivations of `dedupe_id`, `event_id`, `entry_id`,
  `lease_id` and the non-UUID scope ids, plus `pos_cmp`, the only order for queue positions.
- `money`: nano-USD and micro-USD conversions (cost rounds up, capacity floors toward negative
  infinity), meter-line gross, discount and `cost_micro`, in exact integer arithmetic.
- `registry`: closed enums, the numeric code tables (`src_kind`, rejection reasons), `ScopeKind`
  and the `window_id` ranges with `window_kinds`.
- `v3`: the usage and telemetry records (`header` + `payload`), the `admission` object, and the
  shared functions `scopes_for`, `topic_for`, `cell_for` and `usage_partition_key`.
- `balance_change`: the signed change record and `canonical_bytes`, the exact bytes the
  publisher signs (money fields are decimal strings).
- `manifest`: the field allow-list (every field has a class; there is no free-text class) and
  the JSON Schema generated from it, committed as `schema/events-v3.schema.json`. A test
  regenerates it and fails on any difference; `UPDATE_SCHEMA=1 cargo test` rewrites it.

Rollout rule: upgrade consumers (verifiers) before producers. A reader refuses any field it
does not know, so a record with a newer field fails to decode on an older consumer. Decoding
also refuses a JSON object that repeats a key at any depth. `Uuid` is re-exported from the
`uuid` crate; a `uuid` major bump is a breaking change here.

The usage `schema_version` (3) is unrelated to the crate semver. Consumers (ledger, release,
archive) deploy before producers emit v3 records. Golden vectors and wire fixtures are in
`tests/ids_money.rs`, `tests/v3_records.rs` and `tests/fixtures/`.

## Versions

- Usage version 1 (`InternalUsageReport`, `UsageEnvelope`) is unchanged and read as `ParsedMessage::Usage`.
- Usage version 2 (`InternalUsageReportV2`, `UsageEnvelopeV2`) adds a required `inference_id` and
  optional chat completion fields. It is read as `ParsedMessage::UsageV2`. The producer `cloud-api`
  writes it.
- `parse_message` reads versions 1 and 2. Any other version is `ParsedMessage::UnknownVersion`.
- Adding a `ParsedMessage` variant breaks exhaustive matches in callers, which is why this is a
  major release (3.0.0).

## Compatibility

Crate 3.0.0 changes the Rust API: `CURRENT_USAGE_VERSION` is 2, `ParsedMessage` has a new
`UsageV2` variant (so exhaustive matches must handle it), `Producer` has a new `CloudApi`
variant, and `EncodeError` has a new `InvalidField` variant. Version 1 wire bytes, the version 1
types and the version 1 reader are unchanged; a version 1 message still reads as
`ParsedMessage::Usage`. A reader that only knows version 1 reports a version 2 message as
`UnknownVersion`.

The reader checks shape and identifiers, not numeric ranges; the consumer owns range checks.

Chat signatures (`signatures`) are ancillary to the usage record. The reader drops any entry that
is malformed, repeats a `(chat_id, signing_algo)` pair or exceeds the limit of 8, keeps the usage,
and reports the number dropped as `UsageEnvelopeV2::signatures_dropped`. Encoding refuses an invalid
list, so a producer must drop a signature it cannot validate before encoding; billing must never
depend on a signature.

## Validation

Run `cargo test` for round-trip, reader, and duration checks, and
`cargo clippy --all-targets -- -D warnings` for lint validation.
