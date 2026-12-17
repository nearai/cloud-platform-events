//! Registries of the v3 schema: closed enum sets, numeric code tables, scope kinds and
//! window ids. Adding a value is additive (consumers deploy first); changing or removing
//! one is a breaking change.

use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

macro_rules! wire_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[non_exhaustive]
        pub enum $name {
            $($(#[$vm])* #[serde(rename = $s)] $var),+
        }

        impl $name {
            /// Every wire value, in declaration order.
            pub const NAMES: &'static [&'static str] = &[$($s),+];

            /// The wire value.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$var => $s),+
                }
            }
        }
    };
}

wire_enum! {
    /// Header `type`. Each type has its own `schema_version`.
    EventType {
        Usage = "usage",
        Telemetry = "telemetry",
        Signature = "signature",
        BalanceChange = "balance_change",
        /// A flat per-request record: no `header`/`payload` nesting.
        BiRequest = "bi_request",
    }
}

impl EventType {
    /// Current `schema_version` of the type: usage 3, the others 1.
    pub fn schema_version(self) -> u16 {
        match self {
            Self::Usage => 3,
            Self::Telemetry | Self::Signature | Self::BalanceChange | Self::BiRequest => 1,
        }
    }
}

wire_enum! {
    /// Signature algorithm of a receipt or a balance-change record.
    SigAlg { Ed25519 = "ed25519" }
}

wire_enum! {
    /// Algorithm of a stored response signature, as the engine reported it.
    SignatureAlg { Ecdsa = "ecdsa", Ed25519 = "ed25519" }
}

wire_enum! {
    /// Deployment environment.
    Env { Prod = "prod", Staging = "staging", Dev = "dev" }
}

wire_enum! {
    /// Producer service.
    Service {
        CloudApi = "cloud_api",
        Gateway = "gateway",
        InferenceProxy = "inference_proxy",
        CpService = "cp_service",
        LegacyWorker = "legacy_worker",
    }
}

wire_enum! {
    /// Kind of product billed.
    Product {
        Chat = "chat",
        Completion = "completion",
        Embedding = "embedding",
        Image = "image",
        Audio = "audio",
        WebSearch = "web_search",
        Tool = "tool",
        BatchItem = "batch_item",
    }
}

wire_enum! {
    /// Billing meter of one line.
    Meter {
        InputTokens = "input_tokens",
        OutputTokens = "output_tokens",
        CachedInputTokens = "cached_input_tokens",
        CacheWriteTokens = "cache_write_tokens",
        ReasoningTokens = "reasoning_tokens",
        Images = "images",
        AudioSeconds = "audio_seconds",
        SearchCalls = "search_calls",
        ToolCalls = "tool_calls",
    }
}

wire_enum! {
    /// Unit of a meter quantity.
    MeterUnit { Token = "token", Image = "image", Second = "second", Call = "call" }
}

wire_enum! {
    /// Billing status of a usage event.
    UsageStatus {
        Ok = "ok",
        ClientCancelled = "client_cancelled",
        UpstreamErrorBilled = "upstream_error_billed",
        /// Final event of a request whose last admitted attempt ended without a bill.
        NotBilled = "not_billed",
    }
}

wire_enum! {
    /// How the request ended.
    Outcome {
        Completed = "completed",
        AbortedClient = "aborted_client",
        AbortedUpstream = "aborted_upstream",
        ErrorUnbilled = "error_unbilled",
    }
}

wire_enum! {
    /// What the quantities were measured from.
    BillingBasis {
        Actual = "actual",
        /// A client abort after upstream prefill started, billed at the prefill input tokens.
        InputOnly = "input_only",
    }
}

wire_enum! {
    /// Whether an `admit` call covered the event.
    AdmissionPath { Admitted = "admitted", Unadmitted = "unadmitted" }
}

wire_enum! {
    /// Tier returned by `admit`: processing order and lane only.
    Tier { Unmetered = "unmetered", Headroom = "headroom", Near = "near" }
}

impl Tier {
    /// Stored code: 0 unmetered, 1 headroom, 2 near.
    pub fn code(self) -> u8 {
        match self {
            Self::Unmetered => 0,
            Self::Headroom => 1,
            Self::Near => 2,
        }
    }
}

wire_enum! {
    /// Admission outcome seen by the producer, as telemetry carries it.
    AdmitStatus {
        Ok = "ok",
        Dup = "dup",
        Closed = "closed",
        Stop = "stop",
        Insufficient = "insufficient",
        Rate = "rate",
        Concurrency = "concurrency",
        Reused = "reused",
        Conflict = "conflict",
        NotReached = "not_reached",
        CpUnavailable = "cp_unavailable",
        Degraded = "degraded",
    }
}

wire_enum! {
    /// Error class of a request. Never upstream text.
    ErrorType {
        None = "none",
        InvalidRequest = "invalid_request",
        Auth = "auth",
        Budget = "budget",
        RateLimited = "rate_limited",
        UpstreamError = "upstream_error",
        UpstreamTimeout = "upstream_timeout",
        ClientCancelled = "client_cancelled",
        Internal = "internal",
        Other = "other",
    }
}

wire_enum! {
    /// Cache result of a request.
    CacheState { Hit = "hit", Miss = "miss", None = "none" }
}

/// Where a ledger record came from (`src_kind` column).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SrcKind {
    Kafka = 1,
    Kinesis = 2,
    Sqs = 3,
    Spill = 4,
    ArchiveReplay = 5,
    Legacy = 6,
}

impl SrcKind {
    /// The stored code.
    pub fn code(self) -> i16 {
        self as i16
    }

    /// The kind with this stored code.
    pub fn from_code(code: i16) -> Option<Self> {
        Some(match code {
            1 => Self::Kafka,
            2 => Self::Kinesis,
            3 => Self::Sqs,
            4 => Self::Spill,
            5 => Self::ArchiveReplay,
            6 => Self::Legacy,
            _ => return None,
        })
    }

    /// Whether a first disposal of this source moves `applied` and `parked`: the active usage
    /// transports (kafka, kinesis, sqs). Spill copies are drained into the transport and arrive
    /// with its kind. Archive replay and legacy never move them.
    pub fn moves_applied(self) -> bool {
        matches!(self, Self::Kafka | Self::Kinesis | Self::Sqs)
    }
}

/// Why the ledger rejected a record finally (`usage_rejected.reason_code`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReasonCode {
    TooOld = 1,
    TooNew = 2,
    DedupeConflict = 3,
    BadReceipt = 4,
    Implausible = 5,
    UnknownPriceVersion = 6,
    MissingRequestId = 7,
    DedupeMismatch = 8,
    OrgUnknown = 9,
    WrittenOff = 10,
    CostMismatch = 11,
    /// The record was already booked from a legacy-format message.
    LegacyBooked = 12,
}

impl ReasonCode {
    /// The stored code.
    pub fn code(self) -> i16 {
        self as i16
    }

    /// The reason with this stored code.
    pub fn from_code(code: i16) -> Option<Self> {
        Some(match code {
            1 => Self::TooOld,
            2 => Self::TooNew,
            3 => Self::DedupeConflict,
            4 => Self::BadReceipt,
            5 => Self::Implausible,
            6 => Self::UnknownPriceVersion,
            7 => Self::MissingRequestId,
            8 => Self::DedupeMismatch,
            9 => Self::OrgUnknown,
            10 => Self::WrittenOff,
            11 => Self::CostMismatch,
            12 => Self::LegacyBooked,
            _ => return None,
        })
    }
}

/// Kind of a budget or rate scope (`scope_kind` smallint). Values 8 and above are future
/// composite kinds: they are additive, so a reader accepts any value and asks
/// [`ScopeKind::name`] whether it knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ScopeKind(pub u16);

impl ScopeKind {
    pub const ORG: Self = Self(0);
    pub const KEY: Self = Self(1);
    pub const WORKSPACE: Self = Self(2);
    pub const PROJECT: Self = Self(3);
    pub const MODEL: Self = Self(4);
    pub const TAG: Self = Self(5);
    pub const PAYER: Self = Self(6);
    pub const KEY_MODEL: Self = Self(7);

    /// Name of a registered kind (0 to 7).
    pub fn name(self) -> Option<&'static str> {
        Some(match self.0 {
            0 => "org",
            1 => "key",
            2 => "workspace",
            3 => "project",
            4 => "model",
            5 => "tag",
            6 => "payer",
            7 => "key_model",
            _ => return None,
        })
    }

    /// Whether the value fits the `smallint` column.
    pub fn fits_smallint(self) -> bool {
        self.0 <= i16::MAX as u16
    }
}

/// Window of a scope counter, classified by `window_id` range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowKind {
    /// `0`: lifetime, balance, no window.
    Lifetime,
    /// `100001..=999912`: UTC month `YYYYMM`.
    Month,
    /// `10000101..=99991231`: UTC day `YYYYMMDD`.
    Day,
    /// `100000000..=199999999`: reserved, ISO week from Monday, `100000000 + YYYYMMDD`.
    Week,
    /// `200000000..=299999999`: reserved, custom billing cycle start, `200000000 + YYYYMMDD`.
    Cycle,
    /// `1000000000..=2147483647`: reserved, UTC hour `YYYYMMDDHH`.
    Hour,
}

impl WindowKind {
    /// The kind a `window_id` belongs to, or `None` outside every range.
    pub fn of(window_id: i32) -> Option<Self> {
        Some(match window_id {
            0 => Self::Lifetime,
            100_001..=999_912 => Self::Month,
            10_000_101..=99_991_231 => Self::Day,
            100_000_000..=199_999_999 => Self::Week,
            200_000_000..=299_999_999 => Self::Cycle,
            1_000_000_000..=i32::MAX => Self::Hour,
            _ => return None,
        })
    }

    /// The `window_id` of the window that holds `at` (UTC). Only the kinds v1 produces
    /// (lifetime, month, day) have one; the reserved kinds return `None`.
    pub fn window_id_at(self, at: Timestamp) -> Option<i32> {
        let z = at.to_zoned(TimeZone::UTC);
        let (y, m, d) = (
            i32::from(z.year()),
            i32::from(z.month()),
            i32::from(z.day()),
        );
        if y < 1000 && self != Self::Lifetime {
            return None;
        }
        match self {
            Self::Lifetime => Some(0),
            Self::Month => Some(y * 100 + m),
            Self::Day => Some(y * 10_000 + m * 100 + d),
            Self::Week | Self::Cycle | Self::Hour => None,
        }
    }
}

/// Windows every scope of `kind` carries a row for: org {lifetime}; key {day, month}. Kinds
/// above `key` have no default windows: a row exists only when a limit is configured.
pub fn window_kinds(kind: ScopeKind) -> &'static [WindowKind] {
    match kind {
        ScopeKind::ORG => &[WindowKind::Lifetime],
        ScopeKind::KEY => &[WindowKind::Day, WindowKind::Month],
        _ => &[],
    }
}
