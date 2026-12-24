//! Every program (parted by NUL) has fn f() -> Str. Called from Rust, 3 times with the same Caller. One line each.
use tanda_embed::{Caller, Limits, Nothing, Program, Value};
fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    for source in text.split('\0') {
        let program = match Program::load(source) { Ok(p) => p, Err(e) => { println!("REFUSED {}", e[0].render(source)); continue } };
        let f = program.function("f", "fn() -> Str").unwrap();
        let mut caller = Caller::new(&program, Limits::default());
        let mut show = || match caller.call(&f, [], &Nothing) { Ok(Value::Str(s)) => s.to_string(), Ok(_) => "another value".into(), Err(e) => e.code.to_string() };
        let (a, b, c) = (show(), show(), show());
        println!("{}", if a == b && b == c { a } else { format!("NOT THE SAME: {a} {b} {c}") });
    }
}
