//! Many calls end with the memory that the first ones needed.
#![cfg(target_os = "linux")]
use tanda_embed::{field, Caller, Limits, Nothing, Program, Value};

const SOURCE: &str = "
struct State { last: [Float], names: {Str: Int}, note: Str }
fn next(input: [Float], state: State) -> State {
  let mut names = state.names;
  let key = f\"turn {(input[0] * 100.0).round() % 50}\";
  names[key] = names.get(key).or(0) + 1;
  if input[0] == 13.0 { fail(\"a mistake in \" + key) }
  let mut note = \"\";
  for i in 0..40 { note += f\"{i} \"; }
  State { last: input.map(|x| x * 0.5).sort_by(|x| -x), names, note }
}";

/// Kilobytes of this process that are in memory
fn resident() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with("VmRSS:")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn grows(calls: usize) {
    let program = Program::load(SOURCE).unwrap_or_else(|errors| panic!("{}", errors[0].render(SOURCE)));
    let next = program.function("next", "fn([Float], State) -> State").unwrap();
    let mut caller = Caller::new(&program, Limits { steps: 5000, ..Limits::default() });
    let fields = [("last", Value::list(vec![])), ("names", Value::Map(Default::default())), ("note", Value::str(""))];
    let mut state = program.record("State", fields).unwrap();
    let (mut failed, mut before) = (0, 0);
    for i in 0..calls {
        if i == calls / 10 {
            before = resident();
        }
        let input = Value::list((0..40).map(|k| Value::Float((i * (k + 1) % 101) as f64)).collect());
        match caller.call(&next, [input, state.clone()], &Nothing) {
            Ok(value) => state = value,
            Err(error) => {
                assert_eq!(error.code, "R008");
                failed += 1;
            }
        }
    }
    let after = resident();
    assert!(failed > calls / 200 && matches!(field(&state, "note"), Some(Value::Str(note)) if note.len() == 110));
    // Leaking a single value of 24 bytes for each call would be over 4 MB for 200,000 calls. The allocator may move a little.
    assert!(after < before + 1024, "{before} KB after a tenth of {calls} calls, {after} KB at the end");
}

#[test]
fn memory_does_not_grow_in_200_000_calls() {
    grows(200_000);
}

/// `cargo test --release -p tanda-embed --test memory -- --ignored`
#[test]
#[ignore = "takes minutes"]
fn memory_does_not_grow_in_ten_million_calls() {
    grows(10_000_000);
}
