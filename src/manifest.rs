//! The field allow-list: the single list of every field a v3 record may carry, with its type,
//! class and bounds, and the JSON Schema generated from it.
//!
//! A field is an id, enum, count, duration, ts, money, ver or digest. There is no free-text
//! class: every string field is a UUID, a timestamp, a closed enum, a hex or base64 digest, a
//! decimal integer, or a bounded identifier of printable ASCII without spaces. Adding a field
//! needs a privacy approver. The committed schema is `schema/events-v3.schema.json`; a test
//! regenerates it and fails on any difference (`UPDATE_SCHEMA=1 cargo test` rewrites it).

use serde_json::{json, Map, Value};

use crate::balance_change::BalanceChangeRecord;
use crate::ids::MAX_ATTEMPT;
use crate::money::MAX_JSON_INT;
use crate::registry::{
    AdmissionPath, AdmitStatus, BillingBasis, CacheState, Env, ErrorType, EventType, Meter,
    MeterUnit, Outcome, Product, Service, SigAlg, SignatureAlg, Tier, UsageStatus,
};
use crate::usage_v2::SignatureKind;
use crate::v3::{
    BiRequest, SignatureRecord, TelemetryRecord, UsageRecord, MAX_BILLED_ATTEMPTS,
    MAX_CREDIT_SHARES, MAX_METERS, MAX_RECORD_BYTES, MAX_SCOPES,
};

/// What a field is. There is deliberately no variant for free text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Id,
    Enum,
    Count,
    Duration,
    Ts,
    Money,
    Ver,
    Digest,
}

impl Class {
    /// Every class.
    pub const ALL: &'static [Class] = &[
        Class::Id,
        Class::Enum,
        Class::Count,
        Class::Duration,
        Class::Ts,
        Class::Money,
        Class::Ver,
        Class::Digest,
    ];

    /// The name used in the schema (`x-class`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Enum => "enum",
            Self::Count => "count",
            Self::Duration => "duration",
            Self::Ts => "ts",
            Self::Money => "money",
            Self::Ver => "ver",
            Self::Digest => "digest",
        }
    }
}

/// The characters a bounded string may use. None allows a space or a character a URL needs
/// beyond `:`, `/` and `@`, so a sentence or a query string never fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharSet {
    /// A producer or key identifier: `^[A-Za-z0-9][A-Za-z0-9._:-]*$`.
    Ident,
    /// A catalog id (model, provider): an `Ident` that may also use `/`, `@` and `+`.
    CatalogId,
    /// A routing key: lowercase hex, `-` and `:`.
    PartitionKey,
    /// A dp: `^[a-z][a-z0-9-]{0,15}$`.
    Dp,
    /// A lease holder: a dp, optionally `:<shard>`, a shard having no leading zero.
    Holder,
    /// Standard padded base64.
    Base64,
    /// A signature or address kept as received: `^[A-Za-z0-9+/=._:@-]+$`.
    Opaque,
}

impl CharSet {
    fn pattern(self) -> &'static str {
        match self {
            Self::Ident => "^[A-Za-z0-9][A-Za-z0-9._:-]*$",
            Self::CatalogId => "^[A-Za-z0-9][A-Za-z0-9._:/@+-]*$",
            Self::PartitionKey => "^[0-9a-f:-]+$",
            Self::Dp => "^[a-z][a-z0-9-]{0,15}$",
            Self::Holder => "^[a-z][a-z0-9-]{0,15}(:(0|[1-9][0-9]{0,5}))?$",
            Self::Opaque => "^[A-Za-z0-9+/=._:@-]+$",
            Self::Base64 => {
                "^([A-Za-z0-9+/]{4})*([A-Za-z0-9+/]{4}|[A-Za-z0-9+/]{3}=|[A-Za-z0-9+/]{2}==)$"
            }
        }
    }

    fn accepts(self, s: &str) -> bool {
        let b = s.as_bytes();
        let ident = |c: &u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b':' | b'-');
        match self {
            Self::Ident => b.first().is_some_and(u8::is_ascii_alphanumeric) && b.iter().all(ident),
            Self::CatalogId => {
                b.first().is_some_and(u8::is_ascii_alphanumeric)
                    && b.iter()
                        .all(|c| ident(c) || matches!(c, b'/' | b'@' | b'+'))
            }
            Self::PartitionKey => b
                .iter()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f' | b':' | b'-')),
            Self::Dp => crate::ids::is_dp(s),
            Self::Holder => crate::ids::holder_shard(s).is_some(),
            Self::Opaque => b
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || b"+/=._:@-".contains(c)),
            Self::Base64 => {
                let body = s.trim_end_matches('=');
                b.len() & 3 == 0
                    && b.len() - body.len() <= 2
                    && !body.is_empty()
                    && body
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/')
            }
        }
    }
}

/// The type and bounds of a field.
#[derive(Clone, Copy, Debug)]
pub enum Ty {
    Uuid,
    Ts,
    Bool,
    Int {
        min: i64,
        max: i64,
    },
    /// 1 to `max` bytes of `set`.
    Str {
        max: usize,
        set: CharSet,
    },
    /// Exactly `n` lowercase hex digits.
    Hex(usize),
    Enum(&'static [&'static str]),
    /// An `i64` as a canonical decimal string.
    Decimal,
    Array {
        min: usize,
        max: usize,
        item: &'static Ty,
    },
    Object(&'static [Field]),
}

/// One allowed field. `nullable` fields may be absent or null.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    pub ty: Ty,
    /// `None` only for an object, whose own fields carry classes.
    pub class: Option<Class>,
    pub nullable: bool,
}

const fn f(name: &'static str, ty: Ty, class: Class) -> Field {
    Field {
        name,
        ty,
        class: Some(class),
        nullable: false,
    }
}

const fn n(name: &'static str, ty: Ty, class: Class) -> Field {
    Field {
        name,
        ty,
        class: Some(class),
        nullable: true,
    }
}

const fn obj(name: &'static str, fields: &'static [Field]) -> Field {
    Field {
        name,
        ty: Ty::Object(fields),
        class: None,
        nullable: false,
    }
}

const fn int(min: i64, max: i64) -> Ty {
    Ty::Int { min, max }
}

const fn string(max: usize, set: CharSet) -> Ty {
    Ty::Str { max, set }
}

const U32: Ty = int(0, u32::MAX as i64);
const ATTEMPT: Ty = int(0, MAX_ATTEMPT as i64);
const SAFE: Ty = int(0, MAX_JSON_INT);
const SIGNED_SAFE: Ty = int(-MAX_JSON_INT, MAX_JSON_INT);
const RESIDENCY: Ty = Ty::Str {
    max: 16,
    set: CharSet::Dp,
};
const DP: Ty = Ty::Str {
    max: 16,
    set: CharSet::Dp,
};

const STOP_REASONS: &[&str] = &[
    "completed",
    "incomplete",
    "length",
    "content_filter",
    "client_disconnect",
    "provider_error",
    "timeout",
    "tool_calls",
    "stop",
    "rate_limited",
    "other",
];
const SERVICE_TIERS: &[&str] = &["default", "flex", "priority", "unknown"];
const REQUESTED_SERVICE_TIERS: &[&str] = &["default", "flex", "priority"];

const PRODUCER: &[Field] = &[
    f("service", Ty::Enum(Service::NAMES), Class::Enum),
    f("instance_id", string(63, CharSet::Ident), Class::Id),
    f("incarnation", string(100, CharSet::Ident), Class::Id),
    f("build", Ty::Hex(40), Class::Digest),
];

/// Header fields, common to every record. `type` and `schema_version` are fixed per record
/// kind in the schema.
pub const HEADER: &[Field] = &[
    f("type", Ty::Enum(EventType::NAMES), Class::Enum),
    f("schema_version", int(1, u16::MAX as i64), Class::Ver),
    f("env", Ty::Enum(Env::NAMES), Class::Enum),
    f("org_id", Ty::Uuid, Class::Id),
    f(
        "partition_key",
        string(80, CharSet::PartitionKey),
        Class::Id,
    ),
    f("producer_host_id", string(64, CharSet::Ident), Class::Id),
    obj("producer", PRODUCER),
    f("occurred_at", Ty::Ts, Class::Ts),
    f("emitted_at", Ty::Ts, Class::Ts),
    n("trace_id", Ty::Hex(32), Class::Id),
    n("residency", RESIDENCY, Class::Id),
];

/// The top-level fields a usage record repeats from its header, so a lake table can partition
/// and sort on flat columns. Optional now, required in a future major: a record written before
/// 3.4.0 has neither, so each may be absent but never null. When present each must equal the
/// header's value. A 3.4 producer always emits both.
pub const USAGE_KEYS: &[Field] = &[
    f("occurred_at", Ty::Ts, Class::Ts),
    f("org_id", Ty::Uuid, Class::Id),
];

const FLAT_PRODUCER: &[Field] = &[
    f("service", Ty::Enum(Service::NAMES), Class::Enum),
    f("build", Ty::Hex(40), Class::Digest),
];

/// Top-level fields of a `bi_request` record before the request fields, which are
/// [`TELEMETRY`]. `event_type` and `schema_version` are fixed in the schema.
pub const BI_HEAD: &[Field] = &[
    f("event_type", Ty::Enum(EventType::NAMES), Class::Enum),
    f("schema_version", int(1, u16::MAX as i64), Class::Ver),
    f("event_id", Ty::Uuid, Class::Id),
    f("occurred_at", Ty::Ts, Class::Ts),
    f("org_id", Ty::Uuid, Class::Id),
    f("env", Ty::Enum(Env::NAMES), Class::Enum),
    obj("producer", FLAT_PRODUCER),
];

const CREDIT_SHARE: &[Field] = &[
    f("source", int(0, i16::MAX as i64), Class::Enum),
    f("nano", SAFE, Class::Money),
];

/// Fields of a booked usage lake row (not a wire record).
pub const BOOKED_USAGE_ROW: &[Field] = &[
    f("occurred_at", Ty::Ts, Class::Ts),
    f("org_id", Ty::Uuid, Class::Id),
    f("request_id", Ty::Uuid, Class::Id),
    f("attempt", ATTEMPT, Class::Count),
    f("booked_at", Ty::Ts, Class::Ts),
    n("workspace_id", Ty::Uuid, Class::Id),
    n("api_key_id", Ty::Uuid, Class::Id),
    f("product", Ty::Enum(Product::NAMES), Class::Enum),
    f("model_id", string(128, CharSet::CatalogId), Class::Id),
    n("provider_id", string(64, CharSet::CatalogId), Class::Id),
    f("outcome", Ty::Enum(Outcome::NAMES), Class::Enum),
    f("billing_basis", Ty::Enum(BillingBasis::NAMES), Class::Enum),
    f("status", Ty::Enum(UsageStatus::NAMES), Class::Enum),
    f(
        "meters",
        Ty::Array {
            min: 0,
            max: MAX_METERS,
            item: &Ty::Object(METER_LINE),
        },
        Class::Count,
    ),
    f("catalog_version", SAFE, Class::Ver),
    f("gross_nano", SAFE, Class::Money),
    f("charged_nano", SAFE, Class::Money),
    f(
        "credit_split",
        Ty::Array {
            min: 0,
            max: MAX_CREDIT_SHARES,
            item: &Ty::Object(CREDIT_SHARE),
        },
        Class::Money,
    ),
    f("org_seq", SAFE, Class::Ver),
];

const SCOPE: &[Field] = &[
    f("kind", int(0, i16::MAX as i64), Class::Enum),
    f("id", Ty::Uuid, Class::Id),
    f(
        "window_id",
        int(i32::MIN as i64, i32::MAX as i64),
        Class::Id,
    ),
];

const METER_LINE: &[Field] = &[
    f("meter", Ty::Enum(Meter::NAMES), Class::Enum),
    f("qty", SAFE, Class::Count),
    f("unit", Ty::Enum(MeterUnit::NAMES), Class::Enum),
];

const ADMISSION: &[Field] = &[
    f("path", Ty::Enum(AdmissionPath::NAMES), Class::Enum),
    f("tier", Ty::Enum(Tier::NAMES), Class::Enum),
    f("final", Ty::Bool, Class::Enum),
    n(
        "billed_attempts",
        Ty::Array {
            min: 0,
            max: MAX_BILLED_ATTEMPTS,
            item: &ATTEMPT,
        },
        Class::Count,
    ),
    f("est_micro", SAFE, Class::Money),
    f("cost_micro", SAFE, Class::Money),
    f(
        "scopes",
        Ty::Array {
            min: 0,
            max: MAX_SCOPES,
            item: &Ty::Object(SCOPE),
        },
        Class::Id,
    ),
    n(
        "holder",
        Ty::Str {
            max: 32,
            set: CharSet::Holder,
        },
        Class::Id,
    ),
    n("reserved_attempt", ATTEMPT, Class::Count),
];

const RECEIPT: &[Field] = &[
    f("kid", string(32, CharSet::Ident), Class::Id),
    f("alg", Ty::Enum(SigAlg::NAMES), Class::Enum),
    f(
        "sig",
        Ty::Str {
            max: 128,
            set: CharSet::Base64,
        },
        Class::Digest,
    ),
    f("org_id", Ty::Uuid, Class::Id),
    f("key_id", Ty::Uuid, Class::Id),
    f("host_id", string(64, CharSet::Ident), Class::Id),
    f("key_epoch", SIGNED_SAFE, Class::Ver),
    f("issued_at", Ty::Ts, Class::Ts),
    f("exp", Ty::Ts, Class::Ts),
];

/// Usage payload fields (`schema_version` 3).
pub const USAGE: &[Field] = &[
    f("request_id", Ty::Uuid, Class::Id),
    f("attempt", ATTEMPT, Class::Count),
    f("dp", DP, Class::Id),
    n("api_key_id", Ty::Uuid, Class::Id),
    n("workspace_id", Ty::Uuid, Class::Id),
    f("product", Ty::Enum(Product::NAMES), Class::Enum),
    f("model_id", string(128, CharSet::CatalogId), Class::Id),
    n("provider_id", string(64, CharSet::CatalogId), Class::Id),
    n(
        "provider_service_tier",
        Ty::Enum(SERVICE_TIERS),
        Class::Enum,
    ),
    n(
        "requested_service_tier",
        Ty::Enum(REQUESTED_SERVICE_TIERS),
        Class::Enum,
    ),
    n("stop_reason", Ty::Enum(STOP_REASONS), Class::Enum),
    f("status", Ty::Enum(UsageStatus::NAMES), Class::Enum),
    f("outcome", Ty::Enum(Outcome::NAMES), Class::Enum),
    f("billing_basis", Ty::Enum(BillingBasis::NAMES), Class::Enum),
    f("parts", int(1, u16::MAX as i64), Class::Count),
    f(
        "meters",
        Ty::Array {
            min: 0,
            max: MAX_METERS,
            item: &Ty::Object(METER_LINE),
        },
        Class::Count,
    ),
    f("catalog_version", SAFE, Class::Ver),
    f("gross_nano", SAFE, Class::Money),
    n("provider_discount_bp", int(0, 10_000), Class::Count),
    obj("admission", ADMISSION),
    Field {
        name: "receipt",
        ty: Ty::Object(RECEIPT),
        class: None,
        nullable: true,
    },
    n("ttft_ms", U32, Class::Duration),
    n("duration_ms", U32, Class::Duration),
    n("itl_ms", U32, Class::Duration),
];

/// Telemetry payload fields (`schema_version` 1).
pub const TELEMETRY: &[Field] = &[
    f("request_id", Ty::Uuid, Class::Id),
    n("attempt", ATTEMPT, Class::Count),
    f("dp", DP, Class::Id),
    n("api_key_id", Ty::Uuid, Class::Id),
    n("workspace_id", Ty::Uuid, Class::Id),
    n("product", Ty::Enum(Product::NAMES), Class::Enum),
    n("model_id", string(128, CharSet::CatalogId), Class::Id),
    f("admit_status", Ty::Enum(AdmitStatus::NAMES), Class::Enum),
    f("http_status", int(100, 599), Class::Count),
    f("error_type", Ty::Enum(ErrorType::NAMES), Class::Enum),
    n("tier", Ty::Enum(Tier::NAMES), Class::Enum),
    n("ttft_ms", U32, Class::Duration),
    n("duration_ms", U32, Class::Duration),
    n("queue_ms", U32, Class::Duration),
    n(
        "meters",
        Ty::Array {
            min: 0,
            max: MAX_METERS,
            item: &Ty::Object(METER_LINE),
        },
        Class::Count,
    ),
    f("cache", Ty::Enum(CacheState::NAMES), Class::Enum),
];

/// Signature payload fields (`schema_version` 1).
pub const SIGNATURE: &[Field] = &[
    f("request_id", Ty::Uuid, Class::Id),
    f("attempt", ATTEMPT, Class::Count),
    f("alg", Ty::Enum(SignatureAlg::NAMES), Class::Enum),
    f("chat_id", string(255, CharSet::Ident), Class::Id),
    f("text", string(320, CharSet::CatalogId), Class::Digest),
    f("signature", string(1024, CharSet::Opaque), Class::Digest),
    f("signing_address", string(255, CharSet::Opaque), Class::Id),
    f(
        "signature_kind",
        Ty::Enum(SignatureKind::NAMES),
        Class::Enum,
    ),
    f("created_at", Ty::Ts, Class::Ts),
];

const BC_SIG: &[Field] = &[
    f("kid", string(32, CharSet::Ident), Class::Id),
    f("alg", Ty::Enum(SigAlg::NAMES), Class::Enum),
    f(
        "sig",
        Ty::Str {
            max: 128,
            set: CharSet::Base64,
        },
        Class::Digest,
    ),
];

/// Balance-change payload fields (`schema_version` 1). Money is a decimal string.
pub const BALANCE_CHANGE: &[Field] = &[
    f("dp", DP, Class::Id),
    f("scope_kind", int(0, i16::MAX as i64), Class::Enum),
    f("scope_id", Ty::Uuid, Class::Id),
    f(
        "window_id",
        int(i32::MIN as i64, i32::MAX as i64),
        Class::Id,
    ),
    f("ver", SAFE, Class::Ver),
    f("risk_class", int(0, 1), Class::Enum),
    f("verdict", int(0, 1), Class::Enum),
    n("stop_reason", int(1, 4), Class::Enum),
    f("tier", int(0, 2), Class::Enum),
    f("epoch", SAFE, Class::Ver),
    f("remaining_nano", Ty::Decimal, Class::Money),
    f("applied_micro", Ty::Decimal, Class::Money),
    f("parked_micro", Ty::Decimal, Class::Money),
    f("x_nano", Ty::Decimal, Class::Money),
    f("threshold_nano", Ty::Decimal, Class::Money),
    f("cfg", Ty::Bool, Class::Enum),
    f("deleted", Ty::Bool, Class::Enum),
    obj("sig", BC_SIG),
];

/// The record kinds that have a payload manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecordKind {
    Usage,
    Telemetry,
    Signature,
    BalanceChange,
    /// Flat: the request fields sit beside [`BI_HEAD`], with no header or payload.
    BiRequest,
}

impl RecordKind {
    /// Every kind, in schema order.
    pub const ALL: &'static [RecordKind] = &[
        RecordKind::Usage,
        RecordKind::Telemetry,
        RecordKind::Signature,
        RecordKind::BalanceChange,
        RecordKind::BiRequest,
    ];

    /// The header `type`.
    pub fn event_type(self) -> EventType {
        match self {
            Self::Usage => EventType::Usage,
            Self::Telemetry => EventType::Telemetry,
            Self::Signature => EventType::Signature,
            Self::BalanceChange => EventType::BalanceChange,
            Self::BiRequest => EventType::BiRequest,
        }
    }

    /// The payload fields; for a flat record, the fields after [`BI_HEAD`].
    pub fn payload(self) -> &'static [Field] {
        match self {
            Self::Usage => USAGE,
            Self::Telemetry | Self::BiRequest => TELEMETRY,
            Self::Signature => SIGNATURE,
            Self::BalanceChange => BALANCE_CHANGE,
        }
    }
}

const UUID_PATTERN: &str = "^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$";
const TS_PATTERN: &str = "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}\\.[0-9]{6}Z$";
const DECIMAL_PATTERN: &str = "^(0|-?[1-9][0-9]*)$";

fn ty_schema(ty: &Ty) -> Value {
    match ty {
        Ty::Uuid => json!({"type": "string", "format": "uuid", "pattern": UUID_PATTERN,
            "minLength": 36, "maxLength": 36}),
        Ty::Ts => json!({"type": "string", "format": "date-time", "pattern": TS_PATTERN,
            "minLength": 27, "maxLength": 27}),
        Ty::Bool => json!({"type": "boolean"}),
        Ty::Int { min, max } => json!({"type": "integer", "minimum": min, "maximum": max}),
        Ty::Str { max, set } => json!({"type": "string", "minLength": 1, "maxLength": max,
            "pattern": set.pattern()}),
        Ty::Hex(len) => json!({"type": "string", "minLength": len, "maxLength": len,
            "pattern": format!("^[0-9a-f]{{{len}}}$")}),
        Ty::Enum(values) => json!({"type": "string", "enum": values}),
        Ty::Decimal => json!({"type": "string", "minLength": 1, "maxLength": 20,
            "pattern": DECIMAL_PATTERN}),
        Ty::Array { min, max, item } => json!({"type": "array", "minItems": min,
            "maxItems": max, "items": ty_schema(item)}),
        Ty::Object(fields) => object_schema(fields, &Map::new()),
    }
}

fn field_schema(field: &Field) -> Value {
    let mut s = ty_schema(&field.ty);
    if field.nullable {
        s = json!({"anyOf": [s, {"type": "null"}]});
    }
    if let (Some(class), Value::Object(m)) = (field.class, &mut s) {
        m.insert("x-class".into(), json!(class.as_str()));
    }
    s
}

/// An object schema over `fields`; `fixed` replaces the schema of a named property.
fn object_schema(fields: &[Field], fixed: &Map<String, Value>) -> Value {
    let mut props = Map::new();
    let mut required = Vec::new();
    for field in fields {
        let schema = fixed
            .get(field.name)
            .cloned()
            .unwrap_or_else(|| field_schema(field));
        props.insert(field.name.to_owned(), schema);
        if !field.nullable {
            required.push(field.name);
        }
    }
    json!({"type": "object", "properties": props, "required": required,
        "additionalProperties": false})
}

fn record_schema(kind: RecordKind) -> Value {
    let t = kind.event_type();
    let version = json!({"const": t.schema_version(), "x-class": "ver"});
    if kind == RecordKind::BiRequest {
        let mut fixed = Map::new();
        fixed.insert(
            "event_type".into(),
            json!({"const": t.as_str(), "x-class": "enum"}),
        );
        fixed.insert("schema_version".into(), version);
        return object_schema(&bi_request_fields(), &fixed);
    }
    let mut fixed = Map::new();
    fixed.insert(
        "type".into(),
        json!({"const": t.as_str(), "x-class": "enum"}),
    );
    fixed.insert("schema_version".into(), version);
    let mut props = Map::new();
    let mut required = Vec::new();
    if kind == RecordKind::Usage {
        for field in USAGE_KEYS {
            props.insert(field.name.to_owned(), field_schema(field));
        }
    }
    props.insert("header".into(), object_schema(HEADER, &fixed));
    props.insert("payload".into(), object_schema(kind.payload(), &Map::new()));
    required.extend(["header", "payload"]);
    json!({"type": "object", "properties": props, "required": required,
        "additionalProperties": false})
}

/// Every top-level field of a `bi_request` record, in wire order.
fn bi_request_fields() -> Vec<Field> {
    BI_HEAD.iter().chain(TELEMETRY).copied().collect()
}

/// The JSON Schema of every v3 record, generated from the manifest. Producers in any language
/// validate their records against it in CI. `additionalProperties` is false here: producers
/// must not emit a field the manifest lacks, although the ledger tolerates one it did not ask
/// for (it keeps it in `envelope_extra`).
pub fn schema() -> Value {
    let mut defs = Map::new();
    let mut one_of = Vec::new();
    for kind in RecordKind::ALL {
        let name = format!("{}_record", kind.event_type().as_str());
        one_of.push(json!({"$ref": format!("#/$defs/{name}")}));
        defs.insert(name, record_schema(*kind));
    }
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "cloud-platform-events v3 records",
        "description": "Generated from the field manifest; do not edit.",
        "oneOf": one_of,
        "$defs": defs,
    })
}

/// The JSON Schema of the lake rows (not wire records), generated from the manifest. Kept
/// apart from [`schema`] so a lake row never counts as a wire record.
pub fn lake_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "cloud-platform-events lake rows",
        "description": "Generated from the field manifest; do not edit.",
        "oneOf": [{"$ref": "#/$defs/booked_usage_row"}],
        "$defs": {"booked_usage_row": object_schema(BOOKED_USAGE_ROW, &Map::new())},
    })
}

/// Checks a serialized booked usage row against the manifest, field by field: types, ranges,
/// charsets, array sizes and unknown fields. `Err` names the first offending path.
pub fn conforms_lake_row(row: &Value) -> Result<(), String> {
    match row {
        Value::Object(map) => check_object(BOOKED_USAGE_ROW, map, "row"),
        _ => Err("row: not an object".into()),
    }
}

/// [`lake_schema`] as the pretty-printed text committed under `schema/`, with a trailing newline.
pub fn lake_schema_json() -> String {
    let mut text = serde_json::to_string_pretty(&lake_schema()).expect("a schema value serializes");
    text.push('\n');
    text
}

/// [`schema`] as the pretty-printed text committed under `schema/`, with a trailing newline.
pub fn schema_json() -> String {
    let mut text = serde_json::to_string_pretty(&schema()).expect("a schema value serializes");
    text.push('\n');
    text
}

fn check_ty(ty: &Ty, v: &Value, path: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("{path}: {why}"));
    match (ty, v) {
        (Ty::Uuid, Value::String(s)) => match uuid::Uuid::parse_str(s) {
            Ok(u) if u.to_string() == *s => Ok(()),
            _ => bad("not a canonical uuid"),
        },
        (Ty::Ts, Value::String(s)) => match s.parse::<jiff::Timestamp>() {
            Ok(t) if crate::v3::Ts(t).to_string() == *s => Ok(()),
            _ => bad("not a microsecond UTC timestamp"),
        },
        (Ty::Bool, Value::Bool(_)) => Ok(()),
        (Ty::Int { min, max }, Value::Number(num)) => match num.as_i64() {
            Some(i) if (*min..=*max).contains(&i) => Ok(()),
            _ => bad("integer out of range"),
        },
        (Ty::Str { max, set }, Value::String(s)) => {
            if (1..=*max).contains(&s.len()) && set.accepts(s) {
                Ok(())
            } else {
                bad("string outside its length or charset")
            }
        }
        (Ty::Hex(len), Value::String(s)) => {
            if s.len() == *len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                Ok(())
            } else {
                bad("not lowercase hex of the fixed length")
            }
        }
        (Ty::Enum(values), Value::String(s)) => {
            if values.contains(&s.as_str()) {
                Ok(())
            } else {
                bad("value outside the registry")
            }
        }
        (Ty::Decimal, Value::String(s)) => match s.parse::<i64>() {
            Ok(i) if i.to_string() == *s => Ok(()),
            _ => bad("not a canonical decimal i64"),
        },
        (Ty::Array { min, max, item }, Value::Array(items)) => {
            if !(*min..=*max).contains(&items.len()) {
                return bad("array length out of range");
            }
            items
                .iter()
                .enumerate()
                .try_for_each(|(i, e)| check_ty(item, e, &format!("{path}[{i}]")))
        }
        (Ty::Object(fields), Value::Object(map)) => check_object(fields, map, path),
        _ => bad("wrong JSON type"),
    }
}

fn check_object(fields: &[Field], map: &Map<String, Value>, path: &str) -> Result<(), String> {
    // The name of a field outside the manifest is sender-supplied, so it is not reported.
    if map
        .keys()
        .any(|k| !fields.iter().any(|f| f.name == k.as_str()))
    {
        return Err(format!("{path}: field not in the manifest"));
    }
    for field in fields {
        let p = format!("{path}.{}", field.name);
        match map.get(field.name) {
            None | Some(Value::Null) if field.nullable => {}
            None => return Err(format!("{p}: missing")),
            Some(v) => check_ty(&field.ty, v, &p)?,
        }
    }
    Ok(())
}

/// Why a record failed its check.
enum Fault {
    Manifest(String),
    KeyMismatch,
}

impl From<String> for Fault {
    fn from(s: String) -> Self {
        Self::Manifest(s)
    }
}

fn check(kind: RecordKind, record: &Value) -> Result<(), Fault> {
    let Value::Object(top) = record else {
        return Err("record: not an object".to_owned().into());
    };
    let t = kind.event_type();
    if kind == RecordKind::BiRequest {
        check_object(&bi_request_fields(), top, "record")?;
        if top["event_type"] != t.as_str() || top["schema_version"] != t.schema_version() {
            return Err(
                "record: event_type or schema_version does not match the record kind"
                    .to_owned()
                    .into(),
            );
        }
        return Ok(());
    }
    let (Some(Value::Object(header)), Some(Value::Object(payload))) =
        (top.get("header"), top.get("payload"))
    else {
        return Err("record: header and payload objects required"
            .to_owned()
            .into());
    };
    let keys = if kind == RecordKind::Usage {
        USAGE_KEYS
    } else {
        &[]
    };
    let known = |k: &str| matches!(k, "header" | "payload") || keys.iter().any(|f| f.name == k);
    if !top.keys().all(|k| known(k)) {
        return Err(
            "record: only header, payload and the top-level keys of the kind are allowed"
                .to_owned()
                .into(),
        );
    }
    for field in keys {
        if let Some(v) = top.get(field.name) {
            check_ty(&field.ty, v, &format!("record.{}", field.name))?;
        }
    }
    check_object(HEADER, header, "header")?;
    if header["type"] != t.as_str() || header["schema_version"] != t.schema_version() {
        return Err(
            "header: type or schema_version does not match the record kind"
                .to_owned()
                .into(),
        );
    }
    check_object(kind.payload(), payload, "payload")?;
    if keys
        .iter()
        .any(|k| top.get(k.name).is_some_and(|v| *v != header[k.name]))
    {
        return Err(Fault::KeyMismatch);
    }
    Ok(())
}

/// Checks a serialized record against the manifest: the header and payload fields (a flat
/// `bi_request` has top-level fields only), their types, ranges, charsets and array sizes, the
/// `type` and `schema_version` for `kind`, that a usage record's top-level `occurred_at` and
/// `org_id`, when present, equal its header's, and that no field outside the manifest is present. `Err` names
/// the first offending path, never a value or a sender-supplied field name.
pub fn conforms(kind: RecordKind, record: &Value) -> Result<(), String> {
    check(kind, record).map_err(|f| match f {
        Fault::Manifest(s) => s,
        Fault::KeyMismatch => {
            "record: top-level occurred_at or org_id differs from the header".into()
        }
    })
}

/// Parses JSON, refusing any object that repeats a key at any depth. A plain parse keeps the
/// last duplicate, so two readers that disagree on which one wins would see different records
/// under the same signature.
fn parse_strict(bytes: &[u8]) -> Option<Value> {
    use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
    use std::fmt;

    struct Strict;
    impl<'de> DeserializeSeed<'de> for Strict {
        type Value = Value;
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
            d.deserialize_any(StrictVisitor)
        }
    }
    struct StrictVisitor;
    impl<'de> Visitor<'de> for StrictVisitor {
        type Value = Value;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("JSON without duplicate keys")
        }
        fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
            Ok(Value::Bool(v))
        }
        fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
            Ok(v.into())
        }
        fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
            Ok(v.into())
        }
        fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
            Ok(serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number))
        }
        fn visit_str<E>(self, v: &str) -> Result<Value, E> {
            Ok(Value::String(v.to_owned()))
        }
        fn visit_string<E>(self, v: String) -> Result<Value, E> {
            Ok(Value::String(v))
        }
        fn visit_unit<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_none<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
            let mut items = Vec::new();
            while let Some(v) = seq.next_element_seed(Strict)? {
                items.push(v);
            }
            Ok(Value::Array(items))
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            let mut out = serde_json::Map::new();
            while let Some(k) = map.next_key::<String>()? {
                let v = map.next_value_seed(Strict)?;
                if out.insert(k, v).is_some() {
                    return Err(A::Error::custom("duplicate key"));
                }
            }
            Ok(Value::Object(out))
        }
    }

    let mut de = serde_json::Deserializer::from_slice(bytes);
    let v = Strict.deserialize(&mut de).ok()?;
    de.end().ok()?;
    Some(v)
}

/// A record decoded and checked against the manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Record {
    Usage(Box<UsageRecord>),
    Telemetry(Box<TelemetryRecord>),
    Signature(Box<SignatureRecord>),
    BalanceChange(Box<BalanceChangeRecord>),
    BiRequest(Box<BiRequest>),
}

/// Why [`decode`] refused a record. Never carries record content.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecodeError {
    /// Longer than [`MAX_RECORD_BYTES`].
    TooLarge,
    /// Not JSON, or an object repeats a key.
    Json,
    /// The header `type` is missing or unknown.
    Type,
    /// Outside the manifest; the string is the first offending path.
    Manifest(String),
    /// A usage record whose top-level `occurred_at` or `org_id` differs from its header's.
    KeyMismatch,
}

/// The one strict decoder: size bound, JSON (a repeated object key is refused), the header `type` selecting the kind, then
/// [`conforms`] (so the wrong `type` or `schema_version` for the kind, an out-of-charset
/// string, a missing required field such as a balance-change `sig`, or an unknown field is
/// refused), and only then the typed record.
pub fn decode(bytes: &[u8]) -> Result<Record, DecodeError> {
    if bytes.len() > MAX_RECORD_BYTES {
        return Err(DecodeError::TooLarge);
    }
    let value = parse_strict(bytes).ok_or(DecodeError::Json)?;
    // A flat record names its type at the top level; every other record in its header.
    let flat = value["event_type"].as_str() == Some(EventType::BiRequest.as_str());
    let kind = match value["header"]["type"].as_str() {
        _ if flat => RecordKind::BiRequest,
        Some("usage") => RecordKind::Usage,
        Some("telemetry") => RecordKind::Telemetry,
        Some("signature") => RecordKind::Signature,
        Some("balance_change") => RecordKind::BalanceChange,
        _ => return Err(DecodeError::Type),
    };
    check(kind, &value).map_err(|f| match f {
        Fault::Manifest(s) => DecodeError::Manifest(s),
        Fault::KeyMismatch => DecodeError::KeyMismatch,
    })?;
    // The manifest accepted it, so a typed failure here can only be a stricter type rule.
    let typed = |_| DecodeError::Manifest("record".into());
    Ok(match kind {
        RecordKind::Usage => Record::Usage(Box::new(serde_json::from_value(value).map_err(typed)?)),
        RecordKind::Telemetry => {
            Record::Telemetry(Box::new(serde_json::from_value(value).map_err(typed)?))
        }
        RecordKind::Signature => {
            Record::Signature(Box::new(serde_json::from_value(value).map_err(typed)?))
        }
        RecordKind::BalanceChange => {
            Record::BalanceChange(Box::new(serde_json::from_value(value).map_err(typed)?))
        }
        RecordKind::BiRequest => {
            Record::BiRequest(Box::new(serde_json::from_value(value).map_err(typed)?))
        }
    })
}
