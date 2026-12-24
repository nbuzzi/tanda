//! `tan`, after `k_tan.c` and `s_tan.c`.
use super::{bits, reduce, upper, INFINITY, NAN, PI_1_4};

const T: [f64; 13] = [
    bits(0x3FD5555555555563),
    bits(0x3FC111111110FE7A),
    bits(0x3FABA1BA1BB341FE),
    bits(0x3F9664F48406D637),
    bits(0x3F8226E3E96E8493),
    bits(0x3F6D6D22C9560328),
    bits(0x3F57DBC8FEE08315),
    bits(0x3F4344D8F2F26501),
    bits(0x3F3026F71A8D1068),
    bits(0x3F147E88A03792A6),
    bits(0x3F12B80F32F0A7E9),
    bits(0xBEF375CBDB605373),
    bits(0x3EFB2A7074BF7AD4),
];
/// What is missing in PI_1_4
const PI_1_4_LOW: f64 = bits(0x3C81A62633145C07);

/// The tangent of `x + low`, for x between -pi/4 and pi/4, or -1 divided by it when `turned`.
fn near_zero(x: f64, low: f64, turned: bool) -> f64 {
    let negative = x < 0.0;
    let (mut x, mut low) = if negative { (-x, -low) } else { (x, low) };
    // Near pi/4 it is counted from there.
    let big = x >= bits(0x3FE5942800000000);
    if big {
        x = (PI_1_4 - x) + (PI_1_4_LOW - low);
        low = 0.0;
    }
    let z = x * x;
    let w = z * z;
    let r = T[1] + w * (T[3] + w * (T[5] + w * (T[7] + w * (T[9] + w * T[11]))));
    let v = z * (T[2] + w * (T[4] + w * (T[6] + w * (T[8] + w * (T[10] + w * T[12])))));
    let s = z * x;
    let r = low + z * (s * (r + v) + low) + s * T[0];
    let w = x + r;
    let result = if big {
        let one = if turned { -1.0 } else { 1.0 };
        one - 2.0 * (x + (r - w * w / (w + one)))
    } else if turned {
        // -1 / (x + r), with what the division loses
        let w_upper = upper(w);
        let v = r - (w_upper - x);
        let a = -1.0 / w;
        let a_upper = upper(a);
        a_upper + a * (1.0 + a_upper * w_upper + a_upper * v)
    } else {
        w
    };
    if negative {
        -result
    } else {
        result
    }
}

pub fn tan(x: f64) -> f64 {
    let a = x.abs();
    if x.is_nan() || a == INFINITY {
        return NAN;
    }
    // Below 2^-27 the result is x, also for -0.0.
    if a < bits(0x3E40000000000000) {
        return x;
    }
    if a <= PI_1_4 {
        return near_zero(x, 0.0, false);
    }
    let (times, y, low) = reduce(a);
    let r = near_zero(y, low, times & 1 == 1);
    if x.is_sign_negative() {
        -r
    } else {
        r
    }
}
