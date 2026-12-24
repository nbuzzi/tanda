//! Data as deep as the limits allow, on a thread with exactly the stack that `STACK` promises. A stack that is too small ends the whole
//! process, so a failure here is a crash of this test. `STACK_SIZE=300000 KIND=7` tries one kind of work with less, to find out how much
//! it takes. Each profile has to pass, also one that `cargo test` does not use by itself:
//! `CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=false cargo test -p tanda-embed --test deep`
use tanda_embed::{Caller, Error, Function, Limits, Nothing, Program, Value, STACK};

/// Structs inside of each other, as many as a program may have, around Json data with all of its levels, and `par_map` inside of `par_map`.
/// `work` does what goes through all of it.
fn program() -> String {
    let structs = 60;
    let mut source = String::from("struct S0 { j: Json }\n");
    for i in 1..=structs {
        source += &format!("struct S{i} {{ s: S{} }}\n", i - 1);
    }
    let whole = (1..=structs).fold("S0 { j: deep(255) }".to_string(), |inside, i| format!("S{i} {{ s: {inside} }}"));
    source += &format!("fn make() -> S{structs} {{ {whole} }}\n");
    source += &r#"
struct Next { next: Option<Next> }
fn chain(n: Int) -> Next { let mut a = Next { next: None }; for i in 0..n { a = Next { next: Some(a) }; } a }
fn deep(n: Int) -> Json {
  let mut j: Json = n;
  for i in 0..n { j = if i % 2 == 0 { [j] } else { {a: j} }; }
  j
}
fn work(kind: Int) -> Int {
  let a = make();
  match kind {
    0 => if a == make() { 1 } else { 0 },
    1 => [a, make()].unique().len(),
    2 => str(a).len(),
    3 => f"{a}".len(),
    4 => a.to_json().len(),
    5 => a.to_json_pretty().len(),
    6 => a.to_yaml().len(),
    7 => deep(255).to_json_pretty().json().to_yaml().yaml().to_json().len(),
    8 => match try { assert a != make() } { Ok(_) => 0, Err(e) => e.len() },
    9 => deep(255).to::<[{a: [{a: Json}]}]>().len(),
    10 => if "[".repeat(100000).json::<Json>().is_null() { 1 } else { 0 },
    11 => if "- ".repeat(5000).yaml::<Json>().is_null() { 1 } else { 0 },
    12 => if "((((((((((((((((((((a))))))))))))))))))))".matches("(a|(b|(c|(d|(e|(f|(g|(h|(i|j)))))))))") { 1 } else { 0 },
    13 => match try { "a.".repeat(50).toml::<Json>() } { Ok(_) => 0, Err(e) => e.len() },
    14 => { let k: Json = [deep(256)]; 1 },
    15 => [(a, 2), (make(), 1)].sort_by(|x| x.1).len(),
    16 => { let text = nested_toml(); match try { text.toml::<Json>() } { Ok(_) => 0, Err(e) => e.len() } },
    17 => { let text = nested_toml(); match try { (text + "\n" + text).toml::<Json>() } { Ok(_) => 0, Err(e) => e.len() } },
    18 => { let top = "a.".repeat(54) + "a"; ("[" + top + "]\n" + ("a.".repeat(49) + "a = {").repeat(4) + "a = 1" + "}".repeat(4)).toml::<Json>(); 1 },
    19 => broken_toml("a = {", "\n= {"),
    20 => broken_toml("a = {", " {"),
    21 => broken_toml("a = {", ", = {"),
    22 => broken_toml("a = {", "] = {"),
    23 => broken_toml("a = {", " # [\n= {"),
    24 => broken_toml("a = [{", " = [{"),
    25 => {
      let tables = (1..81).map(|n| "[[" + "a.".repeat(n - 1) + "a]]\n").join("");
      match try { (tables + ("b.".repeat(49) + "b = {").repeat(5) + "b.b.b.b.b = 1" + "}".repeat(5)).toml::<Json>() } { Ok(_) => 0, Err(e) => e.len() }
    },
    26 => broken_toml("a = " + "[".repeat(81) + "{x = 1 ]" + "]".repeat(80) + "\n= {", " = {"),
    27 => broken_toml("a = {", "\r\n= {"),
    28 => if chain(200000) == chain(200000) { 1 } else { 0 },
    29 => f"{chain(200000)}".len(),
    30 => { let text = "{\"next\":".repeat(255) + "null" + "}".repeat(255); let n: Next = text.json(); n.to_json_pretty().json::<Next>().to_yaml().yaml::<Next>().to_json().len() },
    31 => { let j: Json = chain(1000); 1 },
    32 => match try { assert chain(200000) == Next { next: None } } { Ok(_) => 0, Err(e) => e.len() },
    _ => 0,
  }
}
fn nested_toml() -> Str {
  let key = "a.".repeat(79) + "a = ";
  (key + "{").repeat(79) + key + "1" + "}".repeat(79)
}
fn broken_toml(start: Str, between: Str) -> Int {
  let text = start + ("a.".repeat(78) + "a" + between).repeat(78) + "a = 1" + "}".repeat(79);
  match try { text.toml::<Json>() } { Ok(_) => 0, Err(e) => e.len() }
}
fn nest(at: (Int, Int)) -> Int {
  if at.0 == 0 { work(at.1) } else { [(at.0 - 1, at.1)].par_map(nest)[0] }
}
fn back(s: STRUCT) -> STRUCT { s }
"#
    .replace("STRUCT", &format!("S{structs}"));
    source
}

fn load(source: &str) -> Program {
    Program::load(source).unwrap_or_else(|errors| panic!("{}", errors[0].render(source)))
}

fn on_the_promised_stack(work: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        let size = std::env::var("STACK_SIZE").ok().and_then(|n| n.parse().ok()).unwrap_or(STACK);
        std::thread::Builder::new().stack_size(size).spawn_scoped(scope, work).unwrap().join().unwrap();
    });
}

const KINDS: i64 = 33;
/// `par_map` inside of `par_map`
const MAPS: i64 = 8;

#[test]
fn everything_that_is_deep_fits_into_the_promised_stack() {
    let program = load(&program());
    let only = std::env::var("KIND").ok().and_then(|n| n.parse::<i64>().ok());
    on_the_promised_stack(|| {
        let mut caller = Caller::new(&program, Limits::default());
        let nest = program.function("nest", "fn((Int, Int)) -> Int").unwrap();
        let call = |caller: &mut Caller, f: &Function, at: i64, kind: i64| -> Result<Value, Error> {
            caller.call(f, [Value::Tuple(vec![Value::Int(at), Value::Int(kind)].into())], &Nothing)
        };
        for kind in (0..KINDS).filter(|kind| only.is_none_or(|only| only == *kind)) {
            // Some of it is refused because it is too deep, after going as far as it may.
            let end = call(&mut caller, &nest, MAPS, kind).map_err(|error| error.code);
            assert!(matches!(end, Ok(Value::Int(1..)) | Err("R009")), "{kind}: {end:?}");
        }
        let error = call(&mut caller, &nest, MAPS + 1, 0).unwrap_err();
        assert_eq!(error.to_string(), "R009 more than 8 par_map inside of each other");
        // Out of the program, into it, and freed
        let make = program.function("make", "fn() -> S60").unwrap();
        let back = program.function("back", "fn(S60) -> S60").unwrap();
        let value = caller.call(&make, [], &Nothing).unwrap();
        let again = caller.call(&back, [value.clone()], &Nothing).unwrap();
        assert!(value == again);
    });
}
