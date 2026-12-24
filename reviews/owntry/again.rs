//! A caller that is used again after errors of every kind: nothing that was lent in an earlier run may be left.
use tanda_embed::{Caller, Limits, Nothing, Program, Value};
#[test]
fn nothing_lent_is_left_from_the_run_before() {
    let source = "fn f(n: Int) -> [Int] { let mut xs = [1, 2]; let r = try { for x in &mut xs { x += n; if n == 1 { loop { x = 1; } } if n == 2 { fail(\"e\"); } } }; xs }
fn g(n: Int) -> [Int] { let mut xs = [1, 2]; for x in &mut xs { x += n; if n == 2 { fail(\"e\"); } } xs }
fn h(n: Int) -> [Int] { let mut g = [[1, 2], [3]]; let r = try { for x in &mut g { for y in &mut x { y += n; let z = [1, 2].map(|i| { if n == 1 { loop { let q = 1; } } if n == 2 { fail(\"e\"); } i }); } } }; g[0] + g[1] }";
    let program = Program::load(source).unwrap_or_else(|errors| panic!("{}", errors[0].render(source)));
    let mut caller = Caller::new(&program, Limits { steps: 3000, ..Limits::default() });
    let mut seen = std::collections::BTreeMap::<String, String>::new();
    for k in 0..3000i64 {
        let (name, n) = (["f", "g", "h"][(k * k + k / 7) as usize % 3], [1, 2, 5, 2, 1, 5, 5][k as usize % 7]);
        let f = program.function(name, "fn(Int) -> [Int]").unwrap();
        let told = match caller.call(&f, [Value::Int(n)], &Nothing) { Ok(v) => format!("{v:?}"), Err(e) => e.to_string() };
        let first = seen.entry(format!("{name}({n})")).or_insert(told.clone());
        assert_eq!(*first, told, "{name}({n}) in call {k}");
    }
    println!("AGAIN {seen:#?}");
}
