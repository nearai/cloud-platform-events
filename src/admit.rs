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
use uuid::Uuid;

use crate::ids::MAX_ATTEMPT;
use crate::registry::{Meter, Product, Tier};
use crate::usage::ServedProviderType;
use crate::usage_v2::RequestedServiceTier;
use crate::v3::{Id, Receipt, ScopeRef};

/// Largest request body the server accepts, in bytes.
pub const MAX_BODY_BYTES: usize = 4096;
/// Longest model name, in bytes.
pub const MAX_MODEL_LEN: usize = 128;
/// Longest `holder_hint`, in bytes.
pub const MAX_HOLDER_HINT_LEN: usize = 128;
/// Longest product name, in bytes.
pub const MAX_PRODUCT_LEN: usize = 64;
/// Longest `key_credential`, in bytes.
pub const MAX_KEY_CREDENTIAL_LEN: usize = 256;
/// Longest `incarnation`, in bytes.
pub const MAX_INCARNATION_LEN: usize = 100;
/// Longest instance id inside an `incarnation`, in bytes.
pub const MAX_INSTANCE_ID_LEN: usize = 63;

/// Whether `s` is `<instance_id>:<boot_uuid>`: an instance id of at most
/// [`MAX_INSTANCE_ID_LEN`] bytes (`^[A-Za-z0-9][A-Za-z0-9._:-]*$`), a colon, and a lowercase
/// hyphenated UUID, at most [`MAX_INCARNATION_LEN`] bytes in all.
pub fn is_incarnation(s: &str) -> bool {
    let Some((instance, boot)) = s.rsplit_once(':') else {
        return false;
    };
    let mut chars = instance.chars();
    s.len() <= MAX_INCARNATION_LEN
        && instance.len() <= MAX_INSTANCE_ID_LEN
        && chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
        && Uuid::parse_str(boot).is_ok_and(|u| u.to_string() == boot)
}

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
    /// The caller's estimate of the tokens the request needs from the model's context window,
    /// computed as the caller sees the request. `admit` uses it to decide whether the request
    /// needs a long-context tier the organization may not use. Absent means no such check.
    #[serde(default)]
    pub input_tokens_est: Option<u64>,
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
    /// Whether the request is within the wire limits the server enforces: the attempt number,
    /// the incarnation format, a non-empty model of at most [`MAX_MODEL_LEN`] bytes, a
    /// credential of 1 to [`MAX_KEY_CREDENTIAL_LEN`] bytes, a `holder_hint` of at most
    /// [`MAX_HOLDER_HINT_LEN`] bytes, and a serialized body of at most [`MAX_BODY_BYTES`].
    pub fn is_valid(&self) -> bool {
        self.attempt <= MAX_ATTEMPT
            && is_incarnation(&self.incarnation)
            && (1..=MAX_MODEL_LEN).contains(&self.model.len())
            && (1..=MAX_KEY_CREDENTIAL_LEN).contains(&self.key_credential.len())
            && self.product.as_str().len() <= MAX_PRODUCT_LEN
            && self
                .holder_hint
                .as_ref()
                .is_none_or(|h| h.len() <= MAX_HOLDER_HINT_LEN)
            && serde_json::to_vec(self).is_ok_and(|b| b.len() <= MAX_BODY_BYTES)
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

/// Who the request belongs to, for the caller's usage owner, signature owner and spans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub workspace_id: Id,
    pub created_by_user_id: Id,
}

/// User-issued keys retain their original identity. An explicit null means
/// the key has no creating user. Omitting the field is a malformed response.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityV2 {
    pub workspace_id: Id,
    #[serde(deserialize_with = "Option::deserialize")]
    pub created_by_user_id: Option<Id>,
}

/// What dispatch needs besides the route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispatch {
    /// The priority to send upstream; 0 when the key has none.
    #[serde(default)]
    pub request_priority: i32,
    /// The output cap to send upstream, when the request named none or a larger one.
    #[serde(default)]
    pub max_tokens_inject: Option<u32>,
    /// The tier to request upstream.
    #[serde(default)]
    pub service_tier: Option<RequestedServiceTier>,
    /// Whether the organization allows a fallback to the model's registered fallback providers.
    /// Absent means false.
    #[serde(default)]
    pub fallback_enabled: bool,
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

/// A successful response that requires the key creator's user ID.
pub type AdmitAllowed = AdmitAllowedFor<Identity>;

/// A successful response that allows a null creator user ID.
pub type AdmitAllowedV2 = AdmitAllowedFor<IdentityV2>;

/// The 200 body shared by [`AdmitAllowed`] and [`AdmitAllowedV2`].
///
/// A route candidate whose `provider_type` this crate does not know is left out of `route` when
/// the body is read, and counted in [`Self::route_unknown_provider`]; any other
/// malformed candidate fails the whole body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "AdmitAllowed", try_from = "AdmitAllowedWire<I>")]
pub struct AdmitAllowedFor<I> {
    pub decision: Decision,
    pub status: Status,
    pub tier: Tier,
    pub org_id: Id,
    pub api_key_id: Id,
    pub identity: I,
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
struct AdmitAllowedWire<I> {
    decision: Decision,
    status: Status,
    tier: Tier,
    org_id: Id,
    api_key_id: Id,
    identity: I,
    #[serde(default)]
    dispatch: Dispatch,
    admission: AdmissionGrant,
    route: Vec<serde_json::Value>,
    catalog_version: i64,
    #[serde(default)]
    receipt: Option<Receipt>,
    request_id: Id,
}

impl<I> TryFrom<AdmitAllowedWire<I>> for AdmitAllowedFor<I> {
    type Error = String;

    fn try_from(w: AdmitAllowedWire<I>) -> Result<Self, String> {
        let mut route = Vec::with_capacity(w.route.len());
        let mut unknown = 0u32;
        for value in w.route {
            let known = match value.get("provider_type") {
                Some(t @ serde_json::Value::String(_)) => {
                    serde_json::from_value::<ServedProviderType>(t.clone()).is_ok()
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
            identity: w.identity,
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

impl<I> AdmitAllowedFor<I> {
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
    /// The API key reached its own spend limit.
    ApiKeyLimitExceeded,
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
    /// The request needs more context than the model allows for this organization
    /// ([`AdmitDenied::context_limit`] names the limit).
    ContextLengthExceeded,
    /// A code this version does not know; never produced, only read from a newer sender.
    #[serde(other)]
    Unknown,
}

impl ErrorCode {
    /// Every known code ([`Self::Unknown`] is not one).
    pub const ALL: [ErrorCode; 20] = [
        Self::InvalidKey,
        Self::KeyRevoked,
        Self::Inactive,
        Self::BudgetExhausted,
        Self::ApiKeyLimitExceeded,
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
        Self::ContextLengthExceeded,
    ];

    /// The HTTP status of a denial with this code.
    pub fn http_status(self) -> u16 {
        match self {
            Self::InvalidKey | Self::KeyRevoked | Self::Inactive => 401,
            Self::BudgetExhausted
            | Self::ApiKeyLimitExceeded
            | Self::Debt
            | Self::LimitZero
            | Self::InsufficientBudget => 402,
            Self::ModelNotAllowed => 403,
            Self::ModelNotFound => 404,
            Self::RequestIdReused | Self::AttemptReused | Self::RequestIdConflict => 409,
            Self::RateLimited | Self::ConcurrencyLimited => 429,
            Self::AdmissionRebuilding | Self::AdmissionUnavailable | Self::NoRoute => 503,
            Self::InvalidRequest | Self::ContextLengthExceeded => 400,
            Self::Unknown => 500,
        }
    }

    /// The fixed text of a denial with this code: no value is ever interpolated.
    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidKey => "The API key is not valid.",
            Self::KeyRevoked => "The API key was revoked.",
            Self::Inactive => "The API key, workspace or organization is not active.",
            Self::BudgetExhausted => "The budget is exhausted.",
            Self::ApiKeyLimitExceeded => "The API key reached its spend limit.",
            Self::Debt => "The organization is in debt.",
            Self::LimitZero => "No spending limit is available.",
            Self::InsufficientBudget => "The remaining budget does not cover this request.",
            Self::RequestIdReused => "The request id was already used.",
            Self::AttemptReused => "The attempt number was already used.",
            Self::RequestIdConflict => "The request id conflicts with an earlier request.",
            Self::RateLimited => "The rate limit is reached.",
            Self::ConcurrencyLimited => "The concurrency limit is reached.",
            Self::AdmissionRebuilding => "Admission is rebuilding for this organization.",
            Self::AdmissionUnavailable => "Admission is unavailable.",
            Self::InvalidRequest => "The request is not valid.",
            Self::ModelNotAllowed => "The model is not allowed for this key or organization.",
            Self::ModelNotFound => "The model is not known.",
            Self::NoRoute => "No provider can serve the model right now.",
            Self::ContextLengthExceeded => {
                "The request needs more context than the model allows for this organization."
            }
            Self::Unknown => "The request was denied.",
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
    /// A value this version does not know.
    #[serde(other)]
    Unknown,
}

/// Whether an `insufficient` denial counted pending reservations or only final spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DenialReason {
    Pending,
    Final,
    /// A value this version does not know.
    #[serde(other)]
    Unknown,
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
    /// With `context_length_exceeded`: the context, in tokens, the organization may use.
    #[serde(default)]
    pub context_limit: Option<u32>,
    /// The request's id; absent when the body could not be read far enough to have one.
    #[serde(default)]
    pub request_id: Option<Id>,
}

/// The contract fixtures: one JSON body per wire shape and per denial code, the same files the
/// tests of this crate check. A consumer enables the `fixtures` feature in its tests to check
/// its own output against them.
#[cfg(feature = "fixtures")]
pub mod fixtures {
    use super::ErrorCode;

    /// An [`AdmitRequest`](super::AdmitRequest).
    pub const REQUEST: &str = include_str!("../tests/fixtures/admit/request.json");

    /// An [`AdmitAllowed`](super::AdmitAllowed) body, by name: `allow`, `allow_dup`,
    /// `allow_degraded`.
    pub const ALLOWED: &[(&str, &str)] = &[
        ("allow", include_str!("../tests/fixtures/admit/allow.json")),
        (
            "allow_dup",
            include_str!("../tests/fixtures/admit/allow_dup.json"),
        ),
        (
            "allow_degraded",
            include_str!("../tests/fixtures/admit/allow_degraded.json"),
        ),
    ];

    /// An [`AdmitDenied`](super::AdmitDenied) body for every [`ErrorCode`].
    pub const DENIED: &[(ErrorCode, &str)] = &[
        (
            ErrorCode::AdmissionRebuilding,
            include_str!("../tests/fixtures/admit/denied_admission_rebuilding.json"),
        ),
        (
            ErrorCode::AdmissionUnavailable,
            include_str!("../tests/fixtures/admit/denied_admission_unavailable.json"),
        ),
        (
            ErrorCode::AttemptReused,
            include_str!("../tests/fixtures/admit/denied_attempt_reused.json"),
        ),
        (
            ErrorCode::ApiKeyLimitExceeded,
            include_str!("../tests/fixtures/admit/denied_api_key_limit_exceeded.json"),
        ),
        (
            ErrorCode::BudgetExhausted,
            include_str!("../tests/fixtures/admit/denied_budget_exhausted.json"),
        ),
        (
            ErrorCode::ConcurrencyLimited,
            include_str!("../tests/fixtures/admit/denied_concurrency_limited.json"),
        ),
        (
            ErrorCode::ContextLengthExceeded,
            include_str!("../tests/fixtures/admit/denied_context_length_exceeded.json"),
        ),
        (
            ErrorCode::Debt,
            include_str!("../tests/fixtures/admit/denied_debt.json"),
        ),
        (
            ErrorCode::Inactive,
            include_str!("../tests/fixtures/admit/denied_inactive.json"),
        ),
        (
            ErrorCode::InsufficientBudget,
            include_str!("../tests/fixtures/admit/denied_insufficient_budget.json"),
        ),
        (
            ErrorCode::InvalidKey,
            include_str!("../tests/fixtures/admit/denied_invalid_key.json"),
        ),
        (
            ErrorCode::InvalidRequest,
            include_str!("../tests/fixtures/admit/denied_invalid_request.json"),
        ),
        (
            ErrorCode::KeyRevoked,
            include_str!("../tests/fixtures/admit/denied_key_revoked.json"),
        ),
        (
            ErrorCode::LimitZero,
            include_str!("../tests/fixtures/admit/denied_limit_zero.json"),
        ),
        (
            ErrorCode::ModelNotAllowed,
            include_str!("../tests/fixtures/admit/denied_model_not_allowed.json"),
        ),
        (
            ErrorCode::ModelNotFound,
            include_str!("../tests/fixtures/admit/denied_model_not_found.json"),
        ),
        (
            ErrorCode::NoRoute,
            include_str!("../tests/fixtures/admit/denied_no_route.json"),
        ),
        (
            ErrorCode::RateLimited,
            include_str!("../tests/fixtures/admit/denied_rate_limited.json"),
        ),
        (
            ErrorCode::RequestIdConflict,
            include_str!("../tests/fixtures/admit/denied_request_id_conflict.json"),
        ),
        (
            ErrorCode::RequestIdReused,
            include_str!("../tests/fixtures/admit/denied_request_id_reused.json"),
        ),
    ];
}
