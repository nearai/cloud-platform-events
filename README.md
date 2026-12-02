# cloud-platform-events

Shared Rust types for usage reports and versioned message envelopes.

- `InternalUsageReport` carries usage facts and optional admission correlation.
- `admission_id` identifies a reservation; the provider identifier remains separate.
- `AudioTranscription` carries a rounded-up duration in seconds.
- `UsageEnvelope` and `parse_message` provide a versioned envelope and tolerant reader.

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

## Validation

Run `cargo test` for round-trip, reader, and duration checks, and
`cargo clippy --all-targets -- -D warnings` for lint validation.
