//! `sin`, `cos`, `tan`, `atan2`, `pow`, `exp` and logarithms with the same bits on every system.
//!
//! The functions of Rust with these names call the C library of the system, and the last digit of what that gives differs between Linux,
//! Windows and macOS. Here is only what IEEE 754 defines to the last bit: `+ - * /`, comparisons, a whole number as Float and back, and the
//! bits of a Float, which `abs`, `is_nan` and `is_sign_negative` read too. No multiply-add in one step, no other order of operations, nothing
//! that depends on the processor. Code in another language that does the same steps gives the same bits, and `tests/floats.rs` has a hash
//! over a million results of each function to compare them.
//!
//! The error is below 1 unit in the last place (ulp); `tests/floats/table.py` measures it. Special values are those of C99, annex F. A result
//! that is not a number is always `NAN`, whatever the arguments were, because processors disagree about its sign.
//!
//! The formulas and their constants are those of fdlibm, in the form that FreeBSD keeps:
//!
//! - `sin` and `cos`: `k_sin.c`, `k_cos.c`, and `e_rem_pio2.c` for arguments up to about 1.6 million. Above that the same digits of 2/pi as in
//!   `k_rem_pio2.c`, multiplied as whole numbers.
//! - `atan2`: the polynomial of `s_atan.c`. What comes before it is different: `e_atan2.c` rounds y/x first and may be wrong by more than 1
//!   ulp, so here the part that the division loses is kept.
//! - `pow`: `e_pow.c`, without its square root for the power 0.5, and with a shorter `LOG_E_UPPER` and a more careful last sum, because
//!   the original is wrong by hundreds of ulp for some bases near 1.
//! - `tan` (`floats/tangent.rs`): `k_tan.c`.
//! - `ln`, `log2`, `log10` and `exp` (`floats/logs.rs`): the two halves of `pow`.
//!
//! Their notices:
//!
//! ```text
//! ====================================================
//! Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//!
//! Developed at SunPro, a Sun Microsystems, Inc. business.
//! Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice
//! is preserved.
//! ====================================================
//! Copyright (C) 2004 by Sun Microsystems, Inc. All rights reserved.
//!
//! Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice
//! is preserved.
//! ====================================================
//! ```

mod logs;
mod tangent;
pub use logs::{exp, ln, log10, log2};
pub use tangent::tan;

/// Constants are written as bits, so that nothing depends on how a compiler reads decimals.
const fn bits(b: u64) -> f64 {
    f64::from_bits(b)
}

pub(crate) const NAN: f64 = bits(0x7FF8000000000000);
const INFINITY: f64 = bits(0x7FF0000000000000);
const PI: f64 = bits(0x400921FB54442D18);
const PI_3_4: f64 = bits(0x4002D97C7F3321D2);
const PI_1_4: f64 = bits(0x3FE921FB54442D18);
/// pi/2 is HALF_PI + HALF_PI_LOW.
const HALF_PI: f64 = bits(0x3FF921FB54442D18);
const HALF_PI_LOW: f64 = bits(0x3C91A62633145C07);

/// The exponent as it is stored: 1023 for 1.0, 0 for 0.0 and subnormal numbers, 2047 for infinity.
fn exponent(x: f64) -> i64 {
    ((x.to_bits() >> 52) & 0x7FF) as i64
}

/// 2 to the power n, for n from -1022 to 1023.
fn two_to(n: i64) -> f64 {
    bits(((n + 1023) as u64) << 52)
}

/// The upper 21 of the 53 digits. The product of two such numbers is exact.
fn upper(x: f64) -> f64 {
    bits(x.to_bits() & 0xFFFFFFFF00000000)
}

/// What rounding took away from `product`, which is `a * b`: Dekker's way, with halves of 26 digits.
fn product_low(a: f64, b: f64, product: f64) -> f64 {
    const SPLIT: f64 = 134217729.0; // 2^27 + 1
    let t = SPLIT * a;
    let a1 = t - (t - a);
    let a2 = a - a1;
    let t = SPLIT * b;
    let b1 = t - (t - b);
    let b2 = b - b1;
    ((a1 * b1 - product) + a1 * b2 + a2 * b1) + a2 * b2
}

// ---- sin and cos

const S1: f64 = bits(0xBFC5555555555549);
const S2: f64 = bits(0x3F8111111110F8A6);
const S3: f64 = bits(0xBF2A01A019C161D5);
const S4: f64 = bits(0x3EC71DE357B1FE7D);
const S5: f64 = bits(0xBE5AE5E68A2B9CEB);
const S6: f64 = bits(0x3DE5D93A5ACFD57C);

const C1: f64 = bits(0x3FA555555555554C);
const C2: f64 = bits(0xBF56C16C16C15177);
const C3: f64 = bits(0x3EFA01A019CB1590);
const C4: f64 = bits(0xBE927E4F809C52AD);
const C5: f64 = bits(0x3E21EE9EBDB4B1C4);
const C6: f64 = bits(0xBDA8FAE9BE8838D4);

/// The sine of `x + low`, for x between -pi/4 and pi/4.
fn sin_near_zero(x: f64, low: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let r = S2 + z * (S3 + z * S4) + z * w * (S5 + z * S6);
    let v = z * x;
    x - ((z * (0.5 * low - v * r) - low) - v * S1)
}

/// The cosine of `x + low`, for x between -pi/4 and pi/4.
fn cos_near_zero(x: f64, low: f64) -> f64 {
    let z = x * x;
    let w = z * z;
    let r = z * (C1 + z * (C2 + z * C3)) + w * w * (C4 + z * (C5 + z * C6));
    let half = 0.5 * z;
    let w = 1.0 - half;
    w + (((1.0 - w) - half) + (z * r - x * low))
}

/// The digits of 2/pi after the point, 24 bits in each number, as many as the largest Float needs.
const TWO_OVER_PI: [i64; 50] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163, 0xABDEBB, 0xC561B7, 0x246E3A, 0x424DD2,
    0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129, 0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41, 0x3991D6, 0x398353,
    0x39F49C, 0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF, 0x27CB09, 0xB74F46, 0x3F669E,
    0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292, 0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B,
];

/// pi/2 in three parts of 33 bits, and what is left after each. A part times a whole number below 2^20 is exact.
const PART_1: f64 = bits(0x3FF921FB54400000);
const REST_1: f64 = bits(0x3DD0B4611A626331);
const PART_2: f64 = bits(0x3DD0B4611A600000);
const REST_2: f64 = bits(0x3BA3198A2E037073);
const PART_3: f64 = bits(0x3BA3198A2E000000);
const REST_3: f64 = bits(0x397B839A252049C1);

/// Takes away the nearest multiple of pi/2, for a positive x that is finite: how many times it was taken away (only the last two bits
/// count), and what is left, between -pi/4 and pi/4, as the sum of two numbers.
fn reduce(x: f64) -> (i64, f64, f64) {
    const TWO_BY_PI: f64 = bits(0x3FE45F306DC9C883);
    const TO_WHOLE: f64 = 6755399441055744.0; // 1.5 * 2^52: adding it rounds to a whole number
    const LIMIT: f64 = bits(0x413921FB00000000); // a little less than 2^20 * pi/2
    if x >= LIMIT {
        return reduce_large(x);
    }
    let times = (x * TWO_BY_PI + TO_WHOLE) - TO_WHOLE;
    let mut r = x - times * PART_1;
    let mut w = times * REST_1;
    let mut high = r - w;
    // When nearly nothing is left, the digits that are left come from further back in pi.
    if exponent(x) - exponent(high) > 16 {
        let t = r;
        w = times * PART_2;
        r = t - w;
        w = times * REST_2 - ((t - r) - w);
        high = r - w;
        if exponent(x) - exponent(high) > 49 {
            let t = r;
            w = times * PART_3;
            r = t - w;
            w = times * REST_3 - ((t - r) - w);
            high = r - w;
        }
    }
    (times as i64, high, (r - high) - w)
}

/// The way of Payne and Hanek. x is m * 2^e with a whole m. Of the product of m and 2/pi, the digits of 2/pi whose part is a multiple of 4
/// change nothing and are left out, and so are those too small to matter. What is left fits in a few numbers of 24 bits.
fn reduce_large(x: f64) -> (i64, f64, f64) {
    const LOW_24: i64 = 0xFFFFFF;
    let m = (x.to_bits() & 0xFFFFFFFFFFFFF | 0x10000000000000) as i64;
    // Not negative, because x is large: 24 * skip + shift is e + 48.
    let e = exponent(x) - 1075 + 48;
    let (skip, shift) = (e / 24, e % 24);

    // m * 2^shift, the lowest part first
    let mut parts = [(m & LOW_24) << shift, (m >> 24 & LOW_24) << shift, (m >> 48) << shift, 0];
    for i in 0..3 {
        parts[i + 1] += parts[i] >> 24;
        parts[i] &= LOW_24;
    }

    // The product: digits[0] is its whole part, digits[i] counts 2^(-24 * i). No sum is larger than 2^50.
    let mut digits = [0i64; 8];
    for i in 0..8 {
        for k in 0..4 {
            let at = skip - 3 + i + k;
            if at >= 0 {
                digits[i as usize] += parts[k as usize] * TWO_OVER_PI[at as usize];
            }
        }
    }
    for i in (1..8).rev() {
        digits[i - 1] += digits[i] >> 24;
        digits[i] &= LOW_24;
    }

    // From a half on, the next whole number is nearer.
    let mut times = digits[0] & 3;
    let up = digits[1] >= 0x800000;
    if up {
        times += 1;
        let mut borrow = 0;
        for i in (1..8).rev() {
            let digit = -digits[i] - borrow;
            borrow = (digit < 0) as i64;
            digits[i] = digit + (borrow << 24);
        }
    }

    // The first 73 digits or more, as the sum of two numbers. No Float is so near to a multiple of pi/2 that more than 2 are 0.
    let mut first = 1;
    while first < 4 && digits[first] == 0 {
        first += 1;
    }
    let place = -24 * (first as i64 + 1);
    let a = ((digits[first] << 24) + digits[first + 1]) as f64 * two_to(place);
    let b = ((digits[first + 2] << 24) + digits[first + 3]) as f64 * two_to(place - 48);
    let high = a + b;
    let low = b - (high - a);

    // times pi/2
    let p = high * HALF_PI;
    let t = product_low(high, HALF_PI, p) + (high * HALF_PI_LOW + low * HALF_PI);
    let y = p + t;
    let y_low = t - (y - p);
    if up {
        (times, -y, -y_low)
    } else {
        (times, y, y_low)
    }
}

pub fn sin(x: f64) -> f64 {
    let a = x.abs();
    if x.is_nan() || a == INFINITY {
        return NAN;
    }
    // Below 2^-27 the result is x, also for -0.0.
    if a < bits(0x3E40000000000000) {
        return x;
    }
    if a <= PI_1_4 {
        return sin_near_zero(x, 0.0);
    }
    let (times, y, low) = reduce(a);
    let r = match times & 3 {
        0 => sin_near_zero(y, low),
        1 => cos_near_zero(y, low),
        2 => -sin_near_zero(y, low),
        _ => -cos_near_zero(y, low),
    };
    if x.is_sign_negative() {
        -r
    } else {
        r
    }
}

pub fn cos(x: f64) -> f64 {
    let a = x.abs();
    if x.is_nan() || a == INFINITY {
        return NAN;
    }
    if a <= PI_1_4 {
        return cos_near_zero(a, 0.0);
    }
    let (times, y, low) = reduce(a);
    match times & 3 {
        0 => cos_near_zero(y, low),
        1 => -sin_near_zero(y, low),
        2 => -cos_near_zero(y, low),
        _ => sin_near_zero(y, low),
    }
}

// ---- atan2

const A: [f64; 11] = [
    bits(0x3FD555555555550D),
    bits(0xBFC999999998EBC4),
    bits(0x3FC24924920083FF),
    bits(0xBFBC71C6FE231671),
    bits(0x3FB745CDC54C206E),
    bits(0xBFB3B0F2AF749A6D),
    bits(0x3FB10D66A0D03D51),
    bits(0xBFADDE2D52DEFD9A),
    bits(0x3FA97B4B24760DEB),
    bits(0xBFA2B4442C6A6C2F),
    bits(0x3F90AD3AE322DA11),
];

/// Where the angle is counted from, as the sum of two numbers: 0, pi/2 (backwards), pi/2 and pi (backwards), and there forward or back by
/// the angles whose tangents are 0, 1/2 and 1.
const BASE: [[[f64; 2]; 3]; 4] = [
    [[0.0, 0.0], [bits(0x3FDDAC670561BB4F), bits(0x3C7A2B7F222F65E2)], [bits(0x3FE921FB54442D18), bits(0x3C81A62633145C07)]],
    [[HALF_PI, HALF_PI_LOW], [bits(0x3FF1B6E192EBBE44), bits(0x3C9B1B466A88828E)], [bits(0x3FE921FB54442D18), bits(0x3C81A62633145C07)]],
    [[HALF_PI, HALF_PI_LOW], [bits(0x4000468A8ACE4DF6), bits(0x3C80620BF7406AFF)], [bits(0x4002D97C7F3321D2), bits(0x3C9A79394C9E8A0A)]],
    [
        [bits(0x400921FB54442D18), bits(0x3CA1A62633145C07)],
        [bits(0x40056C6E7397F5AE), bits(0x3CA660B64ECE6F4B)],
        [bits(0x4002D97C7F3321D2), bits(0x3C9A79394C9E8A0A)],
    ],
];

/// The angle of the point (x, y), from -pi to pi.
pub fn atan2(y: f64, x: f64) -> f64 {
    if x.is_nan() || y.is_nan() {
        return NAN;
    }
    let angle = angle(y.abs(), x.abs(), x.is_sign_negative());
    if y.is_sign_negative() {
        -angle
    } else {
        angle
    }
}

/// `atan2(y, x)`, or `atan2(y, -x)` when it is on the left, for y and x that are not negative.
fn angle(y: f64, x: f64, left: bool) -> f64 {
    if y == 0.0 || (x == INFINITY && y != INFINITY) {
        return if left { PI } else { 0.0 };
    }
    if x == 0.0 || (y == INFINITY && x != INFINITY) {
        return HALF_PI;
    }
    if x == INFINITY {
        return if left { PI_3_4 } else { PI_1_4 };
    }
    let steep = y > x;
    let (mut big, mut small) = if steep { (y, x) } else { (x, y) };
    if exponent(big) - exponent(small) > 60 {
        // The quotient is its own angle here, or too small to change the others.
        return if steep {
            HALF_PI
        } else if left {
            PI
        } else {
            small / big
        };
    }
    // Far from the ends, so that no product below leaves the range. This is exact.
    if exponent(big) > 1523 {
        big *= two_to(-600);
        small *= two_to(-600);
    } else if exponent(big) < 523 {
        big *= two_to(600);
        small *= two_to(600);
    }

    // The angle is that of the near tangent c, and the one with the tangent (small - c * big) / (big + c * small). The upper part is
    // exact, and the lower one is the sum of two numbers.
    let near = if small < 0.4375 * big {
        0
    } else if small < 0.6875 * big {
        1
    } else {
        2
    };
    let c = 0.5 * near as f64;
    let over = small - c * big;
    let under = big + c * small;
    let under_low = c * small - (under - big);
    let t = over / under;
    let product = t * under;
    let rest = (over - product) - product_low(t, under, product);

    // t - t * (s1 + s2) is the angle of t.
    let z = t * t;
    let w = z * z;
    let s1 = z * (A[0] + w * (A[2] + w * (A[4] + w * (A[6] + w * (A[8] + w * A[10])))));
    let s2 = w * (A[1] + w * (A[3] + w * (A[5] + w * (A[7] + w * A[9]))));
    let low = (rest - t * under_low) / (under * (1.0 + z)) - t * (s1 + s2);

    let back = steep != left;
    let [from, from_low] = BASE[2 * left as usize + back as usize][near];
    let (t, low) = if back { (-t, -low) } else { (t, low) };
    let high = from + t;
    high + (((from - high) + t) + (from_low + low))
}

// ---- pow

/// The logarithm of 1.5 with base 2, as the sum of two numbers.
const LOG_1_5: f64 = bits(0x3FE2B80340000000);
const LOG_1_5_LOW: f64 = bits(0x3E4CFDEB43CFD006);

/// For (3/2) * (log(x) - 2 * s - 2/3 * s^3)
const L1: f64 = bits(0x3FE3333333333303);
const L2: f64 = bits(0x3FDB6DB6DB6FABFF);
const L3: f64 = bits(0x3FD55555518F264D);
const L4: f64 = bits(0x3FD17460A91D4101);
const L5: f64 = bits(0x3FCD864A93C9DB65);
const L6: f64 = bits(0x3FCA7E284A454EEF);

const P1: f64 = bits(0x3FC555555555553E);
const P2: f64 = bits(0xBF66C16C16BEBD93);
const P3: f64 = bits(0x3F11566AAF25DE2C);
const P4: f64 = bits(0xBEBBBD41C5D26BF1);
const P5: f64 = bits(0x3E66376972BEA4D0);

/// The natural logarithm of 2, and as the sum of a short number and the rest
const LN_2: f64 = bits(0x3FE62E42FEFA39EF);
const LN_2_UPPER: f64 = bits(0x3FE62E4300000000);
const LN_2_LOW: f64 = bits(0xBE205C610CA86C39);

/// 2 / (3 * LN_2)
const CP: f64 = bits(0x3FEEC709DC3A03FD);
const CP_UPPER: f64 = bits(0x3FEEC709E0000000);
const CP_LOW: f64 = bits(0xBE3E2FE0145B01F5);

/// 1 / LN_2. The upper part has 20 digits, so that its product with 33 others is exact. In `e_pow.c` it has 24, and there the error is
/// more than 500 ulp for some bases about 2^-23 away from 1 with a power above 2^31.
const LOG_E: f64 = bits(0x3FF71547652B82FE);
const LOG_E_UPPER: f64 = bits(0x3FF7154600000000);
const LOG_E_LOW: f64 = bits(0x3EB652B82FE1777D);

/// How far 1024 is above the logarithm of the first number that is rounded to infinity
const TO_INFINITY: f64 = bits(0x3C971547652B82FE);

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Broken,
    Odd,
    Even,
}

/// Whether a positive number is whole, and then whether it is odd.
fn kind(y: f64) -> Kind {
    let e = exponent(y) - 1023;
    if e < 0 {
        return Kind::Broken;
    }
    if e > 52 {
        return Kind::Even;
    }
    let m = y.to_bits() & 0xFFFFFFFFFFFFF | 0x10000000000000;
    let (whole, shift) = (m >> (52 - e), 52 - e);
    if whole << shift != m {
        Kind::Broken
    } else if whole & 1 == 1 {
        Kind::Odd
    } else {
        Kind::Even
    }
}

/// x to the power y.
pub fn pow(x: f64, y: f64) -> f64 {
    // These two hold for NaN as the other one too.
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return NAN;
    }
    let (a, b) = (x.abs(), y.abs());
    if b == INFINITY {
        return if a == 1.0 {
            1.0
        } else if (a > 1.0) == (y > 0.0) {
            INFINITY
        } else {
            0.0
        };
    }
    // Here the result is one operation, and that rounds correctly.
    if y == 1.0 {
        return x;
    }
    if y == -1.0 {
        return 1.0 / x;
    }
    if y == 2.0 {
        return x * x;
    }

    let mut sign = 1.0;
    if x.is_sign_negative() {
        match kind(b) {
            Kind::Odd => sign = -1.0,
            Kind::Even => {}
            // A root of a negative number is none, but 0 and infinity have one.
            Kind::Broken if a == 0.0 || a == INFINITY => {}
            Kind::Broken => return NAN,
        }
    }
    if a == 0.0 || a == INFINITY {
        return sign * if (a == 0.0) == (y < 0.0) { INFINITY } else { 0.0 };
    }
    if a == 1.0 {
        return sign;
    }
    let too_large = sign * INFINITY;
    let too_small = sign * 0.0;

    // The logarithm of a with base 2, as the sum of `log` with 21 digits and `log_low`
    let (log, log_low);
    if b > bits(0x41E00000FFFFFFFF) {
        // Above about 2^31, and only what is very near to 1 stays in the range.
        if a < bits(0x3FEFFFFF00000000) {
            return if y < 0.0 { too_large } else { too_small };
        }
        if a >= bits(0x3FF0000100000000) {
            return if y > 0.0 { too_large } else { too_small };
        }
        if b > bits(0x43F00000FFFFFFFF) {
            return if (a > 1.0) == (y > 0.0) { too_large } else { too_small };
        }
        // t is at most 2^-20: log(1 + t) is t - t^2/2 + t^3/3 - t^4/4.
        let t = a - 1.0;
        let w = (t * t) * (0.5 - t * (bits(0x3FD5555555555555) - t * 0.25));
        let u = LOG_E_UPPER * t;
        let v = t * LOG_E_LOW - w * LOG_E;
        log = upper(u + v);
        log_low = v - (log - u);
    } else {
        (log, log_low) = log_2(a);
    }

    // y * log(a), as p + p_low
    let y_upper = upper(y);
    let p_low = (y - y_upper) * log + y * log_low;
    let p = y_upper * log;
    two_to_sum(p, p_low, sign)
}

/// The logarithm with base 2 of a positive number, as the sum of one with 21 digits and the rest.
fn log_2(a: f64) -> (f64, f64) {
    // a is m * 2^n, and m is near to c, which is 1 or 1.5.
    let mut m = a;
    let mut n = 0;
    if exponent(m) == 0 {
        m *= two_to(53);
        n = -53;
    }
    n += exponent(m) - 1023;
    m = bits(m.to_bits() & 0xFFFFFFFFFFFFF | 0x3FF0000000000000);
    let (mut c, mut log_c, mut log_c_low) = (1.0, 0.0, 0.0);
    if m >= bits(0x3FFBB67A00000000) {
        // sqrt(3)
        n += 1;
        m *= 0.5;
    } else if m >= bits(0x3FF3988F00000000) {
        // sqrt(3/2)
        (c, log_c, log_c_low) = (1.5, LOG_1_5, LOG_1_5_LOW);
    }

    // s = (m - c) / (m + c), as the sum of two numbers
    let u = m - c;
    let v = 1.0 / (m + c);
    let s = u * v;
    let s_upper = upper(s);
    let sum_upper = upper(m + c);
    let sum_low = m - (sum_upper - c);
    let s_low = v * ((u - s_upper * sum_upper) - s_upper * sum_low);
    // The logarithm of m/c is s * (2 + 2/3 * s^2 + ...).
    let s2 = s * s;
    let mut r = s2 * s2 * (L1 + s2 * (L2 + s2 * (L3 + s2 * (L4 + s2 * (L5 + s2 * L6)))));
    r += s_low * (s_upper + s);
    let s2 = s_upper * s_upper;
    let t = upper(3.0 + s2 + r);
    let t_low = r - ((t - 3.0) - s2);
    let u = s_upper * t;
    let v = s_low * t + t_low * s;
    let p = upper(u + v);
    let p_low = v - (p - u);
    let z = CP_UPPER * p;
    let z_low = CP_LOW * p + p_low * CP + log_c_low;
    let n = n as f64;
    let log = upper(((z + z_low) + log_c) + n);
    (log, z_low - (((log - n) - log_c) - z))
}

/// 2 to the power `p + p_low`, times a sign. `p_low` is much smaller than `p`.
fn two_to_sum(mut p: f64, p_low: f64, sign: f64) -> f64 {
    let z = p_low + p;
    if z > 1024.0 || (z == 1024.0 && p_low + TO_INFINITY > z - p) {
        return sign * INFINITY;
    }
    if z < -1075.0 || (z == -1075.0 && p_low <= z - p) {
        return sign * 0.0;
    }

    // 2 to the power n + p + p_low, with a whole n and the rest between -1/2 and 1/2
    let mut n = 0;
    if z.abs() > 0.5 {
        n = if z < 0.0 { (z - 0.5) as i64 } else { (z + 0.5) as i64 };
        p -= n as f64;
    }
    let t = upper(p_low + p);
    let u = t * LN_2_UPPER;
    let v = (p_low - (t - p)) * LN_2 + t * LN_2_LOW;
    let z = u + v;
    let w = v - (z - u);
    let t = z * z;
    let t = z - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    let r = (z * t) / (t - 2.0) - (w + z * w);
    // 1 + z - r, with what the first sum loses: `e_pow.c` has 1 - (r - z), which adds a quarter of an ulp to the error.
    let sum = 1.0 + z;
    let z = sign * (sum + (((1.0 - sum) + z) - r));
    // In two steps at the ends of the range. The first one is exact.
    if n > 1000 {
        z * two_to(n - 1000) * two_to(1000)
    } else if n < -1000 {
        z * two_to(n + 1000) * two_to(-1000)
    } else {
        z * two_to(n)
    }
}
