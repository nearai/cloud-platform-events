//! Versioned envelope around a usage payload, and the tolerant reader.
//!
//! Wire shape: `{"type":"usage","v":<1|2>,"producer":"...","emitted_at":"<RFC 3339>","usage":{...}}`.
//!
//! The reader checks shape, not ranges: required fields, UUID text for the identifiers, and
//! that the inference type fits the payload type. Numeric range checks (token counts,
//! durations, latencies, prices) belong to the consumer.

use std::fmt;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::usage::InternalUsageReport;
use crate::usage_v2::InternalUsageReportV2;

/// Version of the `usage` message type produced by this crate.
pub const CURRENT_USAGE_VERSION: u16 = 2;

/// The previous version of the `usage` message type. It is still read, by its own reader.
pub const PREVIOUS_USAGE_VERSION: u16 = 1;

/// Largest message the producer may send: the SQS message body limit, in bytes.
pub const MAX_ENVELOPE_BYTES: usize = 262_144;

/// Name of the usage message type on the wire.
const USAGE_TYPE: &str = "usage";

/// Producer identity. Closed set; unknown strings deserialize to [`Producer::Other`]
/// (informational only until event signing).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Producer {
    OpenrouterGateway,
    FixturesStaging,
    CloudApi,
    #[serde(other)]
    Other,
}

/// A version 1 usage event: envelope metadata plus the cloud-api usage body.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageEnvelope {
    pub v: u16,
    pub producer: Producer,
    pub emitted_at: Timestamp,
    pub usage: InternalUsageReport,
}

/// A version 2 usage event: envelope metadata plus the version 2 usage body.
#[derive(Clone, Debug, PartialEq)]
pub struct UsageEnvelopeV2 {
    pub v: u16,
    pub producer: Producer,
    pub emitted_at: Timestamp,
    pub usage: InternalUsageReportV2,
    /// Number of `signatures` entries the reader dropped as invalid (or 1 for a value that
    /// was not a list). The usage itself is kept. Always 0 on a message built for encoding.
    pub signatures_dropped: usize,
}

/// Result of reading one message.
#[derive(Clone, Debug, PartialEq)]
pub enum ParsedMessage {
    /// A version 1 usage message.
    Usage(UsageEnvelope),
    /// A version 2 usage message.
    UsageV2(UsageEnvelopeV2),
    /// The `type` is not handled by this crate.
    UnknownType(String),
    /// The `type` is handled, but the `v` has no reader in this crate. `v` is any JSON
    /// integer other than a version with a reader (it may exceed `u16`).
    UnknownVersion { v: i128 },
}

/// Whether a parse failure is a message this reader does not know, or a malformed one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureClass {
    /// Well-formed JSON with a value outside the known set (for example an unknown
    /// `served_provider_type` or usage `type`). A newer producer may have sent it.
    Unknown,
    /// Not JSON, not an object, a missing required field, or a wrong-typed field.
    Malformed,
}

/// Why a message could not be read at all. Messages carry payload values, so errors
/// report a category and a position, never the input text (privacy: IDs and counts only).
#[derive(Debug)]
pub enum EnvelopeError {
    /// Bytes are not JSON, or a field has the wrong shape.
    Json(JsonFault),
    /// Well-formed JSON carrying a value outside the known set. Classified as
    /// [`FailureClass::Unknown`].
    UnknownValue(JsonFault),
    /// The message is JSON but not an object.
    NotAnObject,
    /// A required envelope or payload field is absent.
    MissingField(&'static str),
    /// A required envelope or payload field has the wrong type or range.
    InvalidField(&'static str),
}

/// Why a message could not be encoded. Carries a category or a length, never payload text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodeError {
    /// The envelope could not be serialized.
    Serialize,
    /// A field failed the checks the reader applies. Carries the field name only.
    InvalidField(&'static str),
    /// The encoded message is longer than [`MAX_ENVELOPE_BYTES`]. Carries its length in bytes.
    EnvelopeTooLarge(usize),
}

/// Category and position of a JSON decoding failure, without the offending text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JsonFault {
    /// `io`, `syntax`, `data` (wrong type or value) or `eof`.
    pub kind: &'static str,
    pub line: usize,
    pub column: usize,
}

impl From<serde_json::Error> for JsonFault {
    fn from(e: serde_json::Error) -> Self {
        use serde_json::error::Category;
        let kind = match e.classify() {
            Category::Io => "io",
            Category::Syntax => "syntax",
            Category::Data => "data",
            Category::Eof => "eof",
        };
        JsonFault {
            kind,
            line: e.line(),
            column: e.column(),
        }
    }
}

impl fmt::Display for EnvelopeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EnvelopeError::Json(fault) => write!(
                f,
                "invalid JSON ({}) at line {} column {}",
                fault.kind, fault.line, fault.column
            ),
            EnvelopeError::UnknownValue(fault) => write!(
                f,
                "unknown value ({}) at line {} column {}",
                fault.kind, fault.line, fault.column
            ),
            EnvelopeError::NotAnObject => write!(f, "message is not a JSON object"),
            EnvelopeError::MissingField(field) => write!(f, "missing field `{field}`"),
            EnvelopeError::InvalidField(field) => write!(f, "invalid field `{field}`"),
        }
    }
}

impl std::error::Error for EnvelopeError {}

impl EnvelopeError {
    /// Whether the failure is an unknown value (label `unknown`) or a malformed message.
    pub fn class(&self) -> FailureClass {
        match self {
            EnvelopeError::UnknownValue(_) => FailureClass::Unknown,
            _ => FailureClass::Malformed,
        }
    }
}

impl From<serde_json::Error> for EnvelopeError {
    fn from(e: serde_json::Error) -> Self {
        // serde's derived enums report an unrecognised variant with this prefix. The
        // message is inspected here only; it is never stored or displayed.
        let unknown = e.classify() == serde_json::error::Category::Data
            && e.to_string().starts_with("unknown variant");
        if unknown {
            EnvelopeError::UnknownValue(JsonFault::from(e))
        } else {
            EnvelopeError::Json(JsonFault::from(e))
        }
    }
}

impl fmt::Display for EncodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EncodeError::Serialize => write!(f, "envelope could not be serialized"),
            EncodeError::InvalidField(field) => write!(f, "invalid field `{field}`"),
            EncodeError::EnvelopeTooLarge(len) => write!(
                f,
                "envelope is {len} bytes, over the {MAX_ENVELOPE_BYTES}-byte limit"
            ),
        }
    }
}

impl std::error::Error for EncodeError {}

// RFC 3339 output requires a four-digit UTC year.
fn has_wire_year(timestamp: Timestamp) -> bool {
    timestamp.to_zoned(jiff::tz::TimeZone::UTC).year() >= 0
}

fn encode<T: Serialize>(
    v: u16,
    producer: Producer,
    emitted_at: Timestamp,
    usage: &T,
) -> Result<String, EncodeError> {
    #[derive(Serialize)]
    struct Wire<'a, T> {
        #[serde(rename = "type")]
        ty: &'static str,
        v: u16,
        producer: Producer,
        emitted_at: String,
        usage: &'a T,
    }
    if !has_wire_year(emitted_at) {
        return Err(EncodeError::Serialize);
    }
    let json = serde_json::to_string(&Wire {
        ty: USAGE_TYPE,
        v,
        producer,
        emitted_at: emitted_at.to_string(),
        usage,
    })
    .map_err(|_| EncodeError::Serialize)?;
    if json.len() > MAX_ENVELOPE_BYTES {
        return Err(EncodeError::EnvelopeTooLarge(json.len()));
    }
    Ok(json)
}

impl UsageEnvelope {
    /// Serialize to the wire format, with `"type":"usage"`. Fails if the result is longer
    /// than [`MAX_ENVELOPE_BYTES`].
    pub fn try_to_json(&self) -> Result<String, EncodeError> {
        encode(self.v, self.producer, self.emitted_at, &self.usage)
    }
}

impl UsageEnvelopeV2 {
    /// Serialize to the wire format, with `"type":"usage"` and the current version (the
    /// `v` field is not written). Fails with [`EncodeError::InvalidField`] if `inference_id`
    /// or `model_id` is not lowercase UUID text or the inference type does not fit the
    /// payload type, and if the result is longer than [`MAX_ENVELOPE_BYTES`].
    pub fn try_to_json(&self) -> Result<String, EncodeError> {
        let usage = &self.usage;
        if !is_lowercase_uuid(&usage.inference_id) {
            return Err(EncodeError::InvalidField("inference_id"));
        }
        if !is_lowercase_uuid(&usage.model_id) {
            return Err(EncodeError::InvalidField("model_id"));
        }
        if !usage.usage.accepts(usage.inference_type) {
            return Err(EncodeError::InvalidField("inference_type"));
        }
        if !usage.signatures_are_well_formed() {
            return Err(EncodeError::InvalidField("signatures"));
        }
        encode(CURRENT_USAGE_VERSION, self.producer, self.emitted_at, usage)
    }
}

/// Read one message. Parses once to a `Value`, then reads each envelope field. Unknown
/// types and versions are reported, not errors. Unknown fields are ignored.
pub fn parse_message(bytes: &[u8]) -> Result<ParsedMessage, EnvelopeError> {
    let value: Value = serde_json::from_slice(bytes)?;
    let obj = value.as_object().ok_or(EnvelopeError::NotAnObject)?;

    let ty = obj
        .get("type")
        .ok_or(EnvelopeError::MissingField("type"))?
        .as_str()
        .ok_or(EnvelopeError::InvalidField("type"))?;
    if ty != USAGE_TYPE {
        return Ok(ParsedMessage::UnknownType(ty.to_owned()));
    }

    let raw = obj.get("v").ok_or(EnvelopeError::MissingField("v"))?;
    let v = match (raw.as_u64(), raw.as_i64()) {
        (Some(u), _) => i128::from(u),
        (None, Some(i)) => i128::from(i),
        (None, None) => return Err(EnvelopeError::InvalidField("v")),
    };
    // The one place that decides which versions are read (spec C3/C4): the current version
    // and the previous one, each with its own arm.
    if v == i128::from(PREVIOUS_USAGE_VERSION) {
        read_v1(obj)
    } else if v == i128::from(CURRENT_USAGE_VERSION) {
        read_v2(obj)
    } else {
        Ok(ParsedMessage::UnknownVersion { v })
    }
}

/// Envelope fields shared by every version.
fn read_header(obj: &Map<String, Value>) -> Result<(Producer, Timestamp), EnvelopeError> {
    let field = |name: &'static str| obj.get(name).ok_or(EnvelopeError::MissingField(name));
    let producer = Producer::deserialize(field("producer")?)
        .map_err(|_| EnvelopeError::InvalidField("producer"))?;
    let emitted_at = field("emitted_at")?
        .as_str()
        .ok_or(EnvelopeError::InvalidField("emitted_at"))?
        .parse::<Timestamp>()
        .map_err(|_| EnvelopeError::InvalidField("emitted_at"))?;
    if !has_wire_year(emitted_at) {
        return Err(EnvelopeError::InvalidField("emitted_at"));
    }
    Ok((producer, emitted_at))
}

/// Reader for version 1. Each field is read on its own so that a missing field is
/// reported by name, and a wrong-typed one without its value.
fn read_v1(obj: &Map<String, Value>) -> Result<ParsedMessage, EnvelopeError> {
    let (producer, emitted_at) = read_header(obj)?;
    let usage = InternalUsageReport::deserialize(
        obj.get("usage")
            .ok_or(EnvelopeError::MissingField("usage"))?,
    )?;
    Ok(ParsedMessage::Usage(UsageEnvelope {
        v: PREVIOUS_USAGE_VERSION,
        producer,
        emitted_at,
        usage,
    }))
}

/// Reader for version 2 ([`CURRENT_USAGE_VERSION`]). A missing or malformed `inference_id` or `model_id`, and an `inference_type` that
/// does not fit the payload `type`, are reported by name.
fn read_v2(obj: &Map<String, Value>) -> Result<ParsedMessage, EnvelopeError> {
    let (producer, emitted_at) = read_header(obj)?;
    let raw = obj
        .get("usage")
        .ok_or(EnvelopeError::MissingField("usage"))?;
    let fields = raw.as_object();
    for name in ["inference_id", "model_id"] {
        let value = fields
            .and_then(|u| u.get(name))
            .ok_or(EnvelopeError::MissingField(name))?;
        if !value.as_str().is_some_and(is_lowercase_uuid) {
            return Err(EnvelopeError::InvalidField(name));
        }
    }
    // Signatures are ancillary: an invalid entry is dropped and counted, never a reason to
    // refuse the usage.
    let mut body = raw.as_object().cloned().unwrap_or_default();
    let raw_signatures = body.remove("signatures");
    let mut usage = InternalUsageReportV2::deserialize(Value::Object(body))?;
    let mut signatures_dropped = 0;
    if let Some(raw_signatures) = raw_signatures.filter(|v| !v.is_null()) {
        let (kept, dropped) = InternalUsageReportV2::filter_signatures(&raw_signatures);
        usage.signatures = kept;
        signatures_dropped = dropped;
    }
    if !usage.usage.accepts(usage.inference_type) {
        return Err(EnvelopeError::InvalidField("inference_type"));
    }
    Ok(ParsedMessage::UsageV2(UsageEnvelopeV2 {
        v: CURRENT_USAGE_VERSION,
        producer,
        emitted_at,
        usage,
        signatures_dropped,
    }))
}

/// Lowercase hyphenated UUID text: `8-4-4-4-12` lowercase hex digits.
fn is_lowercase_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(&b),
        })
}
