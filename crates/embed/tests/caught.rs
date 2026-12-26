//! A service that refuses what others send needs the same memory for the first time and for all others.
#![cfg(target_os = "linux")]
use tanda_embed::{Caller, Limits, Nothing, Program, Value};

/// The most kilobytes that this process had in memory. Nothing else may run in it, so there is one test in this file.
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with("VmHWM:")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

#[test]
fn an_error_that_is_caught_keeps_no_memory() {
    let source = "fn count(text: Str) -> Str {
  match try { text.lines().len() } { Ok(n) => str(n), Err(why) => why }
}";
    let program = Program::load(source).unwrap_or_else(|errors| panic!("{}", errors[0].render(source)));
    let count = program.function("count", "fn(Str) -> Str").unwrap();
    let mut caller = Caller::new(&program, Limits { seconds: Some(3600), ..Limits::default() });
    let text = Value::str("\n".repeat(10_000_001));
    let mut peaks = vec![];
    for _ in 0..5 {
        let said = caller.call(&count, [text.clone()], &Nothing).unwrap();
        assert!(said == Value::str("a list of more than 10000000 values"), "{said:?}");
        peaks.push(peak());
    }
    assert_eq!(caller.call(&count, [Value::str("a\nb")], &Nothing).unwrap(), Value::str("2"));
    // One more list would be over 300 MB. The allocator may move a little.
    assert!(peaks[4] < peaks[0] + 32 * 1024, "{peaks:?} KB");
}
