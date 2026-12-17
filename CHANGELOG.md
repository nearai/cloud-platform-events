# Changelog

## 3.4.0 - 2026-12-16

Additive to 3.3.1.

- `UsageRecord` has top-level `occurred_at` and `org_id` beside `header` and `payload`.
  They must equal `header.occurred_at` and `header.org_id`; `UsageRecord::new` sets both
  from the header. The strict reader refuses a record that lacks them or whose values
  differ (`DecodeError::KeyMismatch`). A record written before 3.4.0 is therefore rejected
  by a 3.4.0 reader: deploy consumers first, then have producers add the fields.
- New flat event type `bi_request` (`schema_version` 1): `event_type`, `schema_version`,
  `event_id`, `occurred_at`, `org_id`, `env`, `producer{service, build}`, then the fields
  of the telemetry payload with the same types and classes. No `header` or `payload`;
  either key is refused as an unknown field. Telemetry v1 is unchanged.
- New lake row `BookedUsageRow` (not a wire event, no `EventType`), with its schema in
  `schema/lake-rows.schema.json`, kept apart from `schema/events-v3.schema.json`.
- `EventType::BiRequest`, `RecordKind::BiRequest` and `Record::BiRequest` added; all three
  enums are `non_exhaustive`.
