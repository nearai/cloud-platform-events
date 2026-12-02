//! Usage message schema for cloud-platform.
//!
//! This crate is the only owner of the envelope and payload types. Producers and the
//! consumer use it; nobody hand-writes the JSON.

mod envelope;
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
