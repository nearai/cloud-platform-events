use cloud_platform_events::{
    parse_message, CacheWrite, EncodeError, EnvelopeError, FailureClass, InferenceType,
    InternalUsageReportV2, ParsedMessage, Producer, ProviderServiceTier, RecordUsageApiRequestV2,
    RequestedServiceTier, SigningAlgo, StopReason, UsageEnvelopeV2, CURRENT_USAGE_VERSION,
    MAX_ENVELOPE_BYTES,
};
use serde_json::{json, Value};

const CHAT: &str = include_str!("fixtures/usage_v2_chat_completion.json");
const CHAT_FULL: &str = include_str!("fixtures/usage_v2_chat_completion_full.json");
const IMAGE: &str = include_str!("fixtures/usage_v2_image_generation.json");
const EMBEDDING: &str = include_str!("fixtures/usage_v2_embedding.json");
const RERANK: &str = include_str!("fixtures/usage_v2_rerank.json");
const SCORE: &str = include_str!("fixtures/usage_v2_score.json");
const PRIVACY_CLASSIFY: &str = include_str!("fixtures/usage_v2_privacy_classify.json");
const AUDIO: &str = include_str!("fixtures/usage_v2_audio_transcription.json");
const DECISIONS: &str = include_str!("fixtures/usage_v2_decisions.json");
const V1_CHAT: &str = include_str!("fixtures/usage_v1_chat_completion.json");

const USAGE_FIXTURES: &[(&str, &str)] = &[
    ("chat_completion", CHAT),
    ("chat_completion", CHAT_FULL),
    ("image_generation", IMAGE),
    ("embedding", EMBEDDING),
    ("rerank", RERANK),
    ("score", SCORE),
    ("privacy_classify", PRIVACY_CLASSIFY),
    ("audio_transcription", AUDIO),
    ("decisions", DECISIONS),
];

const EMITTED_AT: &str = "2026-12-01T12:00:00Z";

fn report(body: &str) -> InternalUsageReportV2 {
    serde_json::from_str(body).expect("fixture deserializes into InternalUsageReportV2")
}

fn envelope(usage: InternalUsageReportV2) -> UsageEnvelopeV2 {
    UsageEnvelopeV2 {
        v: CURRENT_USAGE_VERSION,
        producer: Producer::CloudApi,
        emitted_at: EMITTED_AT.parse().unwrap(),
        usage,
        signatures_dropped: 0,
    }
}

fn expect_v2(bytes: &[u8]) -> UsageEnvelopeV2 {
    match parse_message(bytes).expect("message parses") {
        ParsedMessage::UsageV2(env) => env,
        other => panic!("expected UsageV2, got {other:?}"),
    }
}

fn message(usage: Value) -> Vec<u8> {
    json!({"type": "usage", "v": 2, "producer": "cloud-api",
           "emitted_at": EMITTED_AT, "usage": usage})
    .to_string()
    .into_bytes()
}

#[test]
fn current_version_is_two() {
    assert_eq!(CURRENT_USAGE_VERSION, 2);
}

#[test]
fn roundtrip_every_type() {
    for (tag, body) in USAGE_FIXTURES {
        let original = envelope(report(body));
        let parsed = expect_v2(original.try_to_json().expect("envelope encodes").as_bytes());
        assert_eq!(parsed, original, "{tag}");
        assert_eq!(parsed.usage, report(body), "{tag}");
    }
}

/// Re-serializing a fixture yields exactly the same keys and values: no optional or
/// default-valued extras, and the tag matches.
#[test]
fn body_matches_cloud_api_shape() {
    for (tag, body) in USAGE_FIXTURES {
        let fixture: Value = serde_json::from_str(body).unwrap();
        assert_eq!(fixture["type"], *tag);
        assert_eq!(
            serde_json::to_value(report(body)).unwrap(),
            fixture,
            "{tag}"
        );
    }
}

#[test]
fn envelope_usage_is_exactly_the_fixture() {
    for (tag, body) in USAGE_FIXTURES {
        let fixture: Value = serde_json::from_str(body).unwrap();
        let wire: Value =
            serde_json::from_str(&envelope(report(body)).try_to_json().unwrap()).unwrap();
        assert_eq!(wire["usage"], fixture, "{tag}");
    }
}

#[test]
fn envelope_carries_version_two_and_cloud_api_producer() {
    let wire: Value =
        serde_json::from_str(&envelope(report(IMAGE)).try_to_json().unwrap()).unwrap();
    assert_eq!(wire["type"], "usage");
    assert_eq!(wire["v"], 2);
    assert_eq!(wire["producer"], "cloud-api");
    assert_eq!(wire["emitted_at"], EMITTED_AT);
}

/// The body cloud-api sends for a chat completion with every optional field set.
#[test]
fn serialized_body_equals_cloud_api_body() {
    let sent = json!({
        "organization_id": "7d1c3b8e-2f4a-4e5b-9a61-0c2d8e4f1a01",
        "workspace_id": "3a9e6f10-5b7c-4d2e-8f13-9b0a1c2d3e02",
        "api_key_id": "c4b2a0f9-8e7d-4c6b-a5f4-1e2d3c4b5a03",
        "inference_id": "1c7a4d2b-8e3f-4b69-8d52-6f9e3a2b7c02",
        "model_id": "a0000002-1b2c-4d3e-8f4a-5b6c7d8e9f02",
        "inference_type": "chat_completion_stream",
        "type": "chat_completion",
        "model": "Qwen/Qwen3-30B-A3B-Instruct-2507",
        "input_tokens": 100,
        "output_tokens": 50,
        "cache_read_tokens": 40,
        "cache_write": {"tokens": 20, "cost_per_token_nano": 3750},
        "profiled_cache_write_tokens": 15,
        "requested_service_tier": "priority",
        "provider_service_tier": "unknown",
        "stop_reason": "other",
        "ttft_ms": 420,
        "avg_itl_ms": 12.5,
        "id": "chatcmpl-test-002",
        "discount_to_user": 0.2,
        "served_provider_tier": "near",
        "served_provider_type": "vllm",
        "served_via_fallback": true,
        "signatures": [{"chat_id": "chatcmpl-test-002", "signing_algo": "ecdsa", "signing_address": "0x1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a", "text": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210", "signature": "0xc4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4", "signature_kind": "gateway"}, {"chat_id": "chatcmpl-test-002", "signing_algo": "ed25519", "signing_address": "d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7d7", "text": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef:fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210", "signature": "e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5e5", "signature_kind": "provider_tee"}]
    });
    let wire: Value =
        serde_json::from_str(&envelope(report(CHAT_FULL)).try_to_json().unwrap()).unwrap();
    assert_eq!(wire["usage"], sent);
}

#[test]
fn optional_chat_fields_are_omitted_when_absent() {
    let wire = serde_json::to_value(report(CHAT)).unwrap();
    let obj = wire.as_object().unwrap();
    for key in [
        "cache_write",
        "provider_service_tier",
        "profiled_cache_write_tokens",
        "requested_service_tier",
        "stop_reason",
        "ttft_ms",
        "avg_itl_ms",
        "discount_to_user",
        "signatures",
    ] {
        assert!(!obj.contains_key(key), "{key} must be omitted");
    }
}

#[test]
fn full_fixture_sets_every_optional_chat_field() {
    match report(CHAT_FULL).usage {
        RecordUsageApiRequestV2::ChatCompletion {
            cache_write,
            provider_service_tier,
            profiled_cache_write_tokens,
            requested_service_tier,
            stop_reason,
            ttft_ms,
            avg_itl_ms,
            ..
        } => {
            assert_eq!(
                cache_write,
                Some(CacheWrite {
                    tokens: 20,
                    cost_per_token_nano: 3750
                })
            );
            assert_eq!(provider_service_tier, Some(ProviderServiceTier::Unknown));
            assert_eq!(profiled_cache_write_tokens, Some(15));
            assert_eq!(requested_service_tier, Some(RequestedServiceTier::Priority));
            assert_eq!(stop_reason, Some(StopReason::Other));
            assert_eq!(ttft_ms, Some(420));
            assert_eq!(avg_itl_ms, Some(12.5));
        }
        other => panic!("expected chat completion, got {other:?}"),
    }
}

#[test]
fn inference_id_is_required_and_a_lowercase_uuid() {
    let mut usage: Value = serde_json::from_str(CHAT).unwrap();
    usage.as_object_mut().unwrap().remove("inference_id");
    assert!(matches!(
        parse_message(&message(usage.clone())),
        Err(EnvelopeError::MissingField("inference_id"))
    ));
    for bad in [
        json!(null),
        json!(7),
        json!(""),
        json!("0B6F3C1A-7D2E-4A58-9C41-5E8D2F1A6B01"),
        json!("0b6f3c1a7d2e4a589c415e8d2f1a6b01"),
        json!("0b6f3c1a-7d2e-4a58-9c41-5e8d2f1a6b0g"),
        json!("chatcmpl-test-001"),
    ] {
        usage["inference_id"] = bad.clone();
        let err = parse_message(&message(usage.clone())).unwrap_err();
        assert!(
            matches!(err, EnvelopeError::InvalidField("inference_id")),
            "{bad}: {err:?}"
        );
        assert_eq!(err.class(), FailureClass::Malformed);
    }
}

#[test]
fn model_id_is_required_and_a_lowercase_uuid() {
    let mut usage: Value = serde_json::from_str(CHAT).unwrap();
    usage.as_object_mut().unwrap().remove("model_id");
    assert!(matches!(
        parse_message(&message(usage.clone())),
        Err(EnvelopeError::MissingField("model_id"))
    ));
    for bad in [
        json!(null),
        json!(""),
        json!("Qwen/Qwen3"),
        json!("A0000000-1B2C-4D3E-8F4A-5B6C7D8E9F00"),
    ] {
        usage["model_id"] = bad.clone();
        let err = parse_message(&message(usage.clone())).unwrap_err();
        assert!(
            matches!(err, EnvelopeError::InvalidField("model_id")),
            "{bad}: {err:?}"
        );
    }
}

#[test]
fn inference_type_is_required_and_matches_the_stored_strings() {
    let mut usage: Value = serde_json::from_str(CHAT).unwrap();
    usage.as_object_mut().unwrap().remove("inference_type");
    assert_eq!(
        parse_message(&message(usage.clone())).unwrap_err().class(),
        FailureClass::Malformed
    );
    usage["inference_type"] = json!("brand_new_kind");
    assert_eq!(
        parse_message(&message(usage)).unwrap_err().class(),
        FailureClass::Unknown
    );
    for (kind, text) in [
        (InferenceType::ChatCompletion, "chat_completion"),
        (
            InferenceType::ChatCompletionStream,
            "chat_completion_stream",
        ),
        (InferenceType::ImageGeneration, "image_generation"),
        (InferenceType::ImageEdit, "image_edit"),
        (InferenceType::AudioTranscription, "audio_transcription"),
        (InferenceType::Rerank, "rerank"),
        (InferenceType::Score, "score"),
        (InferenceType::Embedding, "embedding"),
        (InferenceType::PrivacyClassify, "privacy_classify"),
        (InferenceType::Decisions, "decisions"),
    ] {
        assert_eq!(serde_json::to_value(kind).unwrap(), json!(text));
        assert_eq!(
            serde_json::from_value::<InferenceType>(json!(text)).unwrap(),
            kind
        );
    }
}

#[test]
fn id_is_optional_in_every_type() {
    for (tag, body) in USAGE_FIXTURES {
        let mut usage: Value = serde_json::from_str(body).unwrap();
        usage.as_object_mut().unwrap().remove("id");
        let parsed = expect_v2(&message(usage.clone()));
        assert_eq!(serde_json::to_value(&parsed.usage).unwrap(), usage, "{tag}");
    }
}

#[test]
fn version_one_body_is_not_a_version_two_message() {
    let v1_body: Value = serde_json::from_str(V1_CHAT).unwrap();
    assert!(matches!(
        parse_message(&message(v1_body)),
        Err(EnvelopeError::MissingField("inference_id"))
    ));
}

#[test]
fn version_one_message_stays_version_one() {
    let mut usage: Value = serde_json::from_str(V1_CHAT).unwrap();
    usage["model_id"] = json!("a0000002-1b2c-4d3e-8f4a-5b6c7d8e9f02");
    usage["inference_id"] = json!("0b6f3c1a-7d2e-4a58-9c41-5e8d2f1a6b01");
    let msg = json!({"type": "usage", "v": 1, "producer": "openrouter-gateway",
                     "emitted_at": EMITTED_AT, "usage": usage});
    match parse_message(msg.to_string().as_bytes()).unwrap() {
        ParsedMessage::Usage(env) => {
            assert_eq!(env.v, 1);
            // The version 1 payload has no such field; it is ignored, not carried.
            assert!(!serde_json::to_string(&env.usage)
                .unwrap()
                .contains("inference_id"));
        }
        other => panic!("expected Usage, got {other:?}"),
    }
}

#[test]
fn unknown_fields_ignored_in_version_two() {
    let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
    usage["future_field"] = json!({"a": 1});
    let parsed = expect_v2(&message(usage));
    assert_eq!(parsed.usage, report(CHAT_FULL));
}

#[test]
fn every_stop_reason_roundtrips_as_a_known_snake_case_string() {
    let all = [
        (StopReason::Completed, "completed"),
        (StopReason::Incomplete, "incomplete"),
        (StopReason::Length, "length"),
        (StopReason::ContentFilter, "content_filter"),
        (StopReason::ClientDisconnect, "client_disconnect"),
        (StopReason::ProviderError, "provider_error"),
        (StopReason::Timeout, "timeout"),
        (StopReason::ToolCalls, "tool_calls"),
        (StopReason::Stop, "stop"),
        (StopReason::RateLimited, "rate_limited"),
        (StopReason::Other, "other"),
    ];
    for (reason, text) in all {
        assert_eq!(serde_json::to_value(reason).unwrap(), json!(text));
        assert_eq!(
            serde_json::from_value::<StopReason>(json!(text)).unwrap(),
            reason
        );
    }
}

#[test]
fn requested_service_tiers_roundtrip() {
    for (tier, text) in [
        (RequestedServiceTier::Default, "default"),
        (RequestedServiceTier::Flex, "flex"),
        (RequestedServiceTier::Priority, "priority"),
    ] {
        assert_eq!(serde_json::to_value(tier).unwrap(), json!(text));
        assert_eq!(
            serde_json::from_value::<RequestedServiceTier>(json!(text)).unwrap(),
            tier
        );
    }
}

/// A version 2 message never carries provider free text: an unmapped stop reason is the
/// unit value `other`, a data-carrying form is refused, and an unknown value is reported
/// without being echoed.
#[test]
fn version_two_never_carries_provider_free_text() {
    // The encoded message holds only the fixed keyword for an unmapped reason.
    let wire = envelope(report(CHAT_FULL)).try_to_json().unwrap();
    let parsed: Value = serde_json::from_str(&wire).unwrap();
    assert_eq!(parsed["usage"]["stop_reason"], "other");
    assert_eq!(parsed["usage"]["provider_service_tier"], "unknown");

    // The data-carrying form of an unmapped reason does not parse.
    let marker = "zq-provider-text-marker";
    for bad in [
        json!({"other": marker}),
        json!(marker),
        json!(["other", marker]),
    ] {
        let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
        usage["stop_reason"] = bad;
        let err = parse_message(&message(usage)).unwrap_err();
        assert!(!err.to_string().contains(marker), "error echoed the value");
        assert!(
            !format!("{err:?}").contains(marker),
            "error echoed the value"
        );
    }

    // A provider tier string is not accepted as text: only the four fixed values parse,
    // and a rejected value is not echoed.
    let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
    usage["provider_service_tier"] = json!(marker);
    let err = parse_message(&message(usage)).unwrap_err();
    assert!(!err.to_string().contains(marker));
    assert!(!format!("{err:?}").contains(marker));
}

#[test]
fn provider_service_tiers_roundtrip() {
    for (tier, text) in [
        (ProviderServiceTier::Default, "default"),
        (ProviderServiceTier::Flex, "flex"),
        (ProviderServiceTier::Priority, "priority"),
        (ProviderServiceTier::Unknown, "unknown"),
    ] {
        assert_eq!(serde_json::to_value(tier).unwrap(), json!(text));
        assert_eq!(
            serde_json::from_value::<ProviderServiceTier>(json!(text)).unwrap(),
            tier
        );
    }
}

#[test]
fn cache_write_is_both_fields_or_neither() {
    for partial in [json!({"tokens": 20}), json!({"cost_per_token_nano": 3750})] {
        let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
        usage["cache_write"] = partial;
        let err = parse_message(&message(usage)).unwrap_err();
        assert_eq!(err.class(), FailureClass::Malformed);
    }
}

#[test]
fn unknown_stop_reason_or_tier_is_classified_unknown() {
    for (key, value) in [
        ("stop_reason", json!("brand_new_reason")),
        ("requested_service_tier", json!("turbo")),
        ("provider_service_tier", json!("turbo")),
    ] {
        let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
        usage[key] = value;
        let err = parse_message(&message(usage)).unwrap_err();
        assert_eq!(err.class(), FailureClass::Unknown, "{key}");
    }
}

#[test]
fn wrong_typed_optional_field_is_malformed() {
    let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
    usage["ttft_ms"] = json!("fast");
    let err = parse_message(&message(usage)).unwrap_err();
    assert_eq!(err.class(), FailureClass::Malformed);
}

#[test]
fn version_two_error_messages_do_not_echo_payload_values() {
    let marker = "secret-model-name-xyz";
    let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
    usage["input_tokens"] = json!(marker);
    let err = parse_message(&message(usage)).unwrap_err();
    assert!(!err.to_string().contains(marker));
    assert!(!format!("{err:?}").contains(marker));
}

#[test]
fn oversized_version_two_envelope_is_refused_with_length_only() {
    let mut r = report(CHAT);
    r.inference_type = InferenceType::Embedding;
    r.usage = RecordUsageApiRequestV2::Embedding {
        model: "m".repeat(MAX_ENVELOPE_BYTES),
        input_tokens: 1,
        id: Some("x".into()),
        provider_attribution: Default::default(),
    };
    match envelope(r).try_to_json() {
        Err(EncodeError::EnvelopeTooLarge(len)) => assert!(len > MAX_ENVELOPE_BYTES),
        other => panic!("expected EnvelopeTooLarge, got {other:?}"),
    }
}

#[test]
fn producer_cloud_api_is_known_and_others_map_to_other() {
    assert_eq!(
        serde_json::to_value(Producer::CloudApi).unwrap(),
        "cloud-api"
    );
    assert_eq!(
        parse_message(&message(serde_json::from_str(CHAT).unwrap()))
            .map(|m| match m {
                ParsedMessage::UsageV2(e) => e.producer,
                _ => panic!("not v2"),
            })
            .unwrap(),
        Producer::CloudApi
    );
}

#[test]
fn removed_fields_are_not_carried() {
    let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
    usage["admission_id"] = json!("3e9c6f4d-a051-4d8b-8f74-8b1a5c4d9e04");
    usage["response_id"] = json!("2d8b5e3c-9f40-4c7a-9e63-7a0f4b3c8d03");
    let parsed = expect_v2(&message(usage));
    let out = serde_json::to_value(&parsed.usage).unwrap();
    assert!(out.get("admission_id").is_none() && out.get("response_id").is_none());
    assert_eq!(out, serde_json::from_str::<Value>(CHAT_FULL).unwrap());
}

/// The payload `type` and the `inference_type` must agree; a mismatch is refused and the
/// error does not echo the message.
#[test]
fn inference_type_must_fit_the_payload_type() {
    let allowed: &[(&str, &[&str])] = &[
        (
            "chat_completion",
            &["chat_completion", "chat_completion_stream"],
        ),
        ("image_generation", &["image_generation", "image_edit"]),
        ("embedding", &["embedding"]),
        ("rerank", &["rerank"]),
        ("score", &["score"]),
        ("privacy_classify", &["privacy_classify"]),
        ("audio_transcription", &["audio_transcription"]),
        ("decisions", &["decisions"]),
    ];
    let all = [
        "chat_completion",
        "chat_completion_stream",
        "image_generation",
        "image_edit",
        "audio_transcription",
        "rerank",
        "score",
        "embedding",
        "privacy_classify",
        "decisions",
    ];
    for (_, body) in USAGE_FIXTURES {
        let base: Value = serde_json::from_str(body).unwrap();
        let ty = base["type"].as_str().unwrap().to_owned();
        let ok = allowed.iter().find(|(t, _)| *t == ty).unwrap().1;
        for kind in all {
            let mut usage = base.clone();
            usage["inference_type"] = json!(kind);
            let result = parse_message(&message(usage));
            if ok.contains(&kind) {
                assert!(result.is_ok(), "{ty} with {kind} must parse");
            } else {
                let err = result.unwrap_err();
                assert!(
                    matches!(err, EnvelopeError::InvalidField("inference_type")),
                    "{ty}/{kind}"
                );
                assert_eq!(err.class(), FailureClass::Malformed);
                assert!(!err.to_string().contains(kind));
            }
        }
    }
}

#[test]
fn encode_refuses_malformed_identifiers_without_echoing_them() {
    let marker = "Zq-Not-A-Uuid";
    for (field, expected) in [("inference_id", "inference_id"), ("model_id", "model_id")] {
        for bad in [marker, "", "0B6F3C1A-7D2E-4A58-9C41-5E8D2F1A6B01"] {
            let mut r = report(CHAT);
            match field {
                "inference_id" => r.inference_id = bad.to_owned(),
                _ => r.model_id = bad.to_owned(),
            }
            let err = envelope(r).try_to_json().unwrap_err();
            assert_eq!(err, EncodeError::InvalidField(expected));
            assert!(!err.to_string().contains(marker));
            assert!(!format!("{err:?}").contains(marker));
        }
    }
}

#[test]
fn encode_refuses_an_inference_type_that_does_not_fit_the_payload() {
    let mut r = report(CHAT);
    r.inference_type = InferenceType::Embedding;
    assert_eq!(
        envelope(r).try_to_json().unwrap_err(),
        EncodeError::InvalidField("inference_type")
    );
}

#[test]
fn encode_always_writes_the_current_version() {
    let mut env = envelope(report(CHAT));
    env.v = 1;
    let wire: Value = serde_json::from_str(&env.try_to_json().unwrap()).unwrap();
    assert_eq!(wire["v"], 2);
    assert!(matches!(
        parse_message(wire.to_string().as_bytes()),
        Ok(ParsedMessage::UsageV2(_))
    ));
}

#[test]
fn non_object_usage_is_reported_missing_inference_id() {
    for usage in [json!(null), json!("text"), json!([1])] {
        assert!(matches!(
            parse_message(&message(usage)),
            Err(EnvelopeError::MissingField("inference_id"))
        ));
    }
}

type Mutation = Box<dyn Fn(&mut Vec<Value>)>;

fn with_signatures(mutate: impl FnOnce(&mut Vec<Value>)) -> Value {
    let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
    let list = usage["signatures"].as_array_mut().unwrap();
    mutate(list);
    usage
}

#[test]
fn signatures_roundtrip_and_are_optional() {
    let parsed = expect_v2(&message(serde_json::from_str(CHAT_FULL).unwrap()));
    assert_eq!(parsed.usage.signatures.as_ref().unwrap().len(), 2);
    let plain = expect_v2(&message(serde_json::from_str(CHAT).unwrap()));
    assert!(plain.usage.signatures.is_none());
}

#[test]
fn invalid_signature_entries_are_dropped_and_counted_and_the_usage_is_kept() {
    // Each case damages entry 0 (a gateway ecdsa signature); entry 1 stays good.
    let cases: Vec<(&str, Mutation)> = vec![
        ("text", Box::new(|l| l[0]["text"] = json!("free text here"))),
        (
            "text_one_hash",
            Box::new(|l| l[0]["text"] = json!("a".repeat(64))),
        ),
        (
            "signature_empty",
            Box::new(|l| l[0]["signature"] = json!("")),
        ),
        (
            "signature_long",
            Box::new(|l| l[0]["signature"] = json!("a".repeat(1025))),
        ),
        (
            "signature_space",
            Box::new(|l| l[0]["signature"] = json!("ab cd")),
        ),
        (
            "address_long",
            Box::new(|l| l[0]["signing_address"] = json!("a".repeat(256))),
        ),
        (
            "address_empty",
            Box::new(|l| l[0]["signing_address"] = json!("")),
        ),
        ("chat_id_empty", Box::new(|l| l[0]["chat_id"] = json!(""))),
        (
            "chat_id_space",
            Box::new(|l| l[0]["chat_id"] = json!("a b")),
        ),
        (
            "unknown_algo",
            Box::new(|l| l[0]["signing_algo"] = json!("rsa")),
        ),
        (
            "unknown_kind",
            Box::new(|l| l[0]["signature_kind"] = json!("other")),
        ),
        ("wrong_type", Box::new(|l| l[0]["signature"] = json!(7))),
        ("not_an_object", Box::new(|l| l[0] = json!("x"))),
        (
            "duplicate",
            Box::new(|l| {
                let c = l[1].clone();
                l[0] = c;
            }),
        ),
    ];
    for (name, mutate) in cases {
        let usage = with_signatures(mutate);
        let parsed = expect_v2(&message(usage));
        assert_eq!(parsed.signatures_dropped, 1, "{name}");
        let kept = parsed.usage.signatures.expect("good entry kept");
        assert_eq!(kept.len(), 1, "{name}");
        assert_eq!(kept[0].signing_algo, SigningAlgo::Ed25519, "{name}");
        // The billing fields are intact.
        assert_eq!(parsed.usage.model_id, report(CHAT_FULL).model_id, "{name}");
    }
}

#[test]
fn too_many_signatures_keep_the_first_eight() {
    let usage = with_signatures(|l| {
        let c = l[0].clone();
        for i in 0..9 {
            let mut e = c.clone();
            e["chat_id"] = json!(format!("c{i}"));
            l.push(e);
        }
    });
    let parsed = expect_v2(&message(usage));
    assert_eq!(parsed.usage.signatures.unwrap().len(), 8);
    assert_eq!(parsed.signatures_dropped, 3);
}

#[test]
fn malformed_signatures_field_is_dropped_whole() {
    for bad in [json!("text"), json!({"a": 1}), json!(7)] {
        let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
        usage["signatures"] = bad;
        let parsed = expect_v2(&message(usage));
        assert!(parsed.usage.signatures.is_none());
        assert_eq!(parsed.signatures_dropped, 1);
    }
    for absent in [json!(null), json!([])] {
        let mut usage: Value = serde_json::from_str(CHAT_FULL).unwrap();
        usage["signatures"] = absent;
        let parsed = expect_v2(&message(usage));
        assert!(parsed.usage.signatures.is_none());
        assert_eq!(parsed.signatures_dropped, 0);
    }
    let parsed = expect_v2(&message(serde_json::from_str(CHAT_FULL).unwrap()));
    assert_eq!(parsed.signatures_dropped, 0);
}

#[test]
fn chat_id_is_one_to_255_printable_ascii_bytes_at_read_and_encode() {
    let cases: Vec<(&str, String, bool)> = vec![
        ("255", "a".repeat(255), true),
        ("256", "a".repeat(256), false),
        ("space", "a b".into(), false),
        ("nul", "a\u{0}b".into(), false),
        ("non_ascii", "chat\u{e9}".into(), false),
        ("empty", String::new(), false),
    ];
    for (name, id, ok) in cases {
        let usage = with_signatures(|l| l[0]["chat_id"] = json!(id.clone()));
        let parsed = expect_v2(&message(usage));
        assert_eq!(parsed.signatures_dropped == 0, ok, "read {name}");
        let mut r = report(CHAT_FULL);
        r.signatures.as_mut().unwrap()[0].chat_id = id;
        assert_eq!(envelope(r).try_to_json().is_ok(), ok, "encode {name}");
    }
}

#[test]
fn signature_text_formats_match_the_consumer() {
    let h = "a".repeat(64);
    let g = "0123456789abcdef".repeat(4);
    let cases: Vec<(&str, Option<&str>, String, bool)> = vec![
        ("gateway pair", Some("gateway"), format!("{h}:{g}"), true),
        ("tee pair", Some("provider_tee"), format!("{h}:{g}"), true),
        (
            "tee with model",
            Some("provider_tee"),
            format!("zai-org/GLM-4.6:{h}:{g}"),
            true,
        ),
        (
            "model id with colon",
            Some("provider_tee"),
            format!("vendor/model:free:{h}:{g}"),
            true,
        ),
        ("legacy pair", None, format!("{h}:{g}"), true),
        ("legacy with model", None, format!("m:{h}:{g}"), true),
        (
            "gateway with model",
            Some("gateway"),
            format!("m:{h}:{g}"),
            false,
        ),
        (
            "uppercase hex",
            Some("gateway"),
            format!("{}:{g}", h.to_uppercase()),
            false,
        ),
        ("short hash", Some("gateway"), format!("abc:{g}"), false),
        ("one part", Some("gateway"), h.clone(), false),
        ("empty", None, String::new(), false),
        (
            "empty model",
            Some("provider_tee"),
            format!(":{h}:{g}"),
            false,
        ),
        (
            "model with space",
            Some("provider_tee"),
            format!("a b:{h}:{g}"),
            false,
        ),
        ("free text", None, "the user asked about cats".into(), false),
        (
            "long model",
            Some("provider_tee"),
            format!("{}:{h}:{g}", "m".repeat(257)),
            false,
        ),
        (
            "max model",
            Some("provider_tee"),
            format!("{}:{h}:{g}", "m".repeat(256)),
            true,
        ),
        (
            "non-ascii model",
            Some("provider_tee"),
            format!("modèle:{h}:{g}"),
            false,
        ),
    ];
    for (name, kind, text, ok) in cases {
        let usage = with_signatures(|l| {
            l[0]["text"] = json!(text);
            match kind {
                Some(k) => l[0]["signature_kind"] = json!(k),
                None => {
                    l[0].as_object_mut().unwrap().remove("signature_kind");
                }
            }
        });
        let parsed = expect_v2(&message(usage));
        assert_eq!(parsed.signatures_dropped == 0, ok, "{name}");
    }
}

#[test]
fn encode_refuses_malformed_signatures_without_echo() {
    let marker = "zq-free-text-marker";
    let mut r = report(CHAT_FULL);
    r.signatures.as_mut().unwrap()[0].text = marker.to_owned();
    let err = envelope(r).try_to_json().unwrap_err();
    assert_eq!(err, EncodeError::InvalidField("signatures"));
    assert!(!err.to_string().contains(marker) && !format!("{err:?}").contains(marker));
}

#[test]
fn address_and_signature_accept_any_printable_ascii_within_bounds() {
    let usage = with_signatures(|l| {
        l[0]["signing_address"] = json!("a".repeat(255));
        l[1]["signature"] = json!("Zm9v+/=".repeat(100));
    });
    assert_eq!(expect_v2(&message(usage)).signatures_dropped, 0);
}
