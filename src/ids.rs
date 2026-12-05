//! Identifier and namespace derivations of the v3 schema.
//!
//! Every UUIDv5 input is the UTF-8 bytes of the string built here, with no trailing newline,
//! and every UUID inside an input is lowercase and hyphenated. Nothing parses a time out of an
//! id. This module is the single implementation: producers and consumers call these functions.

use std::cmp::Ordering;

use uuid::Uuid;

use crate::registry::{EventType, ScopeKind};

/// Namespace of `dedupe_id`.
pub const NS_USAGE_V2: Uuid = Uuid::from_u128(0x3f6c1d2e_8a4b_4f7e_9c1d_5b2a7e9f0c13);
/// Namespace of `event_id` (usage, telemetry, signature, balance_change).
pub const NS_EVENTS: Uuid = Uuid::from_u128(0xa7d4e2b1_6c3f_4a8e_b5d9_1e0f2c7a9b46);
/// Namespace of the non-UUID scope ids.
pub const NS_SCOPE: Uuid = Uuid::from_u128(0x5e9b0c41_2d7a_4e3f_8b6c_9a1f0d2e7c58);
/// Namespace of `entry_id`.
pub const NS_LEDGER_ENTRY: Uuid = Uuid::from_u128(0xc18f7a3d_4b2e_4d9c_a6e1_7f0b3c5d2a94);
/// Namespace of `lease_id`.
pub const NS_LEASE: Uuid = Uuid::from_u128(0x6b2e9d14_7c3a_4f58_a1d6_3e8c0b9f5a27);

fn v5(namespace: &Uuid, name: &str) -> Uuid {
    Uuid::new_v5(namespace, name.as_bytes())
}

/// `dedupe_id` of a `v2` usage event: `UUIDv5(NS_USAGE_V2, lower(request_id) ":" attempt)`.
pub fn dedupe_id(request_id: &Uuid, attempt: u32) -> Uuid {
    v5(&NS_USAGE_V2, &format!("{request_id}:{attempt}"))
}

/// `event_id`: `UUIDv5(NS_EVENTS, type ":" org_id ":" subject ":" seq)`.
///
/// Usage: subject = `dedupe_id`, seq 0. Telemetry: subject = `request_id`, seq = attempt (0
/// when there is none). Signature: subject = `inference_id`, seq = rank. Balance change:
/// subject = [`scope_key`], seq = `ver`.
pub fn event_id(event_type: EventType, org_id: &Uuid, subject: &str, seq: u64) -> Uuid {
    v5(
        &NS_EVENTS,
        &format!("{}:{org_id}:{subject}:{seq}", event_type.as_str()),
    )
}

/// The `subject` of a balance-change `event_id`: `dp ":" scope_kind ":" scope_id ":" window_id`.
pub fn scope_key(dp: &str, kind: ScopeKind, scope_id: &Uuid, window_id: i32) -> String {
    format!("{dp}:{}:{scope_id}:{window_id}", kind.0)
}

/// `entry_id`: `UUIDv5(NS_LEDGER_ENTRY, source_id ":" credit_type ":" (lot_id | "-") ":" phase)`.
pub fn entry_id(source_id: &Uuid, credit_type: i16, lot_id: Option<&Uuid>, phase: i16) -> Uuid {
    let lot = lot_id.map_or_else(|| "-".to_owned(), Uuid::to_string);
    v5(
        &NS_LEDGER_ENTRY,
        &format!("{source_id}:{credit_type}:{lot}:{phase}"),
    )
}

/// `lease_id`: `UUIDv5(NS_LEASE, dp "|" holder "|" kind "|" scope_id "|" window_id)`.
pub fn lease_id(dp: &str, holder: &str, kind: ScopeKind, scope_id: &Uuid, window_id: i32) -> Uuid {
    v5(
        &NS_LEASE,
        &format!("{dp}|{holder}|{}|{scope_id}|{window_id}", kind.0),
    )
}

/// A scope name that cannot form a valid scope id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeIdError {
    /// A tag key outside `^[a-z0-9_.-]{1,64}$`.
    TagKey,
    /// A composite kind name outside `^[a-z_]+$`, or one of the names that have their own
    /// derivation (`model`, `tag`, `key_model`), which would otherwise collide with them.
    KindName,
}

/// Scope id of kind `model`: `UUIDv5(NS_SCOPE, "model:" model_id)`.
pub fn model_scope_id(model_id: &str) -> Uuid {
    v5(&NS_SCOPE, &format!("model:{model_id}"))
}

/// Scope id of kind `tag`: `UUIDv5(NS_SCOPE, "tag:" tag_key "=" tag_val)`. The key has no `=`,
/// so the first `=` always splits it from the value.
pub fn tag_scope_id(tag_key: &str, tag_val: &str) -> Result<Uuid, ScopeIdError> {
    let key_ok = (1..=64).contains(&tag_key.len())
        && tag_key
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'));
    if !key_ok {
        return Err(ScopeIdError::TagKey);
    }
    Ok(v5(&NS_SCOPE, &format!("tag:{tag_key}={tag_val}")))
}

/// Scope id of kind `key_model`: `UUIDv5(NS_SCOPE, "key_model:" lower(api_key_id) ":" model_id)`.
pub fn key_model_scope_id(api_key_id: &Uuid, model_id: &str) -> Uuid {
    v5(&NS_SCOPE, &format!("key_model:{api_key_id}:{model_id}"))
}

/// Scope id of a future composite kind (`workspace_model`, ...):
/// `UUIDv5(NS_SCOPE, kind_name ":" lower(entity_uuid) ":" model_id)`.
pub fn composite_scope_id(
    kind_name: &str,
    entity_id: &Uuid,
    model_id: &str,
) -> Result<Uuid, ScopeIdError> {
    let name_ok = !kind_name.is_empty()
        && kind_name.bytes().all(|b| matches!(b, b'a'..=b'z' | b'_'))
        && !matches!(kind_name, "model" | "tag" | "key_model");
    if !name_ok {
        return Err(ScopeIdError::KindName);
    }
    Ok(v5(
        &NS_SCOPE,
        &format!("{kind_name}:{entity_id}:{model_id}"),
    ))
}

/// Order of two positions (`src_pos`, release and mark positions): decimal strings without
/// leading zeros, compared by length first and then bytewise. Never parse a position as a
/// number. The Lua implementation in the admission library must agree with this one.
pub fn pos_cmp(a: &str, b: &str) -> Ordering {
    a.len()
        .cmp(&b.len())
        .then_with(|| a.as_bytes().cmp(b.as_bytes()))
}
