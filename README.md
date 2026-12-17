# cloud-platform-events

Shared Rust types for usage reports and versioned message envelopes.

- `InternalUsageReport` carries usage facts and optional admission correlation.
- `admission_id` identifies a reservation; the provider identifier remains separate.
- `AudioTranscription` carries a rounded-up duration in seconds.
- `UsageEnvelope` and `parse_message` provide a versioned envelope and tolerant reader.

## Identifiers and money (v3 schema)

- `ids`: the `NS_*` namespaces and the derivations of `entry_id`, `lease_id`, the non-UUID scope
  ids and the `request_id` of a legacy record, plus `pos_cmp`, the only order for queue
  positions. A record is identified by `(org_id, request_id, attempt)`, `attempt` a `u16` of at
  most 32767 (`MAX_ATTEMPT`); there is no separate event or dedupe id.
- `money`: nano-USD and micro-USD conversions (cost rounds up, capacity floors toward negative
  infinity), meter-line gross, discount and `cost_micro`, in exact integer arithmetic.
- `registry`: closed enums, the numeric code tables (`src_kind`, rejection reasons), `ScopeKind`
  and the `window_id` ranges with `window_kinds`.
- `v3`: the usage, telemetry and signature records (`header` + `payload`), the `admission`
  object, and the shared functions `scopes_for`, `topic_for`, `cell_for`, `usage_partition_key`
  and `signature_partition_key`. The header carries an optional `residency`.
- `admit`: the wire types of `POST /v1/admission/admit` (request, 200 body with `route`
  candidates, denial body, `ErrorCode` with its HTTP status), shared by the caller and the
  server. These bodies ignore unknown fields.
- `balance_change`: the signed change record and `canonical_bytes`, the canonical bytes
  that are signed (money fields are decimal strings).
- `manifest`: the field allow-list (every field has a class; there is no free-text class) and
  the JSON Schema generated from it, committed as `schema/events-v3.schema.json`. A test
  regenerates it and fails on any difference; `UPDATE_SCHEMA=1 cargo test` rewrites it.

Rollout rule: upgrade consumers (verifiers) before producers. A reader refuses any field it
does not know, so a record with a newer field fails to decode on an older consumer. Decoding
also refuses a JSON object that repeats a key at any depth. `Uuid` is re-exported from the
`uuid` crate; a `uuid` major bump is a breaking change here.

The usage `schema_version` (3) is unrelated to the crate semver. Deploy consumers before
producers emit v3 records. Golden vectors and wire fixtures are in
`tests/ids_money.rs`, `tests/v3_records.rs` and `tests/fixtures/`.

## Versions

- Usage version 1 (`InternalUsageReport`, `UsageEnvelope`) is unchanged and read as `ParsedMessage::Usage`.
- Usage version 2 (`InternalUsageReportV2`, `UsageEnvelopeV2`) adds a required `inference_id` and
  optional chat completion fields. It is read as `ParsedMessage::UsageV2`. The producer `cloud-api`
  writes it.
- `parse_message` reads versions 1 and 2. Any other version is `ParsedMessage::UnknownVersion`.
- Usage version 3 is a separate schema (see above) read with `manifest::decode`; it is strict, unlike the tolerant version 1 and 2 reader.
- Adding a `ParsedMessage` variant breaks exhaustive matches in callers, which is why this is a
  major release (3.0.0).

## Compatibility

- 2026-12-02, 3.0.0: `ParsedMessage` gained `UsageV2` and `Producer` gained `CloudApi`, so exhaustive matches must handle them. Version 1 wire bytes and types are unchanged.
- 2026-12-05, 3.3.0: additive to 3.0.0; the v3 identifier, money, registry, record (usage, telemetry, signature, balance change) and manifest modules, and the `admit` wire module. Versions 3.1.0 and 3.2.0 were never tagged. Relative to their drafts, the v3 records dropped `event_id`, `dedupe_id`, `dedupe_kind`, `inference_id` and `response_id`, typed attempts as `u16`, renamed `price_version` to `catalog_version` and `service_tier` to `provider_service_tier`, and gained `reserved_attempt` and `residency`.

- 2026-12-09, 3.3.1: additive to 3.3.0; `admit::Dispatch` gained `fallback_enabled` (default false). A reader of 3.3.0 ignores it; JSON without it reads as false.

- 2026-12-16, 3.4.1: usage records are the 3.3 wire shape again (no top-level `occurred_at` or `org_id`); `bi_request` and `BookedUsageRow` are removed; the `receipt` module is kept. A 3.3 reader accepts 3.4.1 records. 3.4.0: do not use for usage producers.

The current crate version is 3.4.1.

The reader checks shape and identifiers, not numeric ranges; the consumer owns range checks.

Chat signatures (`signatures`) are ancillary to the usage record. The reader drops any entry that
is malformed, repeats a `(chat_id, signing_algo)` pair or exceeds the limit of 8, keeps the usage,
and reports the number dropped as `UsageEnvelopeV2::signatures_dropped`. Encoding refuses an invalid
list, so a producer must drop a signature it cannot validate before encoding; billing must never
depend on a signature.
