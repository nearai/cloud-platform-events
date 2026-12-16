//! Payload of a version 2 usage event.
//!
//! The version 1 shape (`InternalUsageReport`) plus a required `inference_id` and, on chat
//! completions, the optional fields the consumer needs to price and store a row exactly as
//! the producer would. Version 1 types are unchanged and still read by their own reader.
//!
//! Only identifiers, enums, numbers and counts are carried. Provider text never appears:
//! an unmapped stop reason is the unit variant [`StopReason::Other`], and the tier the
//! provider reported is reduced to a fixed set of values.

use serde::{Deserialize, Serialize};

use crate::usage::ProviderAttribution;

/// Request body of a version 2 usage event, with the usage payload flattened in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InternalUsageReportV2 {
    /// UUID of the organization to bill.
    pub organization_id: String,
    /// UUID of the workspace the usage belongs to.
    pub workspace_id: String,
    /// UUID of the API key the usage is attributed to.
    pub api_key_id: String,
    /// Lowercase hyphenated UUID of the usage record. Minted once per record before its
    /// first send and reused on every retry and redelivery; the consumer dedupes on it and
    /// stores it as is.
    pub inference_id: String,
    /// Lowercase hyphenated UUID of the model row the usage was billed against. `model`
    /// stays the model name.
    pub model_id: String,
    /// The stored kind of inference, including the streaming and image-edit variants.
    pub inference_type: InferenceType,
    /// Optional provider-side discount as a fraction of list price (`0.2` = 20% off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discount_to_user: Option<f64>,
    /// Chat signatures for the response, at most [`MAX_SIGNATURES`]. Identifiers and hashes
    /// only; see [`ChatSignatureV2::is_well_formed`]. A producer must drop a signature it
    /// cannot validate before encoding, so billing never depends on it: encoding refuses an
    /// invalid list, while the reader drops invalid entries and keeps the usage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signatures: Option<Vec<ChatSignatureV2>>,
    /// The usage payload.
    #[serde(flatten)]
    pub usage: RecordUsageApiRequestV2,
}

/// Most signatures one message may carry (two algorithms for each of a few chats).
pub const MAX_SIGNATURES: usize = 8;

/// Signing algorithm of a chat signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SigningAlgo {
    Ecdsa,
    Ed25519,
}

/// Which key produced a chat signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureKind {
    ProviderTee,
    Gateway,
}

impl SignatureKind {
    /// Every wire value, in declaration order.
    pub const NAMES: &'static [&'static str] = &["provider_tee", "gateway"];
}

/// One chat signature, stored by the consumer keyed by `(chat_id, signing_algo)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatSignatureV2 {
    /// Identifier of the chat the signature covers (the upstream request identifier):
    /// 1 to 255 printable non-space ASCII bytes.
    pub chat_id: String,
    pub signing_algo: SigningAlgo,
    /// Signer address: 1 to 255 printable non-space ASCII bytes.
    pub signing_address: String,
    /// The signed text: `<request hash>:<response hash>`, or for a provider signature (or
    /// an absent kind) `<model id>:<request hash>:<response hash>`. Hashes are lowercase
    /// 64-digit hex; the model id is 1 to 256 printable non-space ASCII characters.
    pub text: String,
    /// The signature: 1 to 1024 printable non-space ASCII bytes.
    pub signature: String,
    /// Which key produced the signature; absent when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_kind: Option<SignatureKind>,
}

/// Longest `chat_id` and `signing_address`, in bytes.
const MAX_ID_LEN: usize = 255;
/// Longest `signature`, in bytes.
const MAX_SIGNATURE_LEN: usize = 1024;

pub(crate) fn is_graphic_len(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_graphic())
}

/// Longest model id accepted as the `provider_tee` text prefix.
const MAX_MODEL_ID_LEN: usize = 256;

fn is_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `text` is a signed payload the consumer accepts: `{request_hash}:{response_hash}`
/// for any kind, or `{model_id}:{request_hash}:{response_hash}` for `provider_tee` and for an
/// absent kind. Hashes are lowercase hex sha256 digests; the model id is 1 to 256 printable
/// non-space ASCII characters and may itself contain `:` (the text is split from the right).
pub(crate) fn signature_text_is_valid(kind: Option<SignatureKind>, text: &str) -> bool {
    let mut parts = text.rsplitn(3, ':');
    let (Some(response_hash), Some(request_hash)) = (parts.next(), parts.next()) else {
        return false;
    };
    if !is_hash(request_hash) || !is_hash(response_hash) {
        return false;
    }
    match (kind, parts.next()) {
        (_, None) => true,
        (Some(SignatureKind::Gateway), Some(_)) => false,
        (Some(SignatureKind::ProviderTee) | None, Some(model_id)) => {
            !model_id.is_empty()
                && model_id.len() <= MAX_MODEL_ID_LEN
                && model_id.bytes().all(|b| b.is_ascii_graphic())
        }
    }
}

impl ChatSignatureV2 {
    /// Whether every field has its identifier or hash shape, so that no free text can be
    /// carried: `chat_id` and `signing_address` of 1 to 255 and `signature` of 1 to 1024
    /// printable non-space ASCII bytes, and a text in one of the two signed-payload formats
    /// for the signature kind.
    pub fn is_well_formed(&self) -> bool {
        is_graphic_len(&self.chat_id, MAX_ID_LEN)
            && is_graphic_len(&self.signing_address, MAX_ID_LEN)
            && is_graphic_len(&self.signature, MAX_SIGNATURE_LEN)
            && signature_text_is_valid(self.signature_kind, &self.text)
    }
}

impl InternalUsageReportV2 {
    /// Whether the signature list is within bounds, every entry is well formed, and no
    /// `(chat_id, signing_algo)` pair repeats.
    pub fn signatures_are_well_formed(&self) -> bool {
        let Some(list) = &self.signatures else {
            return true;
        };
        list.len() <= MAX_SIGNATURES
            && list.iter().all(ChatSignatureV2::is_well_formed)
            && list.iter().enumerate().all(|(i, a)| {
                list[..i]
                    .iter()
                    .all(|b| !(a.chat_id == b.chat_id && a.signing_algo == b.signing_algo))
            })
    }
}

/// Version 2 usage payload, a tagged union on `type`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RecordUsageApiRequestV2 {
    /// Token-based chat completion usage.
    ChatCompletion {
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input_tokens: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_tokens: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_read_tokens: Option<i32>,
        /// Separately priced cache writes: both the tokens and their price, or neither.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cache_write: Option<CacheWrite>,
        /// Cache-write tokens priced by the model's pricing profile (a subset of
        /// `input_tokens`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profiled_cache_write_tokens: Option<i32>,
        /// Tier the caller asked the provider for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        requested_service_tier: Option<RequestedServiceTier>,
        /// Tier the provider reported, reduced to what pricing distinguishes. Absent when
        /// the provider reported none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider_service_tier: Option<ProviderServiceTier>,
        /// Why the inference ended.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stop_reason: Option<StopReason>,
        /// Time to first token, in milliseconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttft_ms: Option<i32>,
        /// Average inter-token latency, in milliseconds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        avg_itl_ms: Option<f64>,
        /// Upstream request identifier, absent when the upstream gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(flatten)]
        provider_attribution: ProviderAttribution,
    },
    /// Image generation or editing.
    ImageGeneration {
        model: String,
        image_count: i32,
        /// Upstream request identifier, absent when the upstream gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(flatten)]
        provider_attribution: ProviderAttribution,
    },
    /// Input-token-billed, output-less inference.
    Embedding {
        model: String,
        input_tokens: i32,
        /// Upstream request identifier, absent when the upstream gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(flatten)]
        provider_attribution: ProviderAttribution,
    },
    /// Document reranking (billed like [`Self::Embedding`]).
    Rerank {
        model: String,
        input_tokens: i32,
        /// Upstream request identifier, absent when the upstream gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(flatten)]
        provider_attribution: ProviderAttribution,
    },
    /// Text similarity scoring (billed like [`Self::Embedding`]).
    Score {
        model: String,
        input_tokens: i32,
        /// Upstream request identifier, absent when the upstream gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(flatten)]
        provider_attribution: ProviderAttribution,
    },
    /// Privacy/PII classification (billed like [`Self::Embedding`]).
    PrivacyClassify {
        model: String,
        input_tokens: i32,
        /// Upstream request identifier, absent when the upstream gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(flatten)]
        provider_attribution: ProviderAttribution,
    },
    /// Audio transcription, billed by audio duration.
    AudioTranscription {
        model: String,
        /// Audio duration in whole seconds. The consumer validates positivity.
        duration_seconds: i32,
        /// Upstream request identifier, absent when the upstream gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(flatten)]
        provider_attribution: ProviderAttribution,
    },
    /// Typed decisions through the System One protocol, billed by input and output tokens.
    Decisions {
        model: String,
        input_tokens: i32,
        output_tokens: i32,
        /// Why the inference ended.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stop_reason: Option<StopReason>,
        /// Upstream request identifier, absent when the upstream gave none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(flatten)]
        provider_attribution: ProviderAttribution,
    },
}

/// Kind of inference, as stored by the producer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceType {
    ChatCompletion,
    ChatCompletionStream,
    ImageGeneration,
    ImageEdit,
    AudioTranscription,
    Rerank,
    Score,
    Embedding,
    PrivacyClassify,
    Decisions,
}

/// Separately priced cache writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheWrite {
    /// Cache-write tokens, a subset of `input_tokens`.
    pub tokens: i32,
    /// Price of one cache-write token, in nano-dollars.
    pub cost_per_token_nano: i64,
}

/// Service tier the provider reported. `Unknown` stands for any value pricing does not
/// recognise; the provider's string is never carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderServiceTier {
    Default,
    Flex,
    Priority,
    Unknown,
}

/// Service tier a caller requested for a chat completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestedServiceTier {
    Default,
    Flex,
    Priority,
}

/// Why an inference ended. An unmapped upstream value is the unit variant `Other`; the
/// upstream string is never carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Completed,
    Incomplete,
    Length,
    ContentFilter,
    ClientDisconnect,
    ProviderError,
    Timeout,
    ToolCalls,
    Stop,
    RateLimited,
    Other,
}

impl RecordUsageApiRequestV2 {
    /// Whether `kind` is a stored inference type this payload can describe: chat completions
    /// are plain or streaming, image generation is generation or edit, and every other
    /// payload has exactly one type.
    pub fn accepts(&self, kind: InferenceType) -> bool {
        use InferenceType as T;
        match self {
            Self::ChatCompletion { .. } => {
                matches!(kind, T::ChatCompletion | T::ChatCompletionStream)
            }
            Self::ImageGeneration { .. } => matches!(kind, T::ImageGeneration | T::ImageEdit),
            Self::Embedding { .. } => kind == T::Embedding,
            Self::Rerank { .. } => kind == T::Rerank,
            Self::Score { .. } => kind == T::Score,
            Self::PrivacyClassify { .. } => kind == T::PrivacyClassify,
            Self::AudioTranscription { .. } => kind == T::AudioTranscription,
            Self::Decisions { .. } => kind == T::Decisions,
        }
    }
}

impl InternalUsageReportV2 {
    /// Filter a raw `signatures` value the way the reader does: keep the entries that
    /// deserialize, are well formed and do not repeat a `(chat_id, signing_algo)` pair, up to
    /// [`MAX_SIGNATURES`]. Returns the kept list (`None` when nothing is kept) and the number
    /// of entries dropped. A value that is not a list is dropped whole and counts as one.
    pub(crate) fn filter_signatures(
        raw: &serde_json::Value,
    ) -> (Option<Vec<ChatSignatureV2>>, usize) {
        let Some(items) = raw.as_array() else {
            return (None, 1);
        };
        let mut kept: Vec<ChatSignatureV2> = Vec::new();
        let mut dropped = 0;
        for item in items {
            let entry = ChatSignatureV2::deserialize(item)
                .ok()
                .filter(ChatSignatureV2::is_well_formed);
            match entry {
                Some(e)
                    if kept.len() < MAX_SIGNATURES
                        && !kept.iter().any(|k| {
                            k.chat_id == e.chat_id && k.signing_algo == e.signing_algo
                        }) =>
                {
                    kept.push(e)
                }
                _ => dropped += 1,
            }
        }
        ((!kept.is_empty()).then_some(kept), dropped)
    }
}
