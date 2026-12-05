//! Usage message schema for cloud-platform.
//!
//! This crate is the only owner of the envelope and payload types. Producers and the
//! consumer use it; nobody hand-writes the JSON.
//!
//! The v1 and v2 usage messages are the root items below. The v3 schema's identifiers and
//! money arithmetic live in the public modules [`ids`], [`money`] and [`registry`]. The crate
//! semver is unrelated to the usage `schema_version` (3).

mod envelope;
pub mod ids;
pub mod money;
pub mod registry;
mod usage;
mod usage_v2;

pub use envelope::{
    parse_message, EncodeError, EnvelopeError, FailureClass, JsonFault, ParsedMessage, Producer,
    UsageEnvelope, UsageEnvelopeV2, CURRENT_USAGE_VERSION, MAX_ENVELOPE_BYTES,
    PREVIOUS_USAGE_VERSION,
};
pub use usage::{
    InternalUsageReport, ProviderAttribution, RecordUsageApiRequest, ServedProviderTier,
    ServedProviderType,
};
pub use usage_v2::{
    CacheWrite, ChatSignatureV2, InferenceType, InternalUsageReportV2, ProviderServiceTier,
    RecordUsageApiRequestV2, RequestedServiceTier, SignatureKind, SigningAlgo, StopReason,
    MAX_SIGNATURES,
};
