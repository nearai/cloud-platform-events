//! The `balance_change` record (`schema_version` 1): a signed change of one scope's admission
//! snapshot, published after the change commits. Never gates a request.
//!
//! Money fields are decimal strings of an `i64`, because balances can exceed 2^53 nano. The
//! publisher signs the canonical bytes with ed25519; verifiers hold the public key only.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use uuid::Uuid;

use crate::ids::balance_change_event_id;
use crate::registry::{ScopeKind, SigAlg};
use crate::v3::{Header, Id};

/// An `i64` carried as a decimal string: optional `-`, no `+`, no leading zeros, no `-0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DecimalI64(pub i64);

impl Serialize for DecimalI64 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for DecimalI64 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.parse::<i64>() {
            Ok(v) if v.to_string() == s => Ok(Self(v)),
            _ => Err(D::Error::custom("not a canonical decimal i64 string")),
        }
    }
}

/// Publisher signature over [`BalanceChangeRecord::canonical_bytes`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceChangeSig {
    /// Key id, at most 32 bytes.
    pub kid: String,
    pub alg: SigAlg,
    /// Base64 signature, at most 128 bytes.
    pub sig: String,
}

/// Payload: the identity of the scope row and its new state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceChangePayload {
    pub dp: String,
    pub scope_kind: ScopeKind,
    pub scope_id: Id,
    pub window_id: i32,
    /// Monotone per scope; has gaps (the publisher coalesces and `ver_lift` jumps).
    pub ver: i64,
    /// 0 unmetered, 1 metered.
    pub risk_class: u8,
    /// 0 allow, 1 stop.
    pub verdict: u8,
    /// 1 exhausted, 2 debt, 3 inactive, 4 limit_zero; null when `verdict` is allow.
    #[serde(default)]
    pub stop_reason: Option<u8>,
    /// 0 unmetered, 1 headroom, 2 near.
    pub tier: u8,
    pub epoch: i64,
    pub remaining_nano: DecimalI64,
    pub applied_micro: DecimalI64,
    pub parked_micro: DecimalI64,
    pub x_nano: DecimalI64,
    pub threshold_nano: DecimalI64,
    /// True iff `risk_class`, `verdict`, `stop_reason` or `epoch` differs from the last value
    /// this publisher process published for the scope (unknown after a restart counts as
    /// false). Also sent as the SNS message attribute `cfg`.
    pub cfg: bool,
    /// The scope row was deleted (an old window).
    pub deleted: bool,
    /// Absent only while the record is being built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<BalanceChangeSig>,
}

impl BalanceChangePayload {
    /// The `event_id` the header of this record must carry:
    /// `UUIDv5(NS_EVENTS, "balance_change:" org_id ":" scope_key ":" ver)`.
    pub fn expected_event_id(&self, org_id: &Uuid) -> Option<Uuid> {
        let ver = u64::try_from(self.ver).ok()?;
        Some(balance_change_event_id(
            org_id,
            &self.dp,
            self.scope_kind,
            &self.scope_id.0,
            self.window_id,
            ver,
        ))
    }
}

/// A balance-change event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceChangeRecord {
    pub header: Header,
    pub payload: BalanceChangePayload,
}

impl BalanceChangeRecord {
    /// The bytes the publisher signs; see [`canonical_bytes_of`].
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let value = serde_json::to_value(self).expect("a record of plain fields always serializes");
        canonical_bytes_of(&value).expect("a record serializes to an object")
    }
}

/// The signed form of a `balance_change` record, computed from the JSON as received. The record with `payload.sig` removed and
/// every `null` member omitted (a null optional and an absent one sign the same), as compact
/// JSON with object keys sorted bytewise at every level. Values are integers, strings and
/// booleans only, so this is also the RFC 8785 form. `None` if `record` is not an object.
///
/// This function signs over whatever fields the JSON has, but [`crate::manifest::decode`] and
/// [`crate::manifest::conforms`] refuse a field this version does not know, so a verifier built
/// on this crate cannot verify a record from a newer producer. Upgrade consumers (verifiers)
/// before producers. Pass bytes that [`crate::manifest::decode`] accepted, since it also refuses
/// duplicate keys.
pub fn canonical_bytes_of(record: &Value) -> Option<Vec<u8>> {
    fn write(v: &Value, out: &mut String) {
        match v {
            Value::Object(map) => {
                let mut members: Vec<_> = map.iter().filter(|(_, m)| !m.is_null()).collect();
                members.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
                out.push('{');
                for (i, (k, m)) in members.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&Value::String(k.clone()).to_string());
                    out.push(':');
                    write(m, out);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (i, m) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(m, out);
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut unsigned = record.as_object()?.clone();
    if let Some(Value::Object(payload)) = unsigned.get_mut("payload") {
        payload.remove("sig");
    }
    let mut out = String::new();
    write(&Value::Object(unsigned), &mut out);
    Some(out.into_bytes())
}
