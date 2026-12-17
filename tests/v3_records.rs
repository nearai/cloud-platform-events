//! v3 records: wire shape, derived checks, routing functions, the manifest
//! and the committed JSON Schema.

use cloud_platform_events::ids::*;
use cloud_platform_events::manifest::{self, Class, RecordKind};
use cloud_platform_events::registry::*;
use cloud_platform_events::v3::*;
use cloud_platform_events::SignatureKind;
use serde_json::{json, Value};
use uuid::Uuid;

fn u(s: &str) -> Uuid {
    Uuid::parse_str(s).unwrap()
}

fn ts(s: &str) -> Ts {
    Ts(s.parse().unwrap())
}

const ORG: &str = "11111111-2222-4333-8444-555555555555";
const KEY: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
const REQ: &str = "0197a3b2-5c4d-7e8f-9a0b-1c2d3e4f5a6b";

fn header(t: EventType) -> Header {
    Header {
        event_type: t,
        schema_version: t.schema_version(),
        env: Env::Staging,
        org_id: u(ORG).into(),
        partition_key: ORG.into(),
        producer_host_id: "api-1.internal".into(),
        producer: ProducerInfo {
            service: Service::CloudApi,
            instance_id: "api-1".into(),
            incarnation: "api-1:0197a3b2-0000-7000-8000-000000000001".into(),
            build: "0123456789abcdef0123456789abcdef01234567".into(),
        },
        occurred_at: ts("2026-12-05T10:11:12.123456Z"),
        emitted_at: ts("2026-12-05T10:11:12.234567Z"),
        trace_id: None,
        residency: None,
    }
}

fn usage() -> UsageRecord {
    let req = u(REQ);
    let at = ts("2026-12-05T10:11:12.123456Z");
    UsageRecord {
        header: header(EventType::Usage),
        payload: UsagePayload {
            request_id: req.into(),
            attempt: 2,
            dp: "dp1".into(),
            api_key_id: Some(u(KEY).into()),
            workspace_id: None,
            product: Product::Chat,
            model_id: "deepseek-ai/DeepSeek-V3.1".into(),
            provider_id: Some("prov-1".into()),
            provider_service_tier: Some(cloud_platform_events::ProviderServiceTier::Default),
            requested_service_tier: Some(cloud_platform_events::RequestedServiceTier::Priority),
            stop_reason: Some(cloud_platform_events::StopReason::Stop),
            status: UsageStatus::Ok,
            outcome: Outcome::Completed,
            billing_basis: BillingBasis::Actual,
            parts: 1,
            meters: vec![
                MeterLine {
                    meter: Meter::InputTokens,
                    qty: 1200,
                    unit: MeterUnit::Token,
                },
                MeterLine {
                    meter: Meter::OutputTokens,
                    qty: 350,
                    unit: MeterUnit::Token,
                },
            ],
            catalog_version: 7,
            gross_nano: 1_234_567,
            provider_discount_bp: Some(2_500),
            admission: Admission {
                path: AdmissionPath::Admitted,
                tier: Tier::Headroom,
                is_final: true,
                billed_attempts: Some(vec![2]),
                est_micro: 2_000,
                cost_micro: 1_235,
                scopes: scopes_for(&u(ORG), Some(&u(KEY)), at),
                holder: None,
                reserved_attempt: Some(1),
            },
            receipt: None,
            ttft_ms: Some(180),
            duration_ms: Some(2_400),
            itl_ms: None,
        },
    }
}

fn telemetry() -> TelemetryRecord {
    let mut h = header(EventType::Telemetry);
    h.org_id = Uuid::nil().into();
    h.partition_key = REQ.into();
    TelemetryRecord {
        header: h,
        payload: TelemetryPayload {
            request_id: u(REQ).into(),
            attempt: None,
            dp: "dp1".into(),
            api_key_id: None,
            workspace_id: None,
            product: None,
            model_id: None,
            admit_status: AdmitStatus::NotReached,
            http_status: 401,
            error_type: ErrorType::Auth,
            tier: None,
            ttft_ms: None,
            duration_ms: None,
            queue_ms: None,
            meters: None,
            cache: CacheState::None,
        },
    }
}

fn signature() -> SignatureRecord {
    let mut h = header(EventType::Signature);
    h.partition_key = signature_partition_key(&u(ORG), &u(REQ));
    SignatureRecord {
        header: h,
        payload: SignaturePayload {
            request_id: u(REQ).into(),
            attempt: 1,
            alg: SignatureAlg::Ecdsa,
            chat_id: "chatcmpl-abc123".into(),
            text: format!(
                "deepseek-ai/DeepSeek-V3.1:{}:{}",
                "a".repeat(64),
                "b".repeat(64)
            ),
            signature: "0x1f2e3d4c".into(),
            signing_address: "0xAbC123".into(),
            signature_kind: SignatureKind::ProviderTee,
            created_at: ts("2026-12-05T10:11:12.123456Z"),
        },
    }
}

fn value<T: serde::Serialize>(t: &T) -> Value {
    serde_json::to_value(t).unwrap()
}

#[test]
fn usage_record_has_only_header_and_payload_at_top_level() {
    // Golden 3.3 shape: no top-level `occurred_at` or `org_id`.
    let v = value(&usage());
    let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["header", "payload"]);
    let golden: Value =
        serde_json::from_str(&std::fs::read_to_string("tests/fixtures/usage_v3.json").unwrap())
            .unwrap();
    assert_eq!(v, golden);
}

#[test]
fn usage_record_has_the_frozen_wire_shape() {
    let expected = std::fs::read_to_string("tests/fixtures/usage_v3.json").unwrap();
    let record = usage();
    assert_eq!(serde_json::to_string(&record).unwrap(), expected.trim_end());
    let back: UsageRecord = serde_json::from_str(&expected).unwrap();
    assert_eq!(back, record);
    assert!(serde_json::to_vec(&record).unwrap().len() < MAX_RECORD_BYTES);

    // Uppercase ids and non-canonical timestamps are refused, not normalized.
    let upper = expected.replace(REQ, &REQ.to_uppercase());
    assert!(serde_json::from_str::<UsageRecord>(&upper).is_err());
    let coarse = expected.replace("10:11:12.123456Z", "10:11:12Z");
    assert!(serde_json::from_str::<UsageRecord>(&coarse).is_err());
}

#[test]
fn derived_fields_are_checkable_by_the_consumer() {
    let mut p = usage().payload;
    assert_eq!(p.cost_micro(), Some(1_235));
    assert!(p.admission_cost_matches());
    assert!(p.admission.is_consistent());

    p.admission.cost_micro = 1_234;
    assert!(!p.admission_cost_matches());
    p.admission.billed_attempts = None;
    assert!(
        !p.admission.is_consistent(),
        "a final lists its billed attempts"
    );
    p.admission.billed_attempts = Some(vec![0, 32_768]);
    assert!(
        !p.admission.is_consistent(),
        "an attempt number stays within 32767"
    );
    p.admission.billed_attempts = Some(vec![0, 32_767]);
    assert!(p.admission.is_consistent());
    p.admission.reserved_attempt = Some(40_000);
    assert!(!p.admission.is_consistent());
    p.admission.reserved_attempt = None;
    p.admission.is_final = false;
    p.admission.path = AdmissionPath::Unadmitted;
    assert!(
        !p.admission.is_consistent(),
        "an unadmitted event lists no scopes"
    );
}

#[test]
fn routing_follows_tier_holder_and_the_leases_flag() {
    let mut a = usage().payload.admission;
    assert_eq!(topic_for(&a), Topic::Usage);
    a.tier = Tier::Near;
    assert_eq!(topic_for(&a), Topic::UsagePriority);

    let key_day = a.scopes[1];
    assert_eq!(
        (key_day.kind, key_day.window_id),
        (ScopeKind::KEY, 20_261_205)
    );
    assert_eq!(a.scopes[2].window_id, 202_612);
    assert_eq!(a.scopes[0].window_id, 0);

    let org = u(ORG);
    let cell = |a: &Admission, scope, on| cell_for(&org, "dp1", a, scope, on);
    assert_eq!(cell(&a, &key_day, true), Cell::Home);
    a.holder = Some("dp2:3".into());
    // With leases off a set holder is ignored by release and ledger alike, and counted.
    assert_eq!(cell(&a, &key_day, false), Cell::Home);
    assert!(holder_ignored(&a, false));
    assert_eq!(usage_partition_key(&org, a.holder.as_deref(), false), ORG);
    // With leases on it names the child row and the shard partition.
    let lease = lease_id(&org, "dp1", "dp2:3", ScopeKind::KEY, &u(KEY), 20_261_205).unwrap();
    assert_eq!(cell(&a, &key_day, true), Cell::Lease(lease));
    assert!(!holder_ignored(&a, true));
    assert_eq!(
        usage_partition_key(&org, a.holder.as_deref(), true),
        format!("{ORG}:3")
    );
    assert_eq!(usage_partition_key(&org, Some("dp2"), true), ORG);
    // The event's own dp as holder is the home row; another dp's plain holder is a lease.
    a.holder = Some("dp1".into());
    assert_eq!(cell(&a, &key_day, true), Cell::Home);
    a.holder = Some("dp2".into());
    assert!(matches!(cell(&a, &key_day, true), Cell::Lease(_)));
    // A malformed holder never selects a lease or a shard partition.
    for bad in ["DP2", "dp2:", ":3", "dp2:x", "dp2:1234567", "dp2:01", "a b"] {
        a.holder = Some(bad.into());
        assert_eq!(cell(&a, &key_day, true), Cell::Home, "{bad}");
        assert!(holder_ignored(&a, true), "{bad}");
        assert_eq!(usage_partition_key(&org, Some(bad), true), ORG, "{bad}");
    }
}

#[test]
fn records_conform_to_the_manifest_and_nothing_else_does() {
    let usage_v = value(&usage());
    let tel_v = value(&telemetry());
    manifest::conforms(RecordKind::Usage, &usage_v).unwrap();
    manifest::conforms(RecordKind::Telemetry, &tel_v).unwrap();
    assert!(manifest::conforms(RecordKind::Telemetry, &usage_v).is_err());

    let mutate = |f: &dyn Fn(&mut Value)| {
        let mut v = usage_v.clone();
        f(&mut v);
        manifest::conforms(RecordKind::Usage, &v).unwrap_err()
    };
    // A field outside the manifest, anywhere, is refused.
    // The error names the object, never the sender's field name.
    let err = mutate(&|v| v["payload"]["prompt"] = json!("x"));
    assert!(err.contains("payload") && !err.contains("prompt"), "{err}");
    let err = mutate(&|v| v["payload"]["admission"]["note"] = json!("x"));
    assert!(err.contains("admission") && !err.contains("note"), "{err}");
    // Free text does not fit an identifier field.
    assert!(mutate(&|v| v["payload"]["model_id"] = json!("a model name")).contains("model_id"));
    assert!(
        mutate(&|v| v["payload"]["model_id"] = json!("https://h.example/p?q=1"))
            .contains("model_id")
    );
    assert!(mutate(&|v| v["header"]["partition_key"] = json!("a key")).contains("partition_key"));
    assert!(mutate(&|v| v["payload"]["dp"] = json!("DP1")).contains("dp"));
    assert!(mutate(&|v| v["payload"]["stop_reason"] = json!("because")).contains("stop_reason"));
    // Bounds: 33 scopes, a money value past 2^53 - 1, a bad enum.
    let scope = usage_v["payload"]["admission"]["scopes"][0].clone();
    assert!(
        mutate(&|v| v["payload"]["admission"]["scopes"] = json!(vec![scope.clone(); 33]))
            .contains("scopes")
    );
    assert!(
        mutate(&|v| v["payload"]["gross_nano"] = json!(9_007_199_254_740_992_i64))
            .contains("gross_nano")
    );
    assert!(mutate(&|v| v["payload"]["product"] = json!("chatty")).contains("product"));
    // `unknown` is a provider-reported tier only; a request cannot name it.
    assert!(
        mutate(&|v| v["payload"]["requested_service_tier"] = json!("unknown"))
            .contains("requested_service_tier")
    );
}

#[test]
fn provider_discount_is_optional_and_bounded() {
    let mut v = value(&usage());
    assert_eq!(v["payload"]["provider_discount_bp"], json!(2_500));
    let check = |bp: Value| {
        let mut w = value(&usage());
        w["payload"]["provider_discount_bp"] = bp;
        manifest::conforms(RecordKind::Usage, &w)
    };
    assert!(check(json!(10_000)).is_ok());
    assert!(check(json!(0)).is_ok());
    assert!(check(json!(null)).is_ok());
    for bad in [json!(10_001), json!(-1), json!("2500"), json!(1.5)] {
        let err = check(bad).unwrap_err();
        assert!(err.contains("provider_discount_bp"), "{err}");
    }
    v["payload"]
        .as_object_mut()
        .unwrap()
        .remove("provider_discount_bp");
    let Ok(manifest::Record::Usage(rec)) = manifest::decode(&serde_json::to_vec(&v).unwrap())
    else {
        panic!("record without provider_discount_bp refused");
    };
    assert_eq!(rec.payload.provider_discount_bp, None);
}

#[test]
fn a_record_without_a_requested_tier_decodes_to_none() {
    let mut v = value(&usage());
    v["payload"]
        .as_object_mut()
        .unwrap()
        .remove("requested_service_tier");
    let Ok(manifest::Record::Usage(rec)) = manifest::decode(&serde_json::to_vec(&v).unwrap())
    else {
        panic!("record without requested_service_tier refused");
    };
    assert_eq!(rec.payload.requested_service_tier, None);
    assert_eq!(
        rec.payload.provider_service_tier,
        Some(cloud_platform_events::ProviderServiceTier::Default)
    );
}

#[test]
fn decode_is_strict() {
    let usage_bytes = serde_json::to_vec(&usage()).unwrap();
    assert!(matches!(
        manifest::decode(&usage_bytes),
        Ok(manifest::Record::Usage(_))
    ));
    let sig_bytes = serde_json::to_vec(&signature()).unwrap();
    assert!(matches!(
        manifest::decode(&sig_bytes),
        Ok(manifest::Record::Signature(_))
    ));

    let with = |bytes: &[u8], f: &dyn Fn(&mut Value)| {
        let mut v: Value = serde_json::from_slice(bytes).unwrap();
        f(&mut v);
        manifest::decode(&serde_json::to_vec(&v).unwrap()).unwrap_err()
    };
    // Wrong header version or type, and a record of one kind carrying another's payload.
    assert!(matches!(
        with(&usage_bytes, &|v| v["header"]["schema_version"] = json!(2)),
        manifest::DecodeError::Manifest(_)
    ));
    assert!(matches!(
        with(&usage_bytes, &|v| v["header"]["type"] = json!("telemetry")),
        manifest::DecodeError::Manifest(_)
    ));
    // An unknown type is refused outright.
    assert_eq!(
        with(&usage_bytes, &|v| v["header"]["type"] = json!("other")),
        manifest::DecodeError::Type
    );
    assert_eq!(manifest::decode(b"{"), Err(manifest::DecodeError::Json));
    assert_eq!(
        manifest::decode(&vec![b' '; MAX_RECORD_BYTES + 1]),
        Err(manifest::DecodeError::TooLarge)
    );
}

#[test]
fn a_repeated_object_key_is_refused_at_any_depth() {
    let bc = serde_json::to_string(&signature()).unwrap();
    assert!(manifest::decode(bc.as_bytes()).is_ok());
    // A second "attempt" before the real one, at the payload level and at the top level.
    let dup_payload = bc.replacen("\"payload\":{", "\"payload\":{\"attempt\":999,", 1);
    assert_eq!(
        manifest::decode(dup_payload.as_bytes()),
        Err(manifest::DecodeError::Json)
    );
    let dup_top = bc.replacen('{', "{\"header\":{},", 1);
    assert_eq!(
        manifest::decode(dup_top.as_bytes()),
        Err(manifest::DecodeError::Json)
    );
    let dup_nested = bc.replacen("\"header\":{", "\"header\":{\"type\":\"usage\",", 1);
    assert_eq!(
        manifest::decode(dup_nested.as_bytes()),
        Err(manifest::DecodeError::Json)
    );
}

#[test]
fn schema_and_rust_agree_on_strings() {
    // JSON Schema cannot say padding sits only at the end of a base64 body; the pattern must,
    // and so must the Rust check.
    let mut u = value(&usage());
    u["payload"]["receipt"] = json!({
        "kid": "k1", "alg": "ed25519", "sig": "c2ln", "org_id": ORG, "key_id": KEY,
        "host_id": "h1", "key_epoch": 1,
        "issued_at": "2026-12-05T10:11:12.123456Z", "exp": "2026-12-05T10:16:12.123456Z",
    });
    for bad in ["=", "==", "a=b=", "abc", "ab=c", "abcde===", ""] {
        u["payload"]["receipt"]["sig"] = json!(bad);
        assert!(manifest::conforms(RecordKind::Usage, &u).is_err(), "{bad}");
    }
    for ok in ["c2ln", "b3RoZXI=", "YQ=="] {
        u["payload"]["receipt"]["sig"] = json!(ok);
        manifest::conforms(RecordKind::Usage, &u).unwrap();
    }
}

fn committed_schema_path() -> &'static str {
    "schema/events-v3.schema.json"
}

#[test]
fn committed_schema_matches_the_manifest() {
    let generated = manifest::schema_json();
    if std::env::var_os("UPDATE_SCHEMA").is_some() {
        std::fs::write(committed_schema_path(), &generated).unwrap();
    }
    let committed = std::fs::read_to_string(committed_schema_path()).unwrap();
    assert!(
        committed == generated,
        "schema/events-v3.schema.json is stale: run `UPDATE_SCHEMA=1 cargo test` and commit it"
    );
}

/// Every schema string is a closed set or bounded by a pattern, and every property has a known
/// class. That alone cannot tell a tight pattern from a loose one; the test below does.
fn walk(node: &Value, free_text: &mut Vec<String>) {
    match node {
        Value::Object(m) => {
            if m.get("type") == Some(&json!("string"))
                && !(m.contains_key("enum")
                    || (m.contains_key("pattern") && m.contains_key("maxLength")))
            {
                free_text.push(node.to_string());
            }
            if let Some(Value::Object(props)) = m.get("properties") {
                for (name, p) in props {
                    let class = p.get("x-class").and_then(Value::as_str);
                    let container =
                        p.get("properties").is_some() || p["anyOf"][0].get("properties").is_some();
                    let known = class.is_some_and(|c| Class::ALL.iter().any(|k| k.as_str() == c));
                    if !(known || container) {
                        free_text.push(format!("property {name} has no known class"));
                    }
                }
            }
            m.values().for_each(|v| walk(v, free_text));
        }
        Value::Array(a) => a.iter().for_each(|v| walk(v, free_text)),
        _ => {}
    }
}

#[test]
fn schema_has_no_free_text_field() {
    let mut offenders = Vec::new();
    walk(&manifest::schema(), &mut offenders);
    assert!(offenders.is_empty(), "{offenders:#?}");
    assert!(!Class::ALL.iter().any(|c| c.as_str().contains("text")));

    // Every string field of the records rejects text a customer could put there.
    let mut v = value(&usage());
    let free = [
        "two words",
        "https://h.example/p?q=1",
        "key=value",
        "line\nbreak",
    ];
    let fields = [
        ("header", "partition_key"),
        ("header", "producer_host_id"),
        ("payload", "model_id"),
        ("payload", "provider_id"),
        ("payload", "dp"),
    ];
    for (section, field) in fields {
        for text in free {
            let old = std::mem::replace(&mut v[section][field], json!(text));
            assert!(
                manifest::conforms(RecordKind::Usage, &v).is_err(),
                "{field} accepts {text:?}"
            );
            v[section][field] = old;
        }
    }
    manifest::conforms(RecordKind::Usage, &v).unwrap();
}

#[test]
fn signature_record_has_the_frozen_wire_shape() {
    let expected = std::fs::read_to_string("tests/fixtures/signature_v1.json").unwrap();
    let record = signature();
    assert_eq!(serde_json::to_string(&record).unwrap(), expected.trim_end());
    assert_eq!(
        manifest::decode(expected.trim_end().as_bytes()),
        Ok(manifest::Record::Signature(Box::new(record.clone())))
    );
    assert!(record.header.partition_key.len() <= 80);

    let v = value(&record);
    for (field, bad) in [
        ("text", "two words"),
        ("signature", "has space"),
        ("chat_id", "https://h.example/x"),
        ("alg", "rsa"),
        ("attempt", "1"),
    ] {
        let mut w = v.clone();
        w["payload"][field] = json!(bad);
        assert!(
            manifest::conforms(RecordKind::Signature, &w).is_err(),
            "{field}"
        );
    }
    let mut w = v.clone();
    w["payload"]["attempt"] = json!(32_768);
    assert!(manifest::conforms(RecordKind::Signature, &w).is_err());

    // Limits match the usage_v2 signature: chat_id and address 255, signature 1024.
    for (field, max) in [
        ("chat_id", 255),
        ("signing_address", 255),
        ("signature", 1024),
    ] {
        let mut w = v.clone();
        w["payload"][field] = json!("a".repeat(max));
        manifest::conforms(RecordKind::Signature, &w).unwrap_or_else(|_| panic!("{field} max"));
        w["payload"][field] = json!("a".repeat(max + 1));
        assert!(
            manifest::conforms(RecordKind::Signature, &w).is_err(),
            "{field} over"
        );
    }
    assert!(v["payload"].get("part_start").is_none());
}

#[test]
fn attempts_are_bounded_and_residency_is_optional() {
    for bad in [32_768, 65_536] {
        let mut v = value(&usage());
        v["payload"]["attempt"] = json!(bad);
        assert!(manifest::conforms(RecordKind::Usage, &v).is_err(), "{bad}");
    }
    let mut v = value(&usage());
    v["payload"]["admission"]["reserved_attempt"] = json!(32_768);
    assert!(manifest::conforms(RecordKind::Usage, &v).is_err());
    let mut v = value(&usage());
    v["header"]["residency"] = json!("eu-west");
    manifest::conforms(RecordKind::Usage, &v).unwrap();
    v["header"]["residency"] = json!("EU West");
    assert!(manifest::conforms(RecordKind::Usage, &v).is_err());
    for gone in [
        "event_id",
        "dedupe_id",
        "inference_id",
        "response_id",
        "dedupe_kind",
    ] {
        let mut v = value(&usage());
        v["header"][gone] = json!("x");
        assert!(manifest::conforms(RecordKind::Usage, &v).is_err());
        let mut v = value(&usage());
        v["payload"][gone] = json!("x");
        assert!(manifest::conforms(RecordKind::Usage, &v).is_err());
    }
}

#[test]
fn signature_kind_is_a_closed_enum() {
    let record = signature();
    let bytes = serde_json::to_vec(&record).unwrap();
    for kind in ["provider_tee", "gateway"] {
        let mut v: Value = serde_json::from_slice(&bytes).unwrap();
        v["payload"]["signature_kind"] = json!(kind);
        assert!(
            manifest::decode(&serde_json::to_vec(&v).unwrap()).is_ok(),
            "{kind}"
        );
    }
    for kind in ["model", "", "Gateway"] {
        let mut v: Value = serde_json::from_slice(&bytes).unwrap();
        v["payload"]["signature_kind"] = json!(kind);
        assert!(
            manifest::decode(&serde_json::to_vec(&v).unwrap()).is_err(),
            "{kind}"
        );
    }
}
