//! Wire types of `POST /v1/admission/admit`: the request, the 200 body (admission plus route)
//! and the denial body.
//!
//! The client and the server both use these types, so the JSON is written in one place. Unlike
//! the v3 records, these bodies are additive: a reader ignores a field it does not know.
//! Nothing here carries a secret except [`AdmitRequest::key_credential`], which the request's
//! `Debug` output never prints, and nothing carries request content beyond the model name the
//! caller asked for.
//!
//! A request makes one `admit` call with attempt `a0`. Candidate `k` of the route is attempt
//! `a0 + k` ([`candidate_attempt`]); moving to the next candidate needs no second call.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::MAX_ATTEMPT;
use crate::registry::{Meter, Product, Tier};
use crate::usage::ServedProviderType;
use crate::usage_v2::RequestedServiceTier;
use crate::v3::{Id, Receipt, ScopeRef};

/// Capabilities the caller declares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// The caller copies the response's `admission.holder` into its usage events verbatim.
    #[serde(default)]
    pub echoes_holder: bool,
}

/// Request body of `admit`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmitRequest {
    pub request_id: Id,
    /// At most [`MAX_ATTEMPT`]; 0 on the first call.
    pub attempt: u16,
    /// `<instance_id>:<boot_uuid>` of the calling process.
    pub incarnation: String,
    /// The caller's credential for the API key. Never logged.
    pub key_credential: String,
    pub product: Product,
    /// The model as the caller named it.
    pub model: String,
    pub input_bytes: u64,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub holder_hint: Option<String>,
    #[serde(default)]
    pub capabilities: Capabilities,
}

impl fmt::Debug for AdmitRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdmitRequest")
            .field("request_id", &self.request_id)
            .field("attempt", &self.attempt)
            .finish_non_exhaustive()
    }
}

impl AdmitRequest {
    /// Whether the attempt number is within the wire bound.
    pub fn is_valid(&self) -> bool {
        self.attempt <= MAX_ATTEMPT
    }
}

/// Whether `admit` allowed the request normally or without the budget store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Decision {
    Allow,
    DegradedAllow,
}

/// Whether the call made a reservation or found the one an earlier call made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Status {
    Ok,
    Dup,
}

/// What dispatch needs besides the route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispatch {
    /// The output cap to send upstream, when the request named none or a larger one.
    #[serde(default)]
    pub max_tokens_inject: Option<u32>,
    /// The tier to request upstream.
    #[serde(default)]
    pub service_tier: Option<RequestedServiceTier>,
}

/// One meter's price: nano-USD per million units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeterPrice {
    pub meter: Meter,
    pub price_per_m_nano: u64,
}

/// The reservation `admit` made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmissionGrant {
    pub est_micro: u64,
    pub est_tokens: u64,
    /// One price list per route candidate; a candidate names its list by `price_idx`.
    pub prices: Vec<Vec<MeterPrice>>,
    pub dp: String,
    /// Every scope the reservation was made on.
    pub scopes: Vec<ScopeRef>,
    /// Lease holder, copied verbatim into the usage events. `None` means home.
    #[serde(default)]
    pub holder: Option<String>,
}

/// Per-candidate caps; the caller applies the stricter of these and the request's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteLimits {
    #[serde(default)]
    pub max_tokens: Option<u32>,
    #[serde(default)]
    pub timeout_ms: Option<u32>,
}

/// One upstream the request may be sent to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteCandidate {
    /// Key into the caller's static provider registry, at most 64 bytes.
    pub provider_id: String,
    pub provider_type: ServedProviderType,
    /// The model name sent upstream, at most 128 bytes.
    pub upstream_model: String,
    /// Opaque reference the registry resolves, at most 64 bytes. Never a URL. It names a fleet,
    /// not a replica.
    pub endpoint_ref: String,
    #[serde(default)]
    pub limits: RouteLimits,
    /// Index into [`AdmissionGrant::prices`].
    pub price_idx: u32,
    /// Absent means false. Client bytes are forwarded as they are only to an attested
    /// candidate whose `upstream_model` equals the client's model byte for byte.
    #[serde(default)]
    pub attested: bool,
}

/// The attempt number of route candidate `k` (0 is the first) of a request admitted at
/// attempt `first`. `None` if it would exceed [`MAX_ATTEMPT`].
pub fn candidate_attempt(first: u16, k: usize) -> Option<u16> {
    let a = u32::from(first).checked_add(u32::try_from(k).ok()?)?;
    u16::try_from(a).ok().filter(|a| *a <= MAX_ATTEMPT)
}

/// The 200 body: the request may proceed.
///
/// A route candidate whose `provider_type` this crate does not know is left out of `route` when
/// the body is read, and counted in [`AdmitAllowed::route_unknown_provider`]; any other
/// malformed candidate fails the whole body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "AdmitAllowedWire")]
pub struct AdmitAllowed {
    pub decision: Decision,
    pub status: Status,
    pub tier: Tier,
    pub org_id: Id,
    pub api_key_id: Id,
    #[serde(default)]
    pub dispatch: Dispatch,
    pub admission: AdmissionGrant,
    /// Ordered, the first preferred.
    pub route: Vec<RouteCandidate>,
    /// The catalog the route and prices came from: the only version on the wire.
    pub catalog_version: i64,
    #[serde(default)]
    pub receipt: Option<Receipt>,
    pub request_id: Id,
    /// How many candidates the reader left out of `route` for an unknown `provider_type`
    /// (the consumer exports it as `route_unknown_provider_total`). Not on the wire.
    #[serde(skip_serializing, default)]
    pub route_unknown_provider: u32,
}

/// The body as read: the route is still untyped, so one unknown candidate cannot fail it.
#[derive(Deserialize)]
struct AdmitAllowedWire {
    decision: Decision,
    status: Status,
    tier: Tier,
    org_id: Id,
    api_key_id: Id,
    #[serde(default)]
    dispatch: Dispatch,
    admission: AdmissionGrant,
    route: Vec<serde_json::Value>,
    catalog_version: i64,
    #[serde(default)]
    receipt: Option<Receipt>,
    request_id: Id,
}

impl TryFrom<AdmitAllowedWire> for AdmitAllowed {
    type Error = String;

    fn try_from(w: AdmitAllowedWire) -> Result<Self, String> {
        let mut route = Vec::with_capacity(w.route.len());
        let mut unknown = 0u32;
        for value in w.route {
            let known = match value.get("provider_type") {
                Some(serde_json::Value::String(s)) => {
                    matches!(s.as_str(), "vllm" | "external" | "chutes" | "tinfoil")
                }
                _ => true,
            };
            if known {
                route.push(serde_json::from_value(value).map_err(|e| e.to_string())?);
            } else {
                unknown = unknown.saturating_add(1);
            }
        }
        Ok(Self {
            decision: w.decision,
            status: w.status,
            tier: w.tier,
            org_id: w.org_id,
            api_key_id: w.api_key_id,
            dispatch: w.dispatch,
            admission: w.admission,
            route,
            catalog_version: w.catalog_version,
            receipt: w.receipt,
            request_id: w.request_id,
            route_unknown_provider: unknown,
        })
    }
}

impl AdmitAllowed {
    /// Whether the route is usable: at least one candidate, every `price_idx` inside
    /// `admission.prices`, and no mix of attested and non-attested candidates when the first
    /// is attested.
    pub fn route_is_consistent(&self) -> bool {
        let first_attested = self.route.first().is_some_and(|c| c.attested);
        !self.route.is_empty()
            && self.route.iter().all(|c| {
                (c.price_idx as usize) < self.admission.prices.len()
                    && (!first_attested || c.attested)
            })
    }
}

/// The stable `code` of a denial and the HTTP status it is sent with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ErrorCode {
    InvalidKey,
    KeyRevoked,
    Inactive,
    BudgetExhausted,
    Debt,
    LimitZero,
    InsufficientBudget,
    RequestIdReused,
    AttemptReused,
    RequestIdConflict,
    RateLimited,
    ConcurrencyLimited,
    AdmissionRebuilding,
    AdmissionUnavailable,
    InvalidRequest,
    ModelNotAllowed,
    ModelNotFound,
    /// The model is known and allowed, but no candidate is routable.
    NoRoute,
}

impl ErrorCode {
    /// Every code.
    pub const ALL: [ErrorCode; 18] = [
        Self::InvalidKey,
        Self::KeyRevoked,
        Self::Inactive,
        Self::BudgetExhausted,
        Self::Debt,
        Self::LimitZero,
        Self::InsufficientBudget,
        Self::RequestIdReused,
        Self::AttemptReused,
        Self::RequestIdConflict,
        Self::RateLimited,
        Self::ConcurrencyLimited,
        Self::AdmissionRebuilding,
        Self::AdmissionUnavailable,
        Self::InvalidRequest,
        Self::ModelNotAllowed,
        Self::ModelNotFound,
        Self::NoRoute,
    ];

    /// The HTTP status of a denial with this code.
    pub fn http_status(self) -> u16 {
        match self {
            Self::InvalidKey | Self::KeyRevoked | Self::Inactive => 401,
            Self::BudgetExhausted | Self::Debt | Self::LimitZero | Self::InsufficientBudget => 402,
            Self::ModelNotAllowed => 403,
            Self::ModelNotFound => 404,
            Self::RequestIdReused | Self::AttemptReused | Self::RequestIdConflict => 409,
            Self::RateLimited | Self::ConcurrencyLimited => 429,
            Self::AdmissionRebuilding | Self::AdmissionUnavailable | Self::NoRoute => 503,
            Self::InvalidRequest => 400,
        }
    }

    /// Whether a client may retry the call on another replica: only a fault, never a denial.
    /// `admission_unavailable` is the one coded outcome that is a fault.
    pub fn is_fault(self) -> bool {
        self == Self::AdmissionUnavailable
    }
}

/// The admission outcome class of a denial.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DenialStatus {
    Reused,
    Conflict,
    Closed,
    Stop,
    Insufficient,
    Rate,
    Concurrency,
}

/// Whether an `insufficient` denial counted pending reservations or only final spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DenialReason {
    Pending,
    Final,
}

/// The body of every non-200 answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdmitDenied {
    pub code: ErrorCode,
    /// A fixed text per code, never built from the request.
    pub message: String,
    #[serde(default)]
    pub status: Option<DenialStatus>,
    /// Index into the admission's scopes of the scope that denied.
    #[serde(default)]
    pub scope_idx: Option<u32>,
    #[serde(default)]
    pub reason: Option<DenialReason>,
    #[serde(default)]
    pub retry_after_ms: Option<u64>,
    pub request_id: Id,
}
