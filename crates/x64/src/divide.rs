//! Division by a number that is known, without the instruction for it, which takes as long as twenty others.
//!
//! The way is from "Division by Invariant Integers using Multiplication" by Granlund and Montgomery: n / d is the upper half of n * m,
//! shifted, for an m that is 2^(64 + shift) / d and a little more.

/// How to divide by a number without its sign. For a negative one the quotient changes its sign after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Divide {
    /// It is 2 to this.
    Shift(u8),
    /// The upper half of `n * by`, `+ n` when `add`, shifted by so much, and 1 more when n is negative
    Multiply { by: i64, add: bool, shift: u8 },
}

/// `n / 0` stands in a program that writes it, behind a branch that never goes there, so any answer is good.
pub fn by_constant(d: i64) -> Divide {
    if d == 0 {
        return Divide::Shift(0);
    }
    let d = d.unsigned_abs();
    if d.is_power_of_two() {
        return Divide::Shift(d.trailing_zeros() as u8);
    }
    // The smallest shift for which the error stays below 1 for every n: 2^(64 + shift) / d is rounded up, which adds less than 1, and
    // that times 2^63 has to be at most 2^(64 + shift) / d.
    let d = u128::from(d);
    for shift in 0..63 {
        let whole = 1u128 << (64 + shift);
        let m = whole / d + 1;
        let error = m * d - whole;
        if error <= 1 << (shift + 1) {
            debug_assert!(m < 1 << 64);
            // As a number with sign, m may be 2^64 too small. Then n has to be added once more.
            return Divide::Multiply { by: m as u64 as i64, add: m >= 1 << 63, shift: shift as u8 };
        }
    }
    unreachable!("a shift of 62 is enough for every number")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn divide(n: i64, d: i64) -> i64 {
        let q = match by_constant(d) {
            Divide::Shift(k) => {
                let more = if k == 0 { 0 } else { ((n >> 63) as u64 >> (64 - k)) as i64 };
                n.wrapping_add(more) >> k
            }
            Divide::Multiply { by, add, shift } => {
                let mut high = ((i128::from(n) * i128::from(by)) >> 64) as i64;
                if add {
                    high = high.wrapping_add(n);
                }
                (high >> shift) + i64::from(n < 0)
            }
        };
        if d < 0 {
            q.wrapping_neg()
        } else {
            q
        }
    }

    #[test]
    fn it_is_what_the_processor_says() {
        let mut numbers: Vec<i64> = (-70..=70).collect();
        for k in 6..64 {
            for more in -3..=3 {
                numbers.push((1i64 << k).wrapping_add(more));
                numbers.push((1i64 << k).wrapping_neg().wrapping_add(more));
            }
        }
        numbers.extend([2_147_483_647, 1_000_003, 10_000_000_000, i64::MAX / 3, i64::MAX / 7, 0x5555_5555_5555_5555]);
        let mut seed = 1u64;
        for _ in 0..300 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            numbers.push((seed >> (seed & 63)) as i64);
        }
        for &d in numbers.iter().filter(|d| **d != 0) {
            // Around the multiples of d is where a mistake shows.
            let near = [d, d.wrapping_mul(3), i64::MAX / d * d, i64::MIN.checked_div(d).unwrap_or(0).wrapping_mul(d)];
            let near = near.into_iter().flat_map(|n| [n.wrapping_sub(1), n, n.wrapping_add(1)]);
            for n in numbers.iter().copied().chain(near) {
                if (n, d) != (i64::MIN, -1) {
                    assert_eq!(divide(n, d), n / d, "{n} / {d}");
                }
            }
        }
    }
}
