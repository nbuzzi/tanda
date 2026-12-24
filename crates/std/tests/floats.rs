//! `sin`, `cos`, `tan`, `atan2`, `pow`, `exp` and the logarithms give the bits that they have to, on every system.
use tanda_std::floats::{atan2, cos, exp, ln, log10, log2, pow, sin, tan};

/// Two arguments, of which only `atan2` and `pow` use the second.
fn call(name: &str, a: f64, b: f64) -> f64 {
    match name {
        "sin" => sin(a),
        "cos" => cos(a),
        "tan" => tan(a),
        "ln" => ln(a),
        "log2" => log2(a),
        "log10" => log10(a),
        "exp" => exp(a),
        "atan2" => atan2(a, b),
        "pow" => pow(a, b),
        _ => panic!("{name}"),
    }
}

/// `floats/table.txt` has the exact results, rounded to the nearest Float, and how many Floats above that ours is. `floats/table.py`
/// computes them again.
#[test]
fn chosen_arguments_give_these_bits() {
    let mut count = std::collections::HashMap::new();
    for line in include_str!("floats/table.txt").lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let [name, args @ .., right, off] = words.as_slice() else { panic!("{line}") };
        let number = |i: usize| args.get(i).map_or(0, |w: &&str| u64::from_str_radix(w, 16).unwrap());
        let (right, off): (u64, i64) = (u64::from_str_radix(right, 16).unwrap(), off.parse().unwrap());
        assert!((-1..=1).contains(&off), "{line}");
        // A Float with a larger size has larger bits, also below 0.
        let wanted = if right >> 63 == 0 { right.wrapping_add_signed(off) } else { right.wrapping_sub(off as u64) };
        let (a, b) = (f64::from_bits(number(0)), f64::from_bits(number(1)));
        let ours = call(name, a, b);
        assert_eq!(ours.to_bits(), wanted, "{name} of {a:?} and {b:?} is {ours:?} and not {:?}", f64::from_bits(wanted));
        *count.entry(name.to_string()).or_insert(0) += 1;
    }
    assert!(count.len() == 9 && count.values().all(|n| *n >= 50), "{count:?}");
}

#[test]
fn what_is_not_a_number_has_always_the_same_bits() {
    let strange = [0x7FF8000000000000, 0xFFF8000000000000, 0x7FF0000000000001, 0xFFFFFFFFFFFFFFFF].map(f64::from_bits);
    for x in strange.into_iter().chain([f64::INFINITY, f64::NEG_INFINITY]) {
        assert_eq!([sin(x).to_bits(), cos(x).to_bits(), tan(x).to_bits()], [0x7FF8000000000000; 3]);
    }
    for x in strange.into_iter().chain([-1.0, -5e-324, f64::NEG_INFINITY]) {
        assert_eq!([ln(x).to_bits(), log2(x).to_bits(), log10(x).to_bits()], [0x7FF8000000000000; 3]);
    }
    assert_eq!(strange.map(|x| exp(x).to_bits()), [0x7FF8000000000000; 4]);
    for x in strange {
        for y in [0.0, 1.0, -2.0, f64::INFINITY, x] {
            assert_eq!((atan2(x, y).to_bits(), atan2(y, x).to_bits()), (0x7FF8000000000000, 0x7FF8000000000000));
            let (left, right) = (if y == 0.0 { 1f64 } else { f64::NAN }, if y == 1.0 { 1f64 } else { f64::NAN });
            assert_eq!((pow(x, y).to_bits(), pow(y, x).to_bits()), (left.to_bits(), right.to_bits()));
        }
    }
    assert_eq!(pow(-2.0, 0.5).to_bits(), 0x7FF8000000000000);
}

/// The next of a fixed row of numbers that look random: splitmix64.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E3779B97F4A7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

/// A Float of a common size: the sign and the digits of these bits, and `1 << spread` possible exponents from `lowest` on.
fn common(bits: u64, lowest: i64, spread: u32) -> f64 {
    let exponent = (1023 + lowest) as u64 + (bits >> 52 & ((1 << spread) - 1));
    f64::from_bits(bits & 0x800FFFFFFFFFFFFF | exponent << 52)
}

/// One number for the bits of a million results of each function. Another system, processor or way to compile that gives another one here
/// gives other results to programs. When a function changes on purpose, run `floats/table.py check` before writing the new number.
#[test]
fn a_million_results_have_these_bits() {
    let hash = |arguments: fn(u64, u64, u64) -> (f64, f64), name: &str| {
        let mut state = 1;
        let mut hash = 0xCBF29CE484222325u64;
        for i in 0..1_000_000 {
            let (a, b) = arguments(i, next(&mut state), next(&mut state));
            hash = (hash ^ call(name, a, b).to_bits()).wrapping_mul(0x100000001B3);
        }
        hash
    };
    // Any bits, and then a size that programs use: angles from 2^-10 to 2^22
    let angle = |i, a, _| (if i % 2 == 0 { f64::from_bits(a) } else { common(a, -10, 5) }, 0.0);
    let point = |i, a, b| if i % 2 == 0 { (f64::from_bits(a), f64::from_bits(b)) } else { (common(a, -8, 4), common(b, -8, 4)) };
    let power = |i, a, b| match i % 4 {
        0 => (f64::from_bits(a), common(b, -12, 4)),
        1 => (common(a, -8, 4), (b % 41) as f64 - 20.0),
        _ => (common(a, -8, 4).abs(), common(b, -8, 4)),
    };
    let size = |i, a: u64, _| (if i % 2 == 0 { f64::from_bits(a >> 1) } else { common(a, -8, 4).abs() }, 0.0);
    let exponent = |i, a, _| (if i % 2 == 0 { common(a, -10, 4) } else { common(a, 2, 3) }, 0.0);
    let found = [hash(angle, "sin"), hash(angle, "cos"), hash(point, "atan2"), hash(power, "pow")];
    let wanted = [0xFFD77DF557628319, 0x9DF1F237EE24A8B5, 0x0B89913376ACA120, 0x6EC7D2F5B78904B8];
    assert_eq!(found, wanted, "{found:#018X?}");
    let found = [hash(angle, "tan"), hash(size, "ln"), hash(size, "log2"), hash(size, "log10"), hash(exponent, "exp")];
    let wanted = [0x6F93238D22A57F9A, 0x1D479E09808FAEFB, 0xE5E24F98C255ABFB, 0x64D46E2ADFB529C4, 0xBBE3B1A07EF8AA77];
    assert_eq!(found, wanted, "{found:#018X?}");
}
