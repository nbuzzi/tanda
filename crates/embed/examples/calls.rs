//! Measures the case that this crate was made for: a game server that asks one function what a bot does, thousands of times a second.
//!
//! `cargo run --release -p tanda-embed --example calls [CALLS]`
//!
//! 40 numbers go in, 8 come out, and a small state goes with them. The function has two layers of weights, 40 to 12 and 12 to 8, and some
//! rules on top. Everything is counted: making the arguments, checking them, the call, and reading the result.
use std::hint::black_box;
use std::time::Instant;
use tanda_embed::{field, Caller, Limits, Nothing, Program, Value};

const RULES: &str = "
/// What the bot remembers from one decision to the next
struct State { last: [Float], calm: Int, hunting: Bool }
struct Decision { out: [Float], state: State }

/// The last number of each row is added to its sum.
fn layer(rows: [[Float]], input: [Float]) -> [Float] {
  let n = input.len();
  let mut out: [Float] = [];
  for row in rows {
    let mut sum = row[n];
    for i in 0..n { sum += row[i] * input[i]; }
    out.push(sum / (1.0 + sum.abs()));
  }
  out
}

fn decide(input: [Float], state: State) -> Decision
  requires input.len() == 40
{
  let want = layer(SECOND, layer(FIRST, input));
  let health = input[0];
  let danger = input[1..9].sum();
  let hunting = if state.hunting { health > 0.2 } else { health > 0.5 && danger < 4.0 };
  // It turns slowly while nothing happens, and at once in a fight.
  let keep = if danger > 3.0 { 0.2 } else { 0.7 };
  let mut out: [Float] = [];
  for i in 0..want.len() { out.push(state.last[i] * keep + want[i] * (1.0 - keep)); }
  if !hunting && out[0] > 0.0 { out[0] = -out[0]; }
  if out[7] > 0.5 && state.calm < 3 { out[7] = 0.0; }
  let calm = if danger > 3.0 { 0 } else { state.calm + 1 };
  Decision { out, state: State { last: out, calm, hunting } }
}
";

/// Weights as somebody would paste them from a training run. Any numbers do.
fn source() -> String {
    let mut seed = 7u64;
    let mut weight = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        format!("{:.4}", (seed >> 40) as f64 / (1u64 << 24) as f64 - 0.5)
    };
    let mut rows = |name: &str, rows: usize, columns: usize| {
        let row = |_| (0..columns).map(|_| weight()).collect::<Vec<_>>().join(", ");
        format!("const {name}: [[Float]] = [[{}]];\n", (0..rows).map(row).collect::<Vec<_>>().join("],\n  ["))
    };
    rows("FIRST", 12, 41) + &rows("SECOND", 8, 13) + RULES
}

fn main() {
    let calls: usize = std::env::args().nth(1).map_or(200_000, |n| n.parse().expect("a number of calls"));
    let source = source();
    let start = Instant::now();
    let program = Program::load(&source).unwrap_or_else(|errors| panic!("{}", errors[0].render(&source)));
    println!("{:<24}{:>10.1} us", "load", start.elapsed().as_secs_f64() * 1e6);

    let decide = program.function("decide", "fn([Float], State) -> Decision").unwrap();
    // More than any decision takes, so that a mistake in the program cannot hold the server up.
    let mut caller = Caller::new(&program, Limits { steps: 20_000, ..Limits::default() });
    let fields = [("last", Value::list(vec![Value::Float(0.0); 8])), ("calm", Value::Int(0)), ("hunting", Value::Bool(false))];
    let mut state = program.record("State", fields).unwrap();

    let mut times = Vec::with_capacity(calls);
    let mut out = [0.0; 8];
    for call in 0..calls {
        // What the server knows is an array of numbers.
        let input: [f64; 40] = std::array::from_fn(|i| ((call * (i + 3)) % 97) as f64 / 97.0);
        let start = Instant::now();
        let input = Value::list(black_box(input).iter().map(|x| Value::Float(*x)).collect());
        let decision = caller.call(&decide, [input, state], &Nothing).unwrap_or_else(|error| panic!("{error}"));
        let Some(Value::List(numbers)) = field(&decision, "out") else { panic!("no numbers") };
        for (to, from) in out.iter_mut().zip(numbers.iter()) {
            if let Value::Float(x) = from {
                *to = *x;
            }
        }
        state = field(&decision, "state").expect("a state").clone();
        drop(decision);
        black_box(&out);
        times.push(start.elapsed().as_secs_f64() * 1e6);
    }
    times.sort_by(f64::total_cmp);
    let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
    println!("{:<24}{:>10}", "calls", calls);
    println!("{:<24}{:>10}", "steps of the last call", caller.steps());
    for (what, time) in [("median", at(0.5)), ("99 of 100 are below", at(0.99)), ("worst", at(1.0))] {
        println!("{what:<24}{time:>10.2} us");
    }
}
