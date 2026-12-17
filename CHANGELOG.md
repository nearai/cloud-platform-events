# Changelog

## 3.4.1 - 2026-12-16

Usage records are the 3.3 wire shape again. A 3.3 reader accepts 3.4.1 records.

- Removed the top-level `occurred_at` and `org_id` on usage records; `UsageRecord` is `header` and `payload` only.
- Removed the `bi_request` record type (`EventType::BiRequest`, `RecordKind::BiRequest`).
- Removed `BookedUsageRow` and `schema/lake-rows.schema.json`.
- Removed the `balance_change` record (`balance_change` module, `BalanceChangeRecord`, `DecimalI64`, `EventType::BalanceChange`, `RecordKind::BalanceChange`, `Record::BalanceChange`) and its schema entry and fixture.
- Kept the `receipt` module.

3.4.0: do not use for usage producers. Its usage records carry top-level keys that 3.3 readers refuse.
