//! Version 3 usage and telemetry records, and the functions every consumer shares.
//!
//! A record is `{"header": {...}, "payload": {...}}`, the header carrying routing and identity
//! only. Fields serialize in the order declared here, which is the manifest order. Optional
//! fields serialize as `null`, never omitted. Only ids, enums, counts, durations, timestamps,
//! money and digests exist: there is no free-text field in any type, and no type can carry
//! request or response content. Bounds (string length and charset, array sizes, integer
//! ranges) are the manifest's; see [`crate::manifest`].

use std::fmt;

use jiff::Timestamp;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;

use crate::ids::{dedupe_id, lease_id};
use crate::money;
use crate::registry::{
    AdmissionPath, AdmitStatus, BillingBasis, CacheState, DedupeKind, Env, ErrorType, EventType,
    Meter, MeterUnit, Outcome, Product, ScopeKind, Service, SigAlg, Tier, UsageStatus, WindowKind,
};
use crate::usage_v2::{ProviderServiceTier, StopReason};

/// Largest record, in bytes.
pub const MAX_RECORD_BYTES: usize = 65_536;
/// Most scopes one event lists (schema bound; the runtime limit is lower).
pub const MAX_SCOPES: usize = 32;
/// Most billed attempts a final event lists.
pub const MAX_BILLED_ATTEMPTS: usize = 64;
/// Most meter lines in one event.
pub const MAX_METERS: usize = 16;

/// A UUID on the wire: lowercase, hyphenated. Any other spelling is refused on read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub Uuid);

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match Uuid::parse_str(&s) {
            Ok(u) if u.to_string() == s => Ok(Self(u)),
            _ => Err(D::Error::custom("not a lowercase hyphenated uuid")),
        }
    }
}

impl From<Uuid> for Id {
    fn from(u: Uuid) -> Self {
        Self(u)
    }
}

/// A UTC timestamp on the wire: RFC 3339 with microseconds, `2026-12-05T10:11:12.123456Z`.
/// Serializing truncates below a microsecond; any other spelling is refused on read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ts(pub Timestamp);

impl Ts {
    /// The timestamp `micros` microseconds after the Unix epoch.
    pub fn from_unix_micros(micros: i64) -> Option<Self> {
        Timestamp::from_microsecond(micros).ok().map(Self)
    }
}

impl fmt::Display for Ts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.strftime("%Y-%m-%dT%H:%M:%S.%6fZ"))
    }
}

impl Serialize for Ts {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Ts {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        match s.parse::<Timestamp>() {
            Ok(t) if Self(t).to_string() == s => Ok(Self(t)),
            _ => Err(D::Error::custom("not a UTC microsecond RFC 3339 timestamp")),
        }
    }
}

/// Identity of the producing process.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProducerInfo {
    pub service: Service,
    /// Stable across restarts of one slot.
    pub instance_id: String,
    /// `<instance_id>:<boot_uuid>`.
    pub incarnation: String,
    /// 40-hex build id.
    pub build: String,
}

/// Header of every record: routing and identity only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    #[serde(rename = "type")]
    pub event_type: EventType,
    pub schema_version: u16,
    pub event_id: Id,
    pub env: Env,
    /// The nil UUID only for unauthenticated telemetry.
    pub org_id: Id,
    /// Routing hint, at most 80 bytes.
    pub partition_key: String,
    /// The host certificate CN, never an IP.
    pub producer_host_id: String,
    pub producer: ProducerInfo,
    /// Billing time for usage: the producer's clock at the end of the billed attempt.
    pub occurred_at: Ts,
    /// When the first produce attempt was made.
    pub emitted_at: Ts,
    /// 32 lowercase hex, optional.
    pub trace_id: Option<String>,
}

/// One scope an admission reserved on: `(kind, id, window_id)` within the event's org.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScopeRef {
    pub kind: ScopeKind,
    pub id: Id,
    pub window_id: i32,
}

/// One meter line: a quantity of a meter. Prices come from `price_version`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeterLine {
    pub meter: Meter,
    pub qty: u64,
    pub unit: MeterUnit,
}

/// Per-key receipt minted by the control plane and verified by the ledger.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    /// Key id of the signing key, at most 32 bytes.
    pub kid: String,
    pub alg: SigAlg,
    /// Base64 signature, at most 128 bytes.
    pub sig: String,
    pub org_id: Id,
    pub key_id: Id,
    pub host_id: String,
    pub key_epoch: i64,
    pub issued_at: Ts,
    pub exp: Ts,
}

/// The admission facts of one usage event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admission {
    pub path: AdmissionPath,
    /// From `admit`; ordering and lane only.
    pub tier: Tier,
    /// True on exactly one event per request: the last.
    #[serde(rename = "final")]
    pub is_final: bool,
    /// The attempt indexes the producer billed in this request. Required when `final`;
    /// absent, release frees only the final's own reservation.
    #[serde(default)]
    pub billed_attempts: Option<Vec<u32>>,
    /// This attempt's reservation.
    pub est_micro: u64,
    /// Must equal [`UsagePayload::cost_micro`].
    pub cost_micro: u64,
    /// Every scope `admit` reserved on, empty for an unadmitted event (0 to 32).
    pub scopes: Vec<ScopeRef>,
    /// Lease holder, copied verbatim from the admit response. Absent means home. Ignored
    /// while leases are off.
    #[serde(default)]
    pub holder: Option<String>,
}

impl Admission {
    /// The cross-field rules: a final lists its billed attempts, and an unadmitted event
    /// lists no scopes.
    pub fn is_consistent(&self) -> bool {
        (!self.is_final || self.billed_attempts.is_some())
            && (self.path == AdmissionPath::Admitted || self.scopes.is_empty())
    }
}

fn one() -> u16 {
    1
}

/// Payload of a usage event (`schema_version` 3): one billed attempt, or the `not_billed`
/// final of a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsagePayload {
    pub request_id: Id,
    pub attempt: u32,
    pub dedupe_kind: DedupeKind,
    pub dedupe_id: Id,
    #[serde(default)]
    pub inference_id: Option<Id>,
    /// Provider response id, at most 128 printable non-space ASCII bytes. Never logged.
    #[serde(default)]
    pub response_id: Option<String>,
    /// The org's home dp at admit.
    pub dp: String,
    #[serde(default)]
    pub api_key_id: Option<Id>,
    #[serde(default)]
    pub workspace_id: Option<Id>,
    pub product: Product,
    /// Catalog id, at most 128 printable non-space ASCII bytes.
    pub model_id: String,
    /// Catalog id, at most 64 printable non-space ASCII bytes.
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub service_tier: Option<ProviderServiceTier>,
    #[serde(default)]
    pub stop_reason: Option<StopReason>,
    pub status: UsageStatus,
    pub outcome: Outcome,
    pub billing_basis: BillingBasis,
    /// Upstream rounds aggregated into this attempt (at least 1).
    #[serde(default = "one")]
    pub parts: u16,
    /// Empty for a `not_billed` final.
    pub meters: Vec<MeterLine>,
    pub price_version: i64,
    /// The producer's gross cost; the ledger recomputes it and its value wins.
    pub gross_nano: i64,
    pub admission: Admission,
    #[serde(default)]
    pub receipt: Option<Receipt>,
    #[serde(default)]
    pub ttft_ms: Option<u32>,
    #[serde(default)]
    pub duration_ms: Option<u32>,
    #[serde(default)]
    pub itl_ms: Option<u32>,
}

impl UsagePayload {
    /// `cost_micro(event)`: `ceil(gross_nano / 1000)`; `None` for a negative gross.
    pub fn cost_micro(&self) -> Option<u64> {
        money::cost_micro(self.gross_nano)
    }

    /// Whether `admission.cost_micro` equals [`Self::cost_micro`]; if not, the ledger rejects
    /// the record with reason `cost_mismatch`.
    pub fn admission_cost_matches(&self) -> bool {
        self.cost_micro() == Some(self.admission.cost_micro)
    }

    /// Whether `dedupe_id` is the one the kind prescribes: derived from `request_id` and
    /// `attempt` for `v2`, equal to `inference_id` for `legacy_inference_id`.
    pub fn dedupe_id_matches(&self) -> bool {
        match self.dedupe_kind {
            DedupeKind::V2 => self.dedupe_id.0 == dedupe_id(&self.request_id.0, self.attempt),
            DedupeKind::LegacyInferenceId => self.inference_id == Some(self.dedupe_id),
        }
    }
}

/// A usage event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub header: Header,
    pub payload: UsagePayload,
}

/// Payload of a telemetry event: one request, including refused ones. No caller-supplied
/// value: unauthenticated rejections carry the nil org, no key and no model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryPayload {
    pub request_id: Id,
    #[serde(default)]
    pub attempt: Option<u32>,
    pub dp: String,
    #[serde(default)]
    pub api_key_id: Option<Id>,
    #[serde(default)]
    pub workspace_id: Option<Id>,
    #[serde(default)]
    pub product: Option<Product>,
    #[serde(default)]
    pub model_id: Option<String>,
    pub admit_status: AdmitStatus,
    pub http_status: u16,
    pub error_type: ErrorType,
    #[serde(default)]
    pub tier: Option<Tier>,
    #[serde(default)]
    pub ttft_ms: Option<u32>,
    #[serde(default)]
    pub duration_ms: Option<u32>,
    #[serde(default)]
    pub queue_ms: Option<u32>,
    #[serde(default)]
    pub meters: Option<Vec<MeterLine>>,
    pub cache: CacheState,
}

/// A telemetry event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryRecord {
    pub header: Header,
    pub payload: TelemetryPayload,
}

/// The scopes of an event that carries none (an unadmitted one): org at window 0, then, when
/// a key is present, the key's UTC day and month at `occurred_at`.
pub fn scopes_for(org_id: &Uuid, api_key_id: Option<&Uuid>, occurred_at: Ts) -> Vec<ScopeRef> {
    let mut scopes = vec![ScopeRef {
        kind: ScopeKind::ORG,
        id: (*org_id).into(),
        window_id: 0,
    }];
    if let Some(key) = api_key_id {
        for kind in [WindowKind::Day, WindowKind::Month] {
            if let Some(window_id) = kind.window_id_at(occurred_at.0) {
                scopes.push(ScopeRef {
                    kind: ScopeKind::KEY,
                    id: (*key).into(),
                    window_id,
                });
            }
        }
    }
    scopes
}

/// SNS topic a usage event publishes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Usage,
    UsagePriority,
}

/// `usage-priority` iff the admission tier is `near`, else `usage`. Reads the tier only.
pub fn topic_for(admission: &Admission) -> Topic {
    if admission.tier == Tier::Near {
        Topic::UsagePriority
    } else {
        Topic::Usage
    }
}

/// Where a scope's counters for an event live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// The scope's own (home) row.
    Home,
    /// The child row of a lease.
    Lease(Uuid),
}

/// Parses a holder of the shape the admit response produces: a dp (`^[a-z][a-z0-9-]{0,15}$`)
/// optionally followed by `:<n>` (1 to 6 digits, a shard of the holder). `None` if malformed,
/// `Some(None)` for a plain dp holder, `Some(Some(n))` for a shard holder.
fn holder_shard(holder: &str) -> Option<Option<u32>> {
    let (dp, shard) = match holder.split_once(':') {
        Some((dp, n)) => (dp, Some(n)),
        None => (holder, None),
    };
    let dp_ok = (1..=16).contains(&dp.len())
        && dp.as_bytes()[0].is_ascii_lowercase()
        && dp
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !dp_ok {
        return None;
    }
    match shard {
        None => Some(None),
        Some(n) if (1..=6).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()) => {
            n.parse().ok().map(Some)
        }
        Some(_) => None,
    }
}

/// The cell an event's spend on `scope` is applied to. Release and ledger both call this. It
/// is `Home` whenever `leases_enabled` is false, whatever `holder` says (a set holder is
/// ignored), and whenever the holder is absent or malformed.
pub fn cell_for(dp: &str, admission: &Admission, scope: &ScopeRef, leases_enabled: bool) -> Cell {
    match admission.holder.as_deref() {
        Some(h) if leases_enabled && holder_shard(h).is_some() => {
            Cell::Lease(lease_id(dp, h, scope.kind, &scope.id.0, scope.window_id))
        }
        _ => Cell::Home,
    }
}

/// `partition_key` of a usage event: `org_id`, or `org_id:<n>` when leases are on and the
/// holder is a shard holder `<dp>:<n>`. Telemetry uses `request_id`, balance_change `org_id`.
pub fn usage_partition_key(org_id: &Uuid, holder: Option<&str>, leases_enabled: bool) -> String {
    match holder.and_then(holder_shard) {
        Some(Some(n)) if leases_enabled => format!("{org_id}:{n}"),
        _ => org_id.to_string(),
    }
}
