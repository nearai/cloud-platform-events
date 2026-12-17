//! v3 records: wire shape, derived checks, routing functions, balance-change signing bytes,
//! and the manifest and committed JSON Schema.

use cloud_platform_events::balance_change::*;
use cloud_platform_events::ids::*;
use cloud_platform_events::manifest::{self, Class, RecordKind};
use cloud_platform_events::money::MAX_JSON_INT;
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
    UsageRecord::new(
        header(EventType::Usage),
        UsagePayload {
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
    )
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

fn balance_change() -> BalanceChangeRecord {
    let scope = u("ef83c643-d28a-5e30-acf2-5f801aeb8c56");
    let payload = BalanceChangePayload {
        dp: "dp1".into(),
        scope_kind: ScopeKind::MODEL,
        scope_id: scope.into(),
        window_id: 202612,
        ver: 42,
        risk_class: 1,
        verdict: 0,
        stop_reason: None,
        tier: 1,
        epoch: 3,
        // Beyond 2^53: exact only as a string.
        remaining_nano: DecimalI64(9_007_199_254_740_993),
        applied_micro: DecimalI64(125),
        parked_micro: DecimalI64(0),
        x_nano: DecimalI64(5_000_000_000),
        threshold_nano: DecimalI64(-1),
        cfg: true,
        deleted: false,
        sig: Some(BalanceChangeSig {
            kid: "k1".into(),
            alg: SigAlg::Ed25519,
            sig: "c2ln".into(),
        }),
    };
    let mut h = header(EventType::BalanceChange);
    h.env = Env::Prod;
    h.producer.service = Service::CpService;
    BalanceChangeRecord { header: h, payload }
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
fn balance_change_signs_sorted_bytes_that_survive_added_fields() {
    let record = balance_change();
    let canonical = String::from_utf8(record.canonical_bytes()).unwrap();
    let expected = std::fs::read_to_string("tests/fixtures/balance_change_canonical.json").unwrap();
    assert_eq!(canonical, expected.trim_end());
    assert!(!canonical.contains("\"sig\""));
    assert!(canonical.contains("\"remaining_nano\":\"9007199254740993\""));
    // Absent optionals are omitted, not null: a field added later cannot change old bytes.
    assert!(!canonical.contains("null"));

    // The bytes derive from the JSON as received (a field this version does not know still
    // counts; decode refuses such a record, so consumers upgrade before producers), and a null spelling of an absent field signs the same.
    let mut future = value(&record);
    future["payload"]["epoch_note"] = json!(7);
    assert_ne!(
        canonical_bytes_of(&future).unwrap(),
        record.canonical_bytes()
    );
    future["payload"]["epoch_note"] = Value::Null;
    assert_eq!(
        canonical_bytes_of(&future).unwrap(),
        record.canonical_bytes()
    );
    assert!(canonical_bytes_of(&json!([1])).is_none());

    // Changing the signature does not change the signed bytes; changing a field does.
    let mut other = record.clone();
    other.payload.sig.as_mut().unwrap().sig = "b3RoZXI=".into();
    assert_eq!(other.canonical_bytes(), record.canonical_bytes());
    other.payload.ver += 1;
    assert_ne!(other.canonical_bytes(), record.canonical_bytes());

    // The signed record round trips with its sig.
    let back: BalanceChangeRecord = serde_json::from_value(value(&record)).unwrap();
    assert_eq!(back, record);

    // Money strings must be canonical decimals.
    for bad in ["+5", "007", "-0", "1e3", "5 ", "9223372036854775808"] {
        let mut v = value(&record);
        v["payload"]["x_nano"] = json!(bad);
        assert!(
            serde_json::from_value::<BalanceChangeRecord>(v).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn records_conform_to_the_manifest_and_nothing_else_does() {
    let usage_v = value(&usage());
    let tel_v = value(&telemetry());
    let bc_v = value(&balance_change());
    manifest::conforms(RecordKind::Usage, &usage_v).unwrap();
    manifest::conforms(RecordKind::Telemetry, &tel_v).unwrap();
    manifest::conforms(RecordKind::BalanceChange, &bc_v).unwrap();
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
    let bc = balance_change();
    let bc_bytes = serde_json::to_vec(&bc).unwrap();
    assert!(matches!(
        manifest::decode(&usage_bytes),
        Ok(manifest::Record::Usage(_))
    ));
    assert_eq!(
        manifest::decode(&bc_bytes),
        Ok(manifest::Record::BalanceChange(Box::new(bc.clone())))
    );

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
    // A balance change must be signed.
    assert!(matches!(
        with(&bc_bytes, &|v| {
            v["payload"].as_object_mut().unwrap().remove("sig");
        }),
        manifest::DecodeError::Manifest(_)
    ));
    assert_eq!(manifest::decode(b"{"), Err(manifest::DecodeError::Json));
    assert_eq!(
        manifest::decode(&vec![b' '; MAX_RECORD_BYTES + 1]),
        Err(manifest::DecodeError::TooLarge)
    );
}

#[test]
fn a_repeated_object_key_is_refused_at_any_depth() {
    let bc = serde_json::to_string(&balance_change()).unwrap();
    assert!(manifest::decode(bc.as_bytes()).is_ok());
    // A second "ver" before the real one, at the payload level and at the top level.
    let dup_payload = bc.replacen("\"payload\":{", "\"payload\":{\"ver\":999,", 1);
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
    // JSON Schema cannot say "-0" is not a canonical decimal or that padding sits only at the
    // end of a base64 body; the patterns must, and so must the Rust check.
    let mut bc = value(&balance_change());
    for bad in ["-0", "-", ""] {
        bc["payload"]["x_nano"] = json!(bad);
        assert!(
            manifest::conforms(RecordKind::BalanceChange, &bc).is_err(),
            "{bad}"
        );
    }
    bc["payload"]["x_nano"] = json!("0");
    for bad in ["=", "==", "a=b=", "abc", "ab=c", "abcde===", ""] {
        bc["payload"]["sig"]["sig"] = json!(bad);
        assert!(
            manifest::conforms(RecordKind::BalanceChange, &bc).is_err(),
            "{bad}"
        );
    }
    for ok in ["c2ln", "b3RoZXI=", "YQ=="] {
        bc["payload"]["sig"]["sig"] = json!(ok);
        manifest::conforms(RecordKind::BalanceChange, &bc).unwrap();
    }
    let schema = manifest::schema_json();
    assert!(schema.contains("^(0|-?[1-9][0-9]*)$"));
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

const EVENT: &str = "0197a3b2-5c4d-7e8f-9a0b-1c2d3e4f5a70";

fn bi_request() -> BiRequest {
    BiRequest {
        event_type: EventType::BiRequest,
        schema_version: EventType::BiRequest.schema_version(),
        event_id: u(EVENT).into(),
        occurred_at: ts("2026-12-05T10:11:12.123456Z"),
        org_id: u(ORG).into(),
        env: Env::Staging,
        producer: FlatProducer {
            service: Service::Gateway,
            build: "0123456789abcdef0123456789abcdef01234567".into(),
        },
        request_id: u(REQ).into(),
        attempt: Some(1),
        dp: "dp1".into(),
        api_key_id: Some(u(KEY).into()),
        workspace_id: None,
        product: Some(Product::Chat),
        model_id: Some("deepseek-ai/DeepSeek-V3.1".into()),
        admit_status: AdmitStatus::NotReached,
        http_status: 200,
        error_type: ErrorType::Auth,
        tier: None,
        ttft_ms: Some(180),
        duration_ms: Some(2_400),
        queue_ms: None,
        meters: Some(vec![MeterLine {
            meter: Meter::InputTokens,
            qty: 1200,
            unit: MeterUnit::Token,
        }]),
        cache: CacheState::Miss,
    }
}

fn booked_row() -> BookedUsageRow {
    BookedUsageRow {
        occurred_at: ts("2026-12-05T10:11:12.123456Z"),
        org_id: u(ORG).into(),
        request_id: u(REQ).into(),
        attempt: 2,
        booked_at: ts("2026-12-05T10:11:13.000001Z"),
        workspace_id: None,
        api_key_id: Some(u(KEY).into()),
        product: Product::Chat,
        model_id: "deepseek-ai/DeepSeek-V3.1".into(),
        provider_id: Some("prov-1".into()),
        outcome: Outcome::Completed,
        billing_basis: BillingBasis::Actual,
        status: UsageStatus::Ok,
        meters: vec![MeterLine {
            meter: Meter::OutputTokens,
            qty: 350,
            unit: MeterUnit::Token,
        }],
        catalog_version: 7,
        gross_nano: 1_234_567,
        charged_nano: 1_000_000,
        credit_split: vec![
            CreditShare {
                source: 1,
                nano: 400_000,
            },
            CreditShare {
                source: 2,
                nano: 600_000,
            },
        ],
        org_seq: 42,
    }
}

#[test]
fn usage_record_repeats_the_header_keys_at_the_top_level() {
    let record = usage();
    assert!(record.keys_match());
    let bytes = serde_json::to_vec(&record).unwrap();
    assert!(bytes.starts_with(br#"{"occurred_at":"2026-12-05T10:11:12.123456Z","org_id":""#));
    assert_eq!(
        manifest::decode(&bytes),
        Ok(manifest::Record::Usage(Box::new(record)))
    );

    let with = |f: &dyn Fn(&mut Value)| {
        let mut v: Value = serde_json::from_slice(&bytes).unwrap();
        f(&mut v);
        manifest::decode(&serde_json::to_vec(&v).unwrap()).unwrap_err()
    };
    // A top-level value that differs from the header's is refused with its own error.
    assert_eq!(
        with(&|v| v["org_id"] = json!(Uuid::nil().to_string())),
        manifest::DecodeError::KeyMismatch
    );
    assert_eq!(
        with(&|v| v["occurred_at"] = json!("2026-12-05T10:11:12.123457Z")),
        manifest::DecodeError::KeyMismatch
    );
    let mut skewed = usage();
    skewed.org_id = Some(Uuid::nil().into());
    assert!(!skewed.keys_match());
    assert!(manifest::conforms(RecordKind::Usage, &value(&skewed)).is_err());

    // A record written before 3.4.0 (no top-level keys) is accepted; a null key is not.
    let old = std::fs::read_to_string("tests/fixtures/usage_v3_without_keys.json").unwrap();
    let mut expect = usage();
    expect.occurred_at = None;
    expect.org_id = None;
    assert_eq!(
        manifest::decode(old.trim_end().as_bytes()),
        Ok(manifest::Record::Usage(Box::new(expect.clone())))
    );
    assert_eq!(serde_json::to_string(&expect).unwrap(), old.trim_end());
    for key in ["org_id", "occurred_at"] {
        assert!(matches!(
            with(&|v| v[key] = Value::Null),
            manifest::DecodeError::Manifest(_)
        ));
    }
    // The schema lists neither key as required.
    let schema = manifest::schema();
    let required = &schema["$defs"]["usage_record"]["required"];
    assert_eq!(required, &json!(["header", "payload"]));
    // A mistyped key and an unknown extra key are refused.
    assert!(matches!(
        with(&|v| v["occurred_at"] = json!("2026-12-05")),
        manifest::DecodeError::Manifest(_)
    ));
    assert!(matches!(
        with(&|v| v["extra"] = json!(1)),
        manifest::DecodeError::Manifest(_)
    ));
    // Other kinds keep header and payload only.
    let mut t = value(&telemetry());
    t["org_id"] = json!(ORG);
    assert!(manifest::conforms(RecordKind::Telemetry, &t).is_err());
}

#[test]
fn bi_request_has_the_frozen_flat_wire_shape() {
    let expected = std::fs::read_to_string("tests/fixtures/bi_request_v1.json").unwrap();
    let record = bi_request();
    assert_eq!(serde_json::to_string(&record).unwrap(), expected.trim_end());
    assert_eq!(
        manifest::decode(expected.trim_end().as_bytes()),
        Ok(manifest::Record::BiRequest(Box::new(record.clone())))
    );
    assert_eq!(EventType::BiRequest.as_str(), "bi_request");

    // The fields are the head plus the telemetry payload's, and the wire order is that order.
    let v = value(&record);
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    let all: Vec<&str> = manifest::BI_HEAD
        .iter()
        .chain(manifest::TELEMETRY)
        .map(|f| f.name)
        .collect();
    let mut sorted = all.clone();
    keys.sort_unstable();
    sorted.sort_unstable();
    assert_eq!(keys, sorted);
    let text = serde_json::to_string(&record).unwrap();
    let at = |k: &str| text.find(&format!("\"{k}\":")).unwrap();
    assert!(all.windows(2).all(|w| at(w[0]) < at(w[1])));
    assert_eq!(
        RecordKind::BiRequest.payload().len(),
        manifest::TELEMETRY.len()
    );

    // Only the nil org is allowed to be unauthenticated; any other uuid still decodes.
    let mut w = v.clone();
    w["org_id"] = json!(Uuid::nil().to_string());
    manifest::conforms(RecordKind::BiRequest, &w).unwrap();
}

#[test]
fn bi_request_refuses_nesting_unknown_fields_and_free_text() {
    let bytes = serde_json::to_vec(&bi_request()).unwrap();
    let with = |f: &dyn Fn(&mut Value)| {
        let mut v: Value = serde_json::from_slice(&bytes).unwrap();
        f(&mut v);
        manifest::decode(&serde_json::to_vec(&v).unwrap()).unwrap_err()
    };
    // header/payload keys are unknown fields of a flat record.
    assert!(matches!(
        with(&|v| {
            v["header"] = json!({});
            v["payload"] = json!({});
        }),
        manifest::DecodeError::Manifest(_)
    ));
    assert!(matches!(
        with(&|v| v["payload"] = json!({})),
        manifest::DecodeError::Manifest(_)
    ));
    // An unknown field is refused, by the manifest and by the typed record.
    assert!(matches!(
        with(&|v| v["note"] = json!("x")),
        manifest::DecodeError::Manifest(_)
    ));
    let mut v: Value = serde_json::from_slice(&bytes).unwrap();
    v["header"] = json!({});
    assert!(serde_json::from_value::<BiRequest>(v).is_err());
    // A fully nested record of this type is not accepted either.
    let mut nested = value(&telemetry());
    nested["header"]["type"] = json!("bi_request");
    assert!(manifest::decode(&serde_json::to_vec(&nested).unwrap()).is_err());
    // Wrong type or version, a missing field, and text in a string field.
    assert!(matches!(
        with(&|v| v["event_type"] = json!("telemetry")),
        manifest::DecodeError::Type | manifest::DecodeError::Manifest(_)
    ));
    assert!(matches!(
        with(&|v| v["schema_version"] = json!(2)),
        manifest::DecodeError::Manifest(_)
    ));
    assert!(matches!(
        with(&|v| {
            v.as_object_mut().unwrap().remove("occurred_at");
        }),
        manifest::DecodeError::Manifest(_)
    ));
    for field in ["model_id", "dp"] {
        assert!(matches!(
            with(&|v| v[field] = json!("two words")),
            manifest::DecodeError::Manifest(_)
        ));
    }
}

#[test]
fn booked_usage_row_has_the_frozen_shape() {
    let expected = std::fs::read_to_string("tests/fixtures/booked_usage_row.json").unwrap();
    let row = booked_row();
    assert_eq!(serde_json::to_string(&row).unwrap(), expected.trim_end());
    let back: BookedUsageRow = serde_json::from_str(&expected).unwrap();
    assert_eq!(back, row);

    // Every serialized field is in the manifest, and the other way round.
    let v = value(&row);
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    let mut fields: Vec<&str> = manifest::BOOKED_USAGE_ROW.iter().map(|f| f.name).collect();
    keys.sort_unstable();
    fields.sort_unstable();
    assert_eq!(keys, fields);

    // An unknown field is refused by the typed row.
    let mut w = v.clone();
    w["note"] = json!("x");
    assert!(serde_json::from_value::<BookedUsageRow>(w).is_err());
    // It is not a wire event: no event type decodes it.
    assert!(manifest::decode(expected.trim_end().as_bytes()).is_err());
}

#[test]
fn committed_lake_schema_matches_the_manifest() {
    let path = "schema/lake-rows.schema.json";
    let generated = manifest::lake_schema_json();
    if std::env::var_os("UPDATE_SCHEMA").is_some() {
        std::fs::write(path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(path).unwrap();
    assert!(
        committed == generated,
        "schema/lake-rows.schema.json is stale: run `UPDATE_SCHEMA=1 cargo test` and commit it"
    );
    // The lake row is not a wire record: the wire schema does not mention it.
    assert!(!manifest::schema_json().contains("booked_usage_row"));
    let mut offenders = Vec::new();
    walk(&manifest::lake_schema(), &mut offenders);
    assert!(offenders.is_empty(), "{offenders:#?}");
}

#[test]
fn booked_usage_row_validate_enforces_the_split() {
    booked_row().validate().unwrap();
    let bad = |f: &dyn Fn(&mut BookedUsageRow)| {
        let mut r = booked_row();
        f(&mut r);
        r.validate().unwrap_err()
    };
    assert_eq!(
        bad(&|r| r.credit_split[0].nano = 1),
        RowError::SplitMismatch
    );
    assert_eq!(
        bad(&|r| r.credit_split[1].source = 1),
        RowError::DuplicateSource
    );
    assert_eq!(
        bad(&|r| {
            r.credit_split[0].nano = -1;
            r.credit_split[1].nano = 1_000_001;
        }),
        RowError::NegativeShare
    );
    assert_eq!(
        bad(&|r| r.gross_nano = 999_999),
        RowError::ChargedAboveGross
    );
    // A row with no split is valid only when nothing was charged.
    let mut free = booked_row();
    free.credit_split.clear();
    assert_eq!(free.validate(), Err(RowError::SplitMismatch));
    free.charged_nano = 0;
    free.validate().unwrap();
}

#[test]
fn booked_usage_row_validate_enforces_every_schema_bound() {
    let bad = |f: &dyn Fn(&mut BookedUsageRow)| {
        let mut r = booked_row();
        f(&mut r);
        r.validate()
    };
    let out = Err(RowError::OutOfBounds);
    assert_eq!(bad(&|r| r.attempt = MAX_ATTEMPT + 1), out);
    assert_eq!(bad(&|r| r.credit_split[0].source = -1), out);
    assert_eq!(bad(&|r| r.meters = vec![r.meters[0]; MAX_METERS + 1]), out);
    assert_eq!(
        bad(&|r| {
            r.credit_split = (0..=MAX_CREDIT_SHARES as i16)
                .map(|source| CreditShare { source, nano: 0 })
                .collect();
            r.charged_nano = 0;
        }),
        out
    );
    let over = MAX_JSON_INT + 1;
    assert_eq!(bad(&|r| r.gross_nano = over), out);
    assert_eq!(bad(&|r| r.org_seq = over), out);
    assert_eq!(bad(&|r| r.catalog_version = over), out);
    assert_eq!(bad(&|r| r.meters[0].qty = over as u64), out);
    assert_eq!(bad(&|r| r.model_id = "two words".into()), out);
    assert_eq!(bad(&|r| r.model_id = "a".repeat(129)), out);
    assert_eq!(bad(&|r| r.provider_id = Some(String::new())), out);
    // The largest legal values pass, and a passing row matches the schema.
    let mut max = booked_row();
    max.attempt = MAX_ATTEMPT;
    max.gross_nano = MAX_JSON_INT;
    max.charged_nano = MAX_JSON_INT;
    max.credit_split = vec![CreditShare {
        source: i16::MAX,
        nano: MAX_JSON_INT,
    }];
    max.org_seq = MAX_JSON_INT;
    max.validate().unwrap();
    manifest::conforms_lake_row(&value(&booked_row())).unwrap();
}

#[test]
fn usage_keys_refuse_null_in_direct_deserialization() {
    let full = serde_json::to_string(&usage()).unwrap();
    let old = std::fs::read_to_string("tests/fixtures/usage_v3_without_keys.json").unwrap();
    let present: UsageRecord = serde_json::from_str(&full).unwrap();
    assert_eq!(present.org_id, Some(u(ORG).into()));
    assert_eq!(present.occurred_at, Some(ts("2026-12-05T10:11:12.123456Z")));
    let absent: UsageRecord = serde_json::from_str(&old).unwrap();
    assert_eq!((absent.occurred_at, absent.org_id), (None, None));
    for key in ["org_id", "occurred_at"] {
        let mut v: Value = serde_json::from_str(&full).unwrap();
        v[key] = Value::Null;
        assert!(serde_json::from_value::<UsageRecord>(v).is_err(), "{key}");
    }
}
