//! `sin`, `cos`, `tan`, `atan2`, `pow`, `exp` and the logarithms of this crate from outside of the tests.
//!
//! Without arguments: how long one call takes, next to the same function of the system.
//! With `bits`: reads lines such as `pow 4000000000000000 3FE0000000000000` and answers each with the bits of the result. That is how
//! `tests/floats/table.py` asks.
use std::hint::black_box;
use std::io::{BufWriter, Read, Write};
use std::time::Instant;
use tanda_std::floats::{atan2, cos, exp, ln, log10, log2, pow, sin, tan};

type Function = fn(f64, f64) -> f64;

const ALL: [(&str, Function, Function); 9] = [
    ("sin", |x, _| sin(x), |x, _| x.sin()),
    ("cos", |x, _| cos(x), |x, _| x.cos()),
    ("tan", |x, _| tan(x), |x, _| x.tan()),
    ("ln", |x, _| ln(x), |x, _| x.ln()),
    ("log2", |x, _| log2(x), |x, _| x.log2()),
    ("log10", |x, _| log10(x), |x, _| x.log10()),
    ("exp", |x, _| exp(x), |x, _| x.exp()),
    ("atan2", atan2, f64::atan2),
    ("pow", pow, f64::powf),
];

fn main() {
    if std::env::args().nth(1).as_deref() == Some("bits") {
        answer();
    } else {
        measure();
    }
}

fn answer() {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    let mut out = BufWriter::new(std::io::stdout().lock());
    for line in text.lines() {
        let mut words = line.split(' ');
        let name = words.next().unwrap();
        let mut number = || words.next().map_or(0.0, |w| f64::from_bits(u64::from_str_radix(w, 16).unwrap()));
        let (a, b) = (number(), number());
        let (_, function, _) = ALL.iter().find(|(n, ..)| *n == name).unwrap();
        writeln!(out, "{:016X}", function(a, b).to_bits()).unwrap();
    }
}

fn measure() {
    // From, to, and the same for the second argument
    let ranges: [(&str, [f64; 4]); 14] = [
        ("sin", [-0.7, 0.7, 0.0, 0.0]),
        ("sin", [-100.0, 100.0, 0.0, 0.0]),
        ("sin", [1e9, 1e12, 0.0, 0.0]),
        ("cos", [-0.7, 0.7, 0.0, 0.0]),
        ("cos", [-100.0, 100.0, 0.0, 0.0]),
        ("cos", [1e9, 1e12, 0.0, 0.0]),
        ("tan", [-0.7, 0.7, 0.0, 0.0]),
        ("tan", [-100.0, 100.0, 0.0, 0.0]),
        ("ln", [0.0, 100.0, 0.0, 0.0]),
        ("log2", [0.0, 100.0, 0.0, 0.0]),
        ("log10", [0.0, 100.0, 0.0, 0.0]),
        ("exp", [-20.0, 20.0, 0.0, 0.0]),
        ("atan2", [-100.0, 100.0, -100.0, 100.0]),
        ("pow", [0.0, 100.0, -20.0, 20.0]),
    ];
    println!("{:<8}{:<44}{:>10}{:>10}", "", "arguments", "ours", "system");
    for (name, [a, b, c, d]) in ranges {
        let mut state = 1u64;
        let mut next = |from: f64, to: f64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            from + (to - from) * ((state >> 11) as f64 / (1u64 << 53) as f64)
        };
        let inputs: Vec<(f64, f64)> = (0..10_000).map(|_| (next(a, b), next(c, d))).collect();
        let (_, ours, system) = ALL.iter().find(|(n, ..)| *n == name).unwrap();
        let time = |function: Function| {
            let function = black_box(function);
            let best = (0..50).map(|_| {
                let start = Instant::now();
                black_box(inputs.iter().fold(0.0, |sum, (a, b)| sum + function(*a, *b)));
                start.elapsed().as_secs_f64() * 1e9 / inputs.len() as f64
            });
            best.fold(f64::MAX, f64::min)
        };
        let second = if c == d { String::new() } else { format!(", {c} to {d}") };
        println!("{name:<8}{:<44}{:>7.1} ns{:>7.1} ns", format!("{a} to {b}{second}"), time(*ours), time(*system));
    }
}
