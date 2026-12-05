//! Wire types of `admit`: shape, route rules, error codes and their HTTP statuses.

use cloud_platform_events::admit::*;
use cloud_platform_events::ids::MAX_ATTEMPT;
use cloud_platform_events::registry::Product;
use cloud_platform_events::v3::Id;
use serde_json::{json, Value};
use uuid::Uuid;

const REQ: &str = "0197a3b2-5c4d-7e8f-9a0b-1c2d3e4f5a6b";
const ORG: &str = "11111111-2222-4333-8444-555555555555";
const KEY: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

fn id(s: &str) -> Id {
    Uuid::parse_str(s).unwrap().into()
}

fn body() -> Value {
    json!({
        "decision": "allow", "status": "ok", "tier": "headroom",
        "org_id": ORG, "api_key_id": KEY,
        "dispatch": {"max_tokens_inject": 4096},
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
    ];
    assert_eq!(table.len(), ErrorCode::ALL.len());
    for (code, name, status) in table {
        assert!(ErrorCode::ALL.contains(&code));
        assert_eq!(serde_json::to_value(code).unwrap(), json!(name));
        assert_eq!(code.http_status(), status, "{name}");
        // Only a store outage is a fault a client retries elsewhere.
        assert_eq!(code.is_fault(), name == "admission_unavailable");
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
        incarnation: "api-1:boot".into(),
        key_credential: "sk-secret-credential".into(),
        product: Product::Chat,
        model: "some/model".into(),
        input_bytes: 10,
        max_tokens: None,
        holder_hint: None,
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
