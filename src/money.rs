//! Units and rounding of the v3 schema. Exact integer arithmetic only; intermediates are 128-bit.
//!
//! The canonical unit is nano-USD (`i64`). Admission works in micro-USD. Costs round up and
//! remaining capacity rounds down toward negative infinity. Prices are nano-USD per 1,000,000
//! units of a meter.

/// Largest integer a JSON number may carry on the wire (2^53 - 1). Every money value in an
/// event satisfies `|v| <= MAX_JSON_INT`, except the decimal-string fields of `balance_change`.
pub const MAX_JSON_INT: i64 = (1 << 53) - 1;

/// Largest `discount_bp`: 10,000 basis points is 100 %.
pub const MAX_DISCOUNT_BP: u16 = 10_000;

const NANO_PER_MICRO: i128 = 1_000;
const UNITS_PER_PRICE: i128 = 1_000_000;

/// Whether `v` is an integer an event may carry as a JSON number.
pub fn is_json_safe(v: i64) -> bool {
    (-MAX_JSON_INT..=MAX_JSON_INT).contains(&v)
}

fn ceil_div(n: i128, d: i128) -> i128 {
    -((-n).div_euclid(d))
}

/// `ceil(nano / 1000)`: how a cost or estimate becomes micro-USD.
pub fn nano_to_micro_ceil(nano: i64) -> i64 {
    // The quotient is smaller than the input in magnitude, so it fits.
    ceil_div(i128::from(nano), NANO_PER_MICRO) as i64
}

/// `floor(nano / 1000)` toward negative infinity (`-1` nano is `-1` micro): how remaining
/// capacity becomes micro-USD. Never use SQL `/` or Rust `/` for this.
pub fn nano_to_micro_floor(nano: i64) -> i64 {
    i128::from(nano).div_euclid(NANO_PER_MICRO) as i64
}

/// `ceil(qty * price_per_m_nano / 1,000,000)` for one meter line. `None` for a negative price
/// or a result that does not fit `i64`.
pub fn line_gross_nano(qty: u64, price_per_m_nano: i64) -> Option<i64> {
    if price_per_m_nano < 0 {
        return None;
    }
    // u64::MAX * i64::MAX < 2^127, so the product cannot overflow i128.
    let product = i128::from(qty) * i128::from(price_per_m_nano);
    i64::try_from(ceil_div(product, UNITS_PER_PRICE)).ok()
}

/// Sum of the meter lines, `None` on overflow or a negative line.
pub fn gross_nano(lines: &[i64]) -> Option<i64> {
    lines.iter().try_fold(
        0i64,
        |acc, &l| {
            if l < 0 {
                None
            } else {
                acc.checked_add(l)
            }
        },
    )
}

/// `floor(gross * discount_bp / 10,000)`. `None` for a negative gross or `discount_bp` above
/// [`MAX_DISCOUNT_BP`].
pub fn discount_nano(gross_nano: i64, discount_bp: u16) -> Option<i64> {
    if gross_nano < 0 || discount_bp > MAX_DISCOUNT_BP {
        return None;
    }
    let d = i128::from(gross_nano) * i128::from(discount_bp) / i128::from(MAX_DISCOUNT_BP);
    i64::try_from(d).ok()
}

/// `gross - discount`, the amount to charge. Same bounds as [`discount_nano`].
pub fn charged_nano(gross_nano: i64, discount_bp: u16) -> Option<i64> {
    Some(gross_nano - discount_nano(gross_nano, discount_bp)?)
}

/// Admission cost of an event: `ceil(gross_nano / 1000)`, before discount, so that
/// `cost_micro * 1000 >= charged_nano`. The release role and the ledger both call this one
/// function. `None` for a negative gross.
pub fn cost_micro(gross_nano: i64) -> Option<u64> {
    (gross_nano >= 0).then(|| nano_to_micro_ceil(gross_nano) as u64)
}
