//! Usage message schema for cloud-platform.
//!
//! This crate is the only owner of the envelope and payload types. Producers and the
//! consumer use it; nobody hand-writes the JSON.
//!
//! The v1 and v2 usage messages are the root items below. The v3 schema (identifiers, money,
//! registries, usage, telemetry and balance-change records, and the field manifest and JSON
//! Schema generated from it) lives in the public modules [`ids`], [`money`], [`registry`],
//! [`v3`], [`balance_change`] and [`manifest`]. The wire types of the `admit` call are in
//! [`admit`]. Its crate semver is unrelated to its usage
//! `schema_version` (3).

//!
//! Rollout rule: upgrade consumers (verifiers) before producers. A reader refuses any field it
//! does not know, so a record carrying a newer field fails to decode on an older consumer.
//! Decoding also refuses a JSON object that repeats a key. [`Uuid`] is re-exported from the
//! `uuid` crate, so a `uuid` major bump is a breaking change here.

pub mod admit;
pub mod balance_change;
mod envelope;
pub mod ids;
pub mod manifest;
pub mod money;
pub mod receipt;
pub mod registry;
mod usage;
mod usage_v2;
pub mod v3;

pub use uuid::Uuid;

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
