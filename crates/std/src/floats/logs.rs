//! `ln`, `log2`, `log10` and `exp`, from the two halves of `pow`: the logarithm with base 2 as the sum of two numbers, and 2 to the power of
//! such a sum. So they are more exact than `e_log.c`, `e_log2.c`, `e_log10.c` and `e_exp.c`, and have no polynomials of their own. The
//! logarithm of a power of 2 or 10 is a whole number.
use super::{bits, log_2, two_to_sum, upper, INFINITY, LN_2, LN_2_LOW, LN_2_UPPER, LOG_E_LOW, LOG_E_UPPER, NAN};

/// The logarithm of 2 with base 10, and as the sum of a short number and the rest
const LG_2: f64 = bits(0x3FD34413509F79FF);
const LG_2_UPPER: f64 = bits(0x3FD3441300000000);
const LG_2_LOW: f64 = bits(0x3E7427DE7FBCC47C);

/// The logarithm where the formula does not hold, or None.
fn special(x: f64) -> Option<f64> {
    if x == 0.0 {
        Some(-INFINITY)
    } else if x.is_nan() || x < 0.0 {
        Some(NAN)
    } else if x == INFINITY {
        Some(INFINITY)
    } else if x == 1.0 {
        Some(0.0)
    } else {
        None
    }
}

/// The logarithm with base 2 times a factor that is given whole, as its upper part and as the rest. The first product is exact.
fn scaled(x: f64, factor: f64, factor_upper: f64, factor_low: f64) -> f64 {
    let (log, log_low) = log_2(x);
    log * factor_upper + (log_low * factor + log * factor_low)
}

/// The natural logarithm.
pub fn ln(x: f64) -> f64 {
    special(x).unwrap_or_else(|| scaled(x, LN_2, LN_2_UPPER, LN_2_LOW))
}

pub fn log10(x: f64) -> f64 {
    special(x).unwrap_or_else(|| scaled(x, LG_2, LG_2_UPPER, LG_2_LOW))
}

pub fn log2(x: f64) -> f64 {
    special(x).unwrap_or_else(|| {
        let (log, log_low) = log_2(x);
        log + log_low
    })
}

/// e to the power x, as 2 to the power x * log2(e).
pub fn exp(x: f64) -> f64 {
    if x.is_nan() {
        return NAN;
    }
    // Far beyond both ends, and infinity. Nothing below can leave the range.
    if x.abs() > 1000.0 {
        return if x > 0.0 { INFINITY } else { 0.0 };
    }
    let x_upper = upper(x);
    two_to_sum(x_upper * LOG_E_UPPER, (x - x_upper) * LOG_E_UPPER + x * LOG_E_LOW, 1.0)
}
