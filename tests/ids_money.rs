//! Identity and money: golden vectors (the expected UUIDs were computed independently with
//! Python's `uuid.uuid5`), position order, and rounding.

use std::cmp::Ordering;

use cloud_platform_events::ids::*;
use cloud_platform_events::money::*;
use cloud_platform_events::registry::ScopeKind;
use uuid::Uuid;

fn u(s: &str) -> Uuid {
    Uuid::parse_str(s).unwrap()
}

#[test]
fn identifiers_match_golden_vectors() {
    let req = u("0197a3b2-5c4d-7e8f-9a0b-1c2d3e4f5a6b");
    let org = u("11111111-2222-4333-8444-555555555555");
    let key = u("aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee");
    let lot = u("99999999-8888-4777-8666-555555555555");

    let dedupe = dedupe_id(&req, 2);
    assert_eq!(dedupe, u("7b1f2234-7775-50e7-aff9-f7136e72cd5d"));
    assert_eq!(
        usage_event_id(&org, &dedupe),
        u("4624dd70-f231-55a9-a0cb-18c9432bffde")
    );
    assert_eq!(
        telemetry_event_id(&org, &req, None),
        u("f7da6e0d-0035-51d3-9f98-253502658b6d")
    );
    assert_eq!(
        telemetry_event_id(&org, &req, Some(3)),
        u("f2de4953-f2dd-56d3-a252-3d2766ef64ee")
    );
    assert_eq!(
        signature_event_id(&org, &u("22222222-3333-4444-8555-666666666666"), 2),
        u("bfb232d8-89a9-5bea-9366-05bbde522c05")
    );
    assert_eq!(
        entry_id(&dedupe, 1, Some(&lot), 2),
        u("a70cad83-21cd-5051-a4c6-bd59af33727b")
    );
    assert_eq!(
        entry_id(&dedupe, 1, None, 2),
        u("83ba1178-74bb-5dcf-813c-a36736de3138")
    );
    assert_eq!(
        lease_id(&org, "dp1", "dp2:3", ScopeKind::KEY, &key, 20261205),
        Some(u("a1134ce1-97d7-5ebf-9123-5ee7e9ff4c5c"))
    );

    let model = model_scope_id("deepseek-ai/DeepSeek-V3.1");
    assert_eq!(model, u("ef83c643-d28a-5e30-acf2-5f801aeb8c56"));
    assert_eq!(
        balance_change_event_id(&org, "dp1", ScopeKind::MODEL, &model, 202612, 42),
        u("ec16165a-6266-50ba-8c51-4f06425cfa54")
    );
    assert_eq!(
        tag_scope_id("env.team-a", "prod:eu").unwrap(),
        u("86b3bf6b-7094-5577-81a1-b25a3d09dedf")
    );
    assert_eq!(
        key_model_scope_id(&key, "org/m:1"),
        u("058d6d71-5627-51a0-80c7-ec25917f3926")
    );
    assert_eq!(
        composite_scope_id("workspace_model", &org, "org/m:1").unwrap(),
        u("b9bdc18d-ef17-5967-a922-4d53d6ce877e")
    );
}

#[test]
fn lease_ids_do_not_collide() {
    let org = u("11111111-2222-4333-8444-555555555555");
    let other = u("22222222-2222-4333-8444-555555555555");
    // A model scope id is the same for every org, so the org must separate the leases.
    let model = model_scope_id("deepseek-ai/DeepSeek-V3.1");
    let lease = |o, dp, holder| lease_id(o, dp, holder, ScopeKind::MODEL, &model, 202612);
    assert_eq!(
        lease(&org, "dp1", "dp2:3"),
        Some(u("598ee4ef-e5b5-5a7a-98f0-9d8bfdc4012c"))
    );
    assert_eq!(
        lease(&other, "dp1", "dp2:3"),
        Some(u("53a80c14-640c-5382-a81d-0239d36eba65"))
    );
    // The name is joined with `|`, so a field containing one has no lease id.
    assert_eq!(lease(&org, "a|b", "c"), None);
    assert_eq!(lease(&org, "a", "b|c"), None);
    // Nor has a holder that is not a dp or a dp with a canonical shard.
    for bad in ["DP2", "dp2:", ":3", "dp2:x", "dp2:1234567", "dp2:03", "a b"] {
        assert_eq!(lease(&org, "dp1", bad), None, "{bad}");
    }
}

#[test]
fn scope_names_that_could_collide_are_refused() {
    let id = Uuid::nil();
    assert_eq!(tag_scope_id("Env", "x"), Err(ScopeIdError::TagKey));
    assert_eq!(tag_scope_id("a=b", "x"), Err(ScopeIdError::TagKey));
    assert_eq!(
        tag_scope_id(&"a".repeat(65), "x"),
        Err(ScopeIdError::TagKey)
    );
    // "model" + entity + model id could equal the model scope of a model id shaped like one.
    for bad in ["model", "tag", "key_model", "", "Has-Dash", "w2"] {
        assert_eq!(
            composite_scope_id(bad, &id, "m"),
            Err(ScopeIdError::KindName),
            "{bad}"
        );
    }
}

/// Reference order: pad both to the same width with leading zeros, compare as text.
fn reference(a: &str, b: &str) -> Ordering {
    let w = a.len().max(b.len());
    format!("{a:0>w$}").cmp(&format!("{b:0>w$}"))
}

#[test]
fn positions_order_by_length_then_bytes() {
    assert_eq!(pos_cmp("9", "10"), Ordering::Less);
    assert_eq!(pos_cmp("", "0"), Ordering::Less);
    assert_eq!(pos_cmp("123", "123"), Ordering::Equal);
    assert_eq!(pos_cmp("124", "123"), Ordering::Greater);

    // Deterministic pseudo-random positions of 1 to 128 digits, no leading zero.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    let mut pos = |len: usize| -> String {
        (0..len)
            .map(|i| {
                let d = next() % 10;
                char::from(b'0' + if i == 0 && d == 0 { 1 } else { d } as u8)
            })
            .collect()
    };
    for len_a in (1..=128usize).step_by(7) {
        for len_b in [len_a, len_a.saturating_sub(1).max(1), len_a + 1] {
            let (a, b) = (pos(len_a), pos(len_b));
            assert_eq!(pos_cmp(&a, &b), reference(&a, &b), "{a} vs {b}");
            assert_eq!(pos_cmp(&b, &a), pos_cmp(&a, &b).reverse());
        }
    }
}

#[test]
fn money_rounds_as_specified() {
    // Costs round up, capacity rounds down toward negative infinity.
    assert_eq!(nano_to_micro_ceil(1), 1);
    assert_eq!(nano_to_micro_ceil(1000), 1);
    assert_eq!(nano_to_micro_ceil(1001), 2);
    assert_eq!(nano_to_micro_ceil(-1), 0);
    assert_eq!(nano_to_micro_floor(1999), 1);
    assert_eq!(nano_to_micro_floor(-1), -1);
    assert_eq!(nano_to_micro_floor(-1000), -1);
    assert_eq!(nano_to_micro_floor(i64::MIN), i64::MIN.div_euclid(1000));

    // $0.0125 per 1M tokens is 12,500,000 nano per 1M: 1 token costs 12.5 nano, rounded up.
    assert_eq!(line_gross_nano(1, 12_500_000), Some(13));
    assert_eq!(line_gross_nano(2, 12_500_000), Some(25));
    assert_eq!(line_gross_nano(0, 12_500_000), Some(0));
    assert_eq!(line_gross_nano(u64::MAX, i64::MAX), None);
    assert_eq!(line_gross_nano(10, -1), None);
    assert_eq!(gross_nano(&[1, 2, 3]), Some(6));
    assert_eq!(gross_nano(&[i64::MAX, 1]), None);
    assert_eq!(gross_nano(&[1, -1]), None);

    assert_eq!(discount_nano(999, 1), Some(0));
    assert_eq!(discount_nano(10_000, 1), Some(1));
    assert_eq!(discount_nano(i64::MAX, 10_000), Some(i64::MAX));
    assert_eq!(discount_nano(1, 10_001), None);
    assert_eq!(charged_nano(12_345, 2_500), Some(12_345 - 3_086));

    // cost_micro * 1000 >= charged_nano for every gross and discount (invariant M1).
    for gross in [0, 1, 999, 1000, 1001, 123_456_789, MAX_JSON_INT] {
        for bp in [0, 1, 2_500, 9_999, 10_000] {
            let cost = cost_micro(gross).unwrap();
            assert!(cost as i128 * 1000 >= charged_nano(gross, bp).unwrap() as i128);
        }
    }
    assert_eq!(cost_micro(-1), None);

    assert!(is_json_safe(MAX_JSON_INT) && is_json_safe(-MAX_JSON_INT));
    assert!(!is_json_safe(MAX_JSON_INT + 1));
}
