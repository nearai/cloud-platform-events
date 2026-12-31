//! Wire types of `admit`: shape, route rules, error codes and their HTTP statuses.

use cloud_platform_events::admit::*;
use cloud_platform_events::ids::MAX_ATTEMPT;
use cloud_platform_events::registry::Product;
use cloud_platform_events::v3::Id;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

const REQ: &str = "0197a3b2-5c4d-7e8f-9a0b-1c2d3e4f5a6b";
const ORG: &str = "11111111-2222-4333-8444-555555555555";
const KEY: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
const WS: &str = "22222222-3333-4444-8555-666666666666";
const USER: &str = "33333333-4444-4555-8666-777777777777";
const INC: &str = "api-1:0197a3b2-0000-7000-8000-000000000001";

fn id(s: &str) -> Id {
    Uuid::parse_str(s).unwrap().into()
}

fn body() -> Value {
    json!({
        "decision": "allow", "status": "ok", "tier": "headroom",
        "org_id": ORG, "api_key_id": KEY,
        "identity": {"workspace_id": WS, "created_by_user_id": USER},
        "dispatch": {"max_tokens_inject": 4096, "request_priority": 3},
        "admission": {
            "est_micro": 2000, "est_tokens": 900,
            "prices": [[{"meter": "input_tokens", "price_per_m_nano": 270000000}],
                       [{"meter": "input_tokens", "price_per_m_nano": 300000000}]],
            "dp": "dp1",
            "scopes": [{"kind": 0, "id": ORG, "window_id": 0}],
            "holder": null
        },
        "route": [
            {"provider_id": "p1", "provider_type": "vllm", "upstream_model": "m",
             "endpoint_ref": "e1", "limits": {"max_tokens": 8192, "timeout_ms": null},
             "price_idx": 0, "attested": true},
            {"provider_id": "p2", "provider_type": "external", "upstream_model": "m",
             "endpoint_ref": "e2", "price_idx": 1}
        ],
        "catalog_version": 12, "receipt": null, "request_id": REQ
    })
}

#[test]
fn the_200_body_round_trips_and_ignores_unknown_fields() {
    let mut v = body();
    v["future_field"] = json!(1);
    v["route"][0]["limits"]["future_limit"] = json!(1);
    let ok: AdmitAllowed = serde_json::from_value(v).unwrap();
    assert_eq!(ok.decision, Decision::Allow);
    assert_eq!(ok.route.len(), 2);
    assert!(ok.route[0].attested && !ok.route[1].attested);
    assert_eq!(ok.route_unknown_provider, 0);
    assert_eq!(ok.identity.workspace_id, id(WS));
    assert_eq!(ok.identity.created_by_user_id, id(USER));
    assert_eq!(ok.dispatch.request_priority, 3);
    let back: AdmitAllowed = serde_json::from_value(serde_json::to_value(&ok).unwrap()).unwrap();
    assert_eq!(back, ok);
    // `price_version` is not on the wire.
    assert!(serde_json::to_string(&ok)
        .unwrap()
        .contains("catalog_version"));
    assert!(!serde_json::to_string(&ok)
        .unwrap()
        .contains("price_version"));
}

#[test]
fn the_original_reader_needs_no_identity_type_annotation() {
    let mut value = body();
    value["route"][1]["attested"] = Value::Bool(true);
    let json = value.to_string();
    let mut reader = serde_json::Deserializer::from_str(&json);

    let allowed = AdmitAllowed::deserialize(&mut reader).unwrap();

    assert!(allowed.route_is_consistent());
}

#[test]
fn a_null_creator_does_not_change_the_workspace_or_key() {
    let mut value = body();
    value["identity"]["created_by_user_id"] = Value::Null;

    let allowed: AdmitAllowedV2 = serde_json::from_value(value.clone()).unwrap();
    let encoded = serde_json::to_value(&allowed).unwrap();

    assert_eq!(allowed.api_key_id, id(KEY));
    assert_eq!(allowed.identity.workspace_id, id(WS));
    assert_eq!(allowed.identity.created_by_user_id, None);
    assert_eq!(encoded["identity"], value["identity"]);
    assert!(serde_json::from_value::<AdmitAllowed>(value).is_err());
}

#[test]
fn the_creator_must_be_present_and_well_formed() {
    let mut value = body();
    let identity = value["identity"].as_object_mut().unwrap();
    let user = identity.remove("created_by_user_id").unwrap();

    assert!(serde_json::from_value::<AdmitAllowedV2>(value.clone()).is_err());

    value["identity"]["created_by_user_id"] = Value::Bool(false);
    assert!(serde_json::from_value::<AdmitAllowedV2>(value.clone()).is_err());

    value["identity"]["created_by_user_id"] = user;
    value["identity"]["workspace_id"] = Value::Null;
    assert!(serde_json::from_value::<AdmitAllowedV2>(value).is_err());
}

#[test]
fn a_route_must_name_prices_and_may_not_mix_attested_after_an_attested_first() {
    let mut ok: AdmitAllowed = serde_json::from_value(body()).unwrap();
    assert!(!ok.route_is_consistent(), "attested first, plain second");
    ok.route[1].attested = true;
    assert!(ok.route_is_consistent());
    ok.route[1].price_idx = 2;
    assert!(!ok.route_is_consistent());
    ok.route.clear();
    assert!(!ok.route_is_consistent());
}

#[test]
fn attempts_follow_the_candidate_order_within_u16_bounds() {
    assert_eq!(candidate_attempt(0, 0), Some(0));
    assert_eq!(candidate_attempt(5, 2), Some(7));
    assert_eq!(candidate_attempt(MAX_ATTEMPT, 0), Some(MAX_ATTEMPT));
    assert_eq!(candidate_attempt(MAX_ATTEMPT, 1), None);
    assert_eq!(candidate_attempt(0, usize::MAX), None);
}

#[test]
fn error_codes_map_to_the_contract_statuses() {
    let table = [
        (ErrorCode::InvalidKey, "invalid_key", 401),
        (ErrorCode::KeyRevoked, "key_revoked", 401),
        (ErrorCode::Inactive, "inactive", 401),
        (ErrorCode::BudgetExhausted, "budget_exhausted", 402),
        (
            ErrorCode::ApiKeyLimitExceeded,
            "api_key_limit_exceeded",
            402,
        ),
        (ErrorCode::Debt, "debt", 402),
        (ErrorCode::LimitZero, "limit_zero", 402),
        (ErrorCode::InsufficientBudget, "insufficient_budget", 402),
        (ErrorCode::RequestIdReused, "request_id_reused", 409),
        (ErrorCode::AttemptReused, "attempt_reused", 409),
        (ErrorCode::RequestIdConflict, "request_id_conflict", 409),
        (ErrorCode::RateLimited, "rate_limited", 429),
        (ErrorCode::ConcurrencyLimited, "concurrency_limited", 429),
        (ErrorCode::AdmissionRebuilding, "admission_rebuilding", 503),
        (
            ErrorCode::AdmissionUnavailable,
            "admission_unavailable",
            503,
        ),
        (ErrorCode::InvalidRequest, "invalid_request", 400),
        (ErrorCode::ModelNotAllowed, "model_not_allowed", 403),
        (ErrorCode::ModelNotFound, "model_not_found", 404),
        (ErrorCode::NoRoute, "no_route", 503),
        (
            ErrorCode::ContextLengthExceeded,
            "context_length_exceeded",
            400,
        ),
    ];
    assert_eq!(table.len(), ErrorCode::ALL.len());
    for (code, name, status) in table {
        assert!(ErrorCode::ALL.contains(&code));
        assert_eq!(serde_json::to_value(code).unwrap(), json!(name));
        assert_eq!(code.http_status(), status, "{name}");
        // Only a store outage is a fault a client retries elsewhere.
        assert_eq!(code.is_fault(), name == "admission_unavailable");
        assert!(!code.message().is_empty());
    }
}

#[test]
fn a_denial_body_parses() {
    let d: AdmitDenied = serde_json::from_value(json!({
        "code": "insufficient_budget", "message": "insufficient budget",
        "status": "insufficient", "scope_idx": 1, "reason": "final",
        "retry_after_ms": null, "request_id": REQ
    }))
    .unwrap();
    assert_eq!(d.code, ErrorCode::InsufficientBudget);
    assert_eq!(d.reason, Some(DenialReason::Final));
    assert_eq!(d.scope_idx, Some(1));
}

#[test]
fn the_request_never_prints_its_credential() {
    let req = AdmitRequest {
        request_id: id(REQ),
        attempt: 0,
        incarnation: INC.into(),
        key_credential: "sk-secret-credential".into(),
        product: Product::Chat,
        model: "some/model".into(),
        input_bytes: 10,
        max_tokens: None,
        holder_hint: None,
        input_tokens_est: None,
        capabilities: Capabilities::default(),
    };
    let shown = format!("{req:?}");
    assert!(!shown.contains("secret") && !shown.contains("some/model"));
    assert!(req.is_valid());
    let v = serde_json::to_value(&req).unwrap();
    assert!(v.get("pinned_signing_key").is_none());
    assert_eq!(v["capabilities"], json!({"echoes_holder": false}));
    let back: AdmitRequest = serde_json::from_value(v).unwrap();
    assert_eq!(back, req);
    let mut late = req;
    late.attempt = MAX_ATTEMPT + 1;
    assert!(!late.is_valid());
}

#[test]
fn an_unknown_provider_type_skips_that_candidate_and_is_counted() {
    let mut v = body();
    v["route"].as_array_mut().unwrap().insert(
        0,
        json!({"provider_id": "p0", "provider_type": "future_kind", "upstream_model": "m",
               "endpoint_ref": "e0", "price_idx": 0, "attested": true, "extra": 1}),
    );
    let ok: AdmitAllowed = serde_json::from_value(v).unwrap();
    assert_eq!(ok.route.len(), 2);
    assert_eq!(ok.route[0].provider_id, "p1");
    assert_eq!(ok.route_unknown_provider, 1);
    assert!(!serde_json::to_string(&ok)
        .unwrap()
        .contains("route_unknown_provider"));

    // None left: the body still decodes; the route is empty and not usable (503 no_route).
    let mut v = body();
    for c in v["route"].as_array_mut().unwrap() {
        c["provider_type"] = json!("future_kind");
    }
    let none: AdmitAllowed = serde_json::from_value(v).unwrap();
    assert!(none.route.is_empty());
    assert_eq!(none.route_unknown_provider, 2);
    assert!(!none.route_is_consistent());
}

#[test]
fn a_malformed_known_candidate_still_fails_the_body() {
    for bad in [json!(7), json!(null)] {
        let mut v = body();
        v["route"][0]["provider_type"] = bad;
        assert!(serde_json::from_value::<AdmitAllowed>(v).is_err());
    }
    let mut v = body();
    v["route"][1]
        .as_object_mut()
        .unwrap()
        .remove("endpoint_ref");
    assert!(serde_json::from_value::<AdmitAllowed>(v).is_err());
}

fn request() -> AdmitRequest {
    AdmitRequest {
        request_id: id(REQ),
        attempt: 0,
        incarnation: INC.into(),
        key_credential: "sk-secret".into(),
        product: Product::Chat,
        model: "some/model".into(),
        input_bytes: 10,
        max_tokens: None,
        holder_hint: None,
        input_tokens_est: Some(1200),
        capabilities: Capabilities::default(),
    }
}

#[test]
fn a_denial_without_a_request_id_parses() {
    let d: AdmitDenied =
        serde_json::from_value(json!({"code": "invalid_request", "message": "m"})).unwrap();
    assert_eq!(d.request_id, None);
}

#[test]
fn the_request_limits_are_checked_by_is_valid() {
    assert!(request().is_valid());
    let bad = |f: &dyn Fn(&mut AdmitRequest)| {
        let mut r = request();
        f(&mut r);
        assert!(!r.is_valid());
    };
    let edge = |f: &dyn Fn(&mut AdmitRequest)| {
        let mut r = request();
        f(&mut r);
        assert!(r.is_valid());
    };
    edge(&|r| r.model = "m".repeat(MAX_MODEL_LEN));
    bad(&|r| r.model = "m".repeat(MAX_MODEL_LEN + 1));
    bad(&|r| r.model = String::new());
    edge(&|r| r.holder_hint = Some("h".repeat(MAX_HOLDER_HINT_LEN)));
    bad(&|r| r.holder_hint = Some("h".repeat(MAX_HOLDER_HINT_LEN + 1)));
    edge(&|r| r.key_credential = "k".repeat(MAX_KEY_CREDENTIAL_LEN));
    bad(&|r| r.key_credential = "k".repeat(MAX_KEY_CREDENTIAL_LEN + 1));
    bad(&|r| r.key_credential = String::new());
    bad(&|r| r.attempt = MAX_ATTEMPT + 1);
    bad(&|r| r.incarnation = "api-1:boot".into());
    // Every field at its own limit still fits in the body limit.
    let mut full = request();
    full.model = "m".repeat(MAX_MODEL_LEN);
    full.key_credential = "k".repeat(MAX_KEY_CREDENTIAL_LEN);
    full.holder_hint = Some("h".repeat(MAX_HOLDER_HINT_LEN));
    full.incarnation = format!("{}:0197a3b2-0000-7000-8000-000000000001", "i".repeat(63));
    assert!(full.is_valid());
    assert!(serde_json::to_vec(&full).unwrap().len() <= MAX_BODY_BYTES);
}

#[test]
fn the_incarnation_is_an_instance_id_and_a_boot_uuid() {
    let boot = "0197a3b2-0000-7000-8000-000000000001";
    assert!(is_incarnation(INC));
    assert!(is_incarnation(&format!("{}:{boot}", "i".repeat(63))));
    assert!(!is_incarnation(&format!("{}:{boot}", "i".repeat(64))));
    for bad in [
        boot.to_owned(),
        format!(":{boot}"),
        "api-1:boot".to_owned(),
        format!("api-1:{}", boot.to_uppercase()),
        format!("-api:{boot}"),
        format!("api 1:{boot}"),
        format!("api-1:{boot}:"),
        String::new(),
    ] {
        assert!(!is_incarnation(&bad), "{bad}");
    }
}

#[cfg(feature = "fixtures")]
mod fixtures {
    use super::*;

    /// A fixture decodes and writes back to the same JSON: it is the canonical spelling.
    fn canonical<T: serde::de::DeserializeOwned + serde::Serialize>(text: &str) -> T {
        let value: Value = serde_json::from_str(text).unwrap();
        let typed: T = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&typed).unwrap(), value);
        typed
    }

    #[test]
    fn the_request_fixture_is_canonical_and_valid() {
        let r: AdmitRequest = canonical(cloud_platform_events::admit::fixtures::REQUEST);
        assert!(r.is_valid());
        assert_eq!(r.input_tokens_est, Some(1200));
    }

    #[test]
    fn every_200_fixture_is_canonical_and_usable() {
        let by_name = |n: &str| {
            let text = cloud_platform_events::admit::fixtures::ALLOWED
                .iter()
                .find(|(name, _)| *name == n)
                .unwrap()
                .1;
            canonical::<AdmitAllowed>(text)
        };
        let ok = by_name("allow");
        assert!(ok.route_is_consistent());
        assert_eq!((ok.decision, ok.status), (Decision::Allow, Status::Ok));
        assert_eq!(by_name("allow_dup").status, Status::Dup);
        assert_eq!(by_name("allow_degraded").decision, Decision::DegradedAllow);
        assert_eq!(cloud_platform_events::admit::fixtures::ALLOWED.len(), 3);
    }

    #[test]
    fn both_readers_preserve_existing_success_responses() {
        for &(name, text) in cloud_platform_events::admit::fixtures::ALLOWED {
            let old: AdmitAllowed = canonical(text);
            let new: AdmitAllowedV2 = canonical(text);

            assert_eq!(
                new.identity.created_by_user_id,
                Some(old.identity.created_by_user_id),
                "{name}"
            );
            assert_eq!(
                new.route_is_consistent(),
                old.route_is_consistent(),
                "{name}"
            );
        }
    }

    #[test]
    fn every_denial_code_has_one_canonical_fixture_with_its_fixed_message() {
        assert_eq!(
            cloud_platform_events::admit::fixtures::DENIED.len(),
            ErrorCode::ALL.len()
        );
        for code in ErrorCode::ALL {
            let (_, text) = cloud_platform_events::admit::fixtures::DENIED
                .iter()
                .find(|(c, _)| *c == code)
                .unwrap_or_else(|| panic!("no fixture for {code:?}"));
            let d: AdmitDenied = canonical(text);
            assert_eq!(d.code, code);
            assert_eq!(d.message, code.message());
            assert_eq!(d.request_id, Some(id(REQ)));
        }
    }
}

#[test]
fn unknown_denial_values_fall_back_instead_of_failing() {
    let d: AdmitDenied = serde_json::from_value(json!({
        "code": "a_future_code", "message": "m",
        "status": "a_future_status", "reason": "a_future_reason"
    }))
    .unwrap();
    assert_eq!(d.code, ErrorCode::Unknown);
    assert!(!d.code.is_fault());
    assert_eq!(d.status, Some(DenialStatus::Unknown));
    assert_eq!(d.reason, Some(DenialReason::Unknown));
    assert!(!ErrorCode::ALL.contains(&ErrorCode::Unknown));
}

#[test]
fn dispatch_fallback_enabled_roundtrips_and_defaults_to_false() {
    let on: Dispatch = serde_json::from_value(json!({"fallback_enabled": true})).unwrap();
    assert!(on.fallback_enabled);
    assert_eq!(
        serde_json::to_value(on).unwrap()["fallback_enabled"],
        json!(true)
    );

    let old: Dispatch = serde_json::from_value(json!({"request_priority": 3})).unwrap();
    assert!(!old.fallback_enabled);
    assert_eq!(old.request_priority, 3);
    assert_eq!(
        serde_json::to_value(old).unwrap()["fallback_enabled"],
        json!(false)
    );
}
