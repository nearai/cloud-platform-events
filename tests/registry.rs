//! Registries: numeric codes, scope kinds and window ids.

use cloud_platform_events::registry::*;
use jiff::Timestamp;

#[test]
fn window_ranges_classify_and_are_derived_in_utc() {
    let cases = [
        (0, WindowKind::Lifetime),
        (100_001, WindowKind::Month),
        (202_612, WindowKind::Month),
        (999_912, WindowKind::Month),
        (10_000_101, WindowKind::Day),
        (20_261_205, WindowKind::Day),
        (99_991_231, WindowKind::Day),
        (120_261_207, WindowKind::Week),
        (220_261_205, WindowKind::Cycle),
        (2_026_120_514, WindowKind::Hour),
        (i32::MAX, WindowKind::Hour),
    ];
    for (id, kind) in cases {
        assert_eq!(WindowKind::of(id), Some(kind), "{id}");
    }
    for gap in [
        -1,
        1,
        100_000,
        1_000_000,
        10_000_100,
        100_000_000 - 1,
        300_000_000,
        999_999_999,
    ] {
        assert_eq!(WindowKind::of(gap), None, "{gap}");
    }

    // One UTC second before and after a month boundary.
    let before: Timestamp = "2026-12-31T23:59:59Z".parse().unwrap();
    let after: Timestamp = "2027-01-01T00:00:00Z".parse().unwrap();
    assert_eq!(WindowKind::Day.window_id_at(before), Some(20_261_231));
    assert_eq!(WindowKind::Month.window_id_at(before), Some(202_612));
    assert_eq!(WindowKind::Day.window_id_at(after), Some(20_270_101));
    assert_eq!(WindowKind::Month.window_id_at(after), Some(202_701));
    assert_eq!(WindowKind::Lifetime.window_id_at(after), Some(0));
    assert_eq!(WindowKind::Hour.window_id_at(after), None);

    assert_eq!(window_kinds(ScopeKind::ORG), &[WindowKind::Lifetime]);
    assert_eq!(
        window_kinds(ScopeKind::KEY),
        &[WindowKind::Day, WindowKind::Month]
    );
    assert!(window_kinds(ScopeKind::MODEL).is_empty());
}

#[test]
fn numeric_registries_keep_their_stored_codes() {
    for code in 1..=11 {
        assert_eq!(ReasonCode::from_code(code).unwrap().code(), code);
    }
    assert_eq!(ReasonCode::from_code(0), None);
    assert_eq!(ReasonCode::CostMismatch.code(), 11);
    assert_eq!(ReasonCode::WrittenOff.code(), 10);

    for code in 1..=6 {
        assert_eq!(SrcKind::from_code(code).unwrap().code(), code);
    }
    assert_eq!(SrcKind::from_code(7), None);
    let moving: Vec<_> = (1..=6)
        .filter(|c| SrcKind::from_code(*c).unwrap().moves_applied())
        .collect();
    assert_eq!(moving, [1, 2, 3]);

    assert_eq!(
        (
            Tier::Unmetered.code(),
            Tier::Headroom.code(),
            Tier::Near.code()
        ),
        (0, 1, 2)
    );
    let names: Vec<_> = (0..=8).map(|k| ScopeKind(k).name()).collect();
    assert_eq!(
        names,
        [
            Some("org"),
            Some("key"),
            Some("workspace"),
            Some("project"),
            Some("model"),
            Some("tag"),
            Some("payer"),
            Some("key_model"),
            None
        ]
    );
}

#[test]
fn reason_codes_stay_fixed() {
    assert_eq!(ReasonCode::CostMismatch.code(), 11);
    assert_eq!(ReasonCode::LegacyBooked.code(), 12);
    assert_eq!(ReasonCode::from_code(12), Some(ReasonCode::LegacyBooked));
    assert_eq!(ReasonCode::from_code(13), None);
}
