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

use crate::ids::{holder_shard, lease_id, MAX_ATTEMPT};
use crate::money;
use crate::registry::{
    AdmissionPath, AdmitStatus, BillingBasis, CacheState, Env, ErrorType, EventType, Meter,
    MeterUnit, Outcome, Product, ScopeKind, Service, SigAlg, SignatureAlg, Tier, UsageStatus,
    WindowKind,
};
use crate::usage_v2::{ProviderServiceTier, RequestedServiceTier, SignatureKind, StopReason};

/// Largest record, in bytes.
pub const MAX_RECORD_BYTES: usize = 65_536;
/// Most scopes one event lists (schema bound; the runtime limit is lower).
pub const MAX_SCOPES: usize = 32;
/// Most billed attempts a final event lists.
pub const MAX_BILLED_ATTEMPTS: usize = 64;
/// Most meter lines in one event.
pub const MAX_METERS: usize = 16;
/// Most funding sources in one booked row.
pub const MAX_CREDIT_SHARES: usize = 8;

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
    /// Region the record belongs to, at most 16 bytes (`^[a-z][a-z0-9-]{0,15}$`). Unused in v1.
    #[serde(default)]
    pub residency: Option<String>,
}

/// One scope an admission reserved on: `(kind, id, window_id)` within the event's org.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScopeRef {
    pub kind: ScopeKind,
    pub id: Id,
    pub window_id: i32,
}

/// One meter line: a quantity of a meter. Prices come from `catalog_version`.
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
    pub billed_attempts: Option<Vec<u16>>,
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
    /// The attempt whose reservation `admit` made, when it is not this event's own: set on
    /// attempts dispatched to a later route candidate. Absent means the event's own attempt.
    #[serde(default)]
    pub reserved_attempt: Option<u16>,
}

impl Admission {
    /// The cross-field rules: a final lists its billed attempts, an unadmitted event lists no
    /// scopes, and every attempt number is at most [`MAX_ATTEMPT`].
    pub fn is_consistent(&self) -> bool {
        (!self.is_final || self.billed_attempts.is_some())
            && (self.path == AdmissionPath::Admitted || self.scopes.is_empty())
            && self
                .billed_attempts
                .iter()
                .flatten()
                .chain(&self.reserved_attempt)
                .all(|a| *a <= MAX_ATTEMPT)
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
    /// At most [`MAX_ATTEMPT`]. The record is identified by `(org_id, request_id, attempt)`.
    pub attempt: u16,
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
    /// The tier the provider reported; `None` when it reported none.
    #[serde(default)]
    pub provider_service_tier: Option<ProviderServiceTier>,
    /// The tier the caller requested; `None` when the request named none. Pricing uses it when
    /// the provider reported no tier.
    #[serde(default)]
    pub requested_service_tier: Option<RequestedServiceTier>,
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
    /// The catalog the attempt was priced from.
    pub catalog_version: i64,
    /// The producer's gross cost; the ledger recomputes it and its value wins.
    pub gross_nano: i64,
    /// Discount the upstream provider granted, in basis points (0 to 10000); `None` is 0.
    /// Only a record produced by the legacy worker carries it meaningfully: the ledger applies
    /// it to those records alone, and a consumer ignores (and counts) a nonzero value on a
    /// record from any other producer.
    #[serde(default)]
    pub provider_discount_bp: Option<u16>,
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
}

/// Reads a field that may be absent but never `null`: the value is read as `T`, so `null` is
/// an error, and an absent field takes the `default`.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// A usage event. `occurred_at` and `org_id` repeat the header values at the top level so a
/// lake table can partition and sort on flat columns. A reader accepts a record without them
/// (written before 3.4.0) and refuses one whose top-level values differ from the header's.
/// [`UsageRecord::new`] always sets both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageRecord {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub occurred_at: Option<Ts>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub org_id: Option<Id>,
    pub header: Header,
    pub payload: UsagePayload,
}

impl UsageRecord {
    /// A record whose top-level `occurred_at` and `org_id` are taken from the header.
    pub fn new(header: Header, payload: UsagePayload) -> Self {
        Self {
            occurred_at: Some(header.occurred_at),
            org_id: Some(header.org_id),
            header,
            payload,
        }
    }

    /// Whether each top-level `occurred_at` and `org_id` that is present equals the header's.
    pub fn keys_match(&self) -> bool {
        self.occurred_at
            .is_none_or(|t| t == self.header.occurred_at)
            && self.org_id.is_none_or(|o| o == self.header.org_id)
    }
}

/// Payload of a telemetry event: one request, including refused ones. No caller-supplied
/// value: unauthenticated rejections carry the nil org, no key and no model.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelemetryPayload {
    pub request_id: Id,
    #[serde(default)]
    pub attempt: Option<u16>,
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

/// Producer of a flat record: the service and its build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlatProducer {
    pub service: Service,
    /// 40-hex build id.
    pub build: String,
}

/// A `bi_request` record (`schema_version` 1): one request as flat top-level fields, with no
/// `header` or `payload`. The request fields are those of [`TelemetryPayload`], with the same
/// types and bounds. `org_id` is the nil UUID only for an unauthenticated request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiRequest {
    pub event_type: EventType,
    pub schema_version: u16,
    pub event_id: Id,
    pub occurred_at: Ts,
    pub org_id: Id,
    pub env: Env,
    pub producer: FlatProducer,
    pub request_id: Id,
    #[serde(default)]
    pub attempt: Option<u16>,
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

/// How much of a booked request one funding source paid, in nano-USD.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreditShare {
    /// The ledger's credit type code, `0..=i16::MAX`.
    pub source: i16,
    pub nano: i64,
}

/// Why [`BookedUsageRow::validate`] refused a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RowError {
    /// A share is negative.
    NegativeShare,
    /// A field is outside the bounds the manifest (and so the lake schema) gives it: a range,
    /// an array length, or a charset.
    OutOfBounds,
    /// Two shares name the same source.
    DuplicateSource,
    /// The shares do not sum to `charged_nano`.
    SplitMismatch,
    /// `charged_nano` exceeds `gross_nano`.
    ChargedAboveGross,
}

/// One booked attempt as the ledger wrote it to the lake. It is a lake row, not a wire event:
/// it has no [`EventType`], and its schema is `schema/lake-rows.schema.json`. `occurred_at` and
/// `org_id` are the partition and sort columns. `charged_nano` and `credit_split` are final at
/// posting, and each `source` is the ledger's numeric credit-source code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BookedUsageRow {
    pub occurred_at: Ts,
    pub org_id: Id,
    pub request_id: Id,
    /// At most [`MAX_ATTEMPT`].
    pub attempt: u16,
    /// The ledger transaction time.
    pub booked_at: Ts,
    #[serde(default)]
    pub workspace_id: Option<Id>,
    #[serde(default)]
    pub api_key_id: Option<Id>,
    pub product: Product,
    pub model_id: String,
    #[serde(default)]
    pub provider_id: Option<String>,
    pub outcome: Outcome,
    pub billing_basis: BillingBasis,
    pub status: UsageStatus,
    pub meters: Vec<MeterLine>,
    pub catalog_version: i64,
    pub gross_nano: i64,
    /// After discounts.
    pub charged_nano: i64,
    pub credit_split: Vec<CreditShare>,
    /// The org's ledger sequence number of the booking.
    pub org_seq: i64,
}

impl BookedUsageRow {
    /// Every bound of `schema/lake-rows.schema.json` (checked against the manifest that
    /// generates it), then the cross-field rules: every share is at least 0, no source repeats,
    /// the shares sum to `charged_nano`, and `charged_nano` is at most `gross_nano`. A row that
    /// passes also matches the schema. Call it before writing a row and after reading one.
    pub fn validate(&self) -> Result<(), RowError> {
        if self.credit_split.iter().any(|c| c.nano < 0) {
            return Err(RowError::NegativeShare);
        }
        let value = serde_json::to_value(self).map_err(|_| RowError::OutOfBounds)?;
        crate::manifest::conforms_lake_row(&value).map_err(|_| RowError::OutOfBounds)?;
        let mut seen = std::collections::HashSet::new();
        if !self.credit_split.iter().all(|c| seen.insert(c.source)) {
            return Err(RowError::DuplicateSource);
        }
        let sum = self
            .credit_split
            .iter()
            .try_fold(0i64, |a, c| a.checked_add(c.nano));
        if sum != Some(self.charged_nano) {
            return Err(RowError::SplitMismatch);
        }
        if self.charged_nano > self.gross_nano {
            return Err(RowError::ChargedAboveGross);
        }
        Ok(())
    }
}

/// Payload of a signature record (`schema_version` 1): one stored response signature, for one
/// algorithm of the served attempt. The signature, signed text and address are kept exactly as
/// received. The signed text holds hashes, never request or response content. The record is
/// identified by `(org_id, request_id, attempt, alg)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignaturePayload {
    pub request_id: Id,
    /// The served attempt, at most [`MAX_ATTEMPT`].
    pub attempt: u16,
    pub alg: SignatureAlg,
    /// The id the response body carries, at most 255 bytes.
    pub chat_id: String,
    /// `model:sha256(request):sha256(response)`, verbatim, at most 320 bytes.
    pub text: String,
    /// Verbatim, at most 1024 bytes.
    pub signature: String,
    /// Signing address, verbatim, at most 255 bytes.
    pub signing_address: String,
    /// Which key signed: `provider_tee` or `gateway`.
    pub signature_kind: SignatureKind,
    /// Set once by the producer when it builds the record.
    pub created_at: Ts,
}

/// A signature record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureRecord {
    pub header: Header,
    pub payload: SignaturePayload,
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
#[non_exhaustive]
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
#[non_exhaustive]
pub enum Cell {
    /// The scope's own (home) row.
    Home,
    /// The child row of a lease.
    Lease(Uuid),
}

/// The cell an event's spend on `scope` is applied to. Release and ledger both call this. It
/// is `Home` whenever `leases_enabled` is false, whatever `holder` says (a set holder is
/// ignored), and whenever the holder is absent, malformed, or the event's own `dp`.
pub fn cell_for(
    org_id: &Uuid,
    dp: &str,
    admission: &Admission,
    scope: &ScopeRef,
    leases_enabled: bool,
) -> Cell {
    match admission.holder.as_deref() {
        Some(h) if leases_enabled && h != dp => {
            lease_id(org_id, dp, h, scope.kind, &scope.id.0, scope.window_id)
                .map_or(Cell::Home, Cell::Lease)
        }
        _ => Cell::Home,
    }
}

/// Whether a holder is set but ignored, so the caller counts it (`holder_ignored_total`):
/// leases are off, or the holder is malformed.
pub fn holder_ignored(admission: &Admission, leases_enabled: bool) -> bool {
    admission
        .holder
        .as_deref()
        .is_some_and(|h| !leases_enabled || holder_shard(h).is_none())
}

/// `partition_key` of a signature record: `org_id ":" request_id`.
pub fn signature_partition_key(org_id: &Uuid, request_id: &Uuid) -> String {
    format!("{org_id}:{request_id}")
}

/// `partition_key` of a usage event: `org_id`, or `org_id:<n>` when leases are on and the
/// holder is a shard holder `<dp>:<n>`. Telemetry uses `request_id`, balance_change `org_id`.
pub fn usage_partition_key(org_id: &Uuid, holder: Option<&str>, leases_enabled: bool) -> String {
    match holder.and_then(holder_shard) {
        Some(Some(n)) if leases_enabled => format!("{org_id}:{n}"),
        _ => org_id.to_string(),
    }
}
