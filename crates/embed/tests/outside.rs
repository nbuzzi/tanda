//! What comes in from outside: values that the program made itself, values with shared parts, the answers of a host, and its panics.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::Instant;
use tanda_embed::{Caller, Change, Error, Host, Limits, Need, Nothing, Program, Type, Value};

fn load(source: &str) -> Program {
    Program::load(source).unwrap_or_else(|errors| panic!("{}", errors[0].render(source)))
}

/// What `make` gives back has to be good for a function that takes the same type.
#[test]
fn a_value_of_the_program_comes_in_again() {
    for (ty, source) in [
        ("Q", "struct P { a: Int }\nstruct Q { a: Int }\nfn plain(r: {a: Int}) -> {a: Int} { r }\nfn make() -> Q { plain(P { a: 1 }) }"),
        (
            "Q",
            "struct Q { status: Int, body: Str, headers: {Str: Str} }
fn plain(r: {status: Int, body: Str, headers: {Str: Str}}) -> {status: Int, body: Str, headers: {Str: Str}} { r }
fn make() -> Q { plain(get(\"http://x\")) }\nneeds net",
        ),
        ("Json", "fn make() -> Json { let o = \"[\".repeat(128); let c = \"]\".repeat(128); f\"x: &a {o}{c}\\ny: {o}*a{c}\".yaml() }"),
        (
            "Json",
            "fn deep(n: Int) -> Json { let e: [Int] = []; let mut j: Json = e; for i in 1..n { j = [j]; } j }
fn make() -> Json { let a: {j: Option<Json>} = {j: Some(deep(255))}; a }",
        ),
    ] {
        let program = load(&format!("{source}\nfn take(x: {ty}) -> Int {{ 1 }}"));
        let mut caller = Caller::new(&program, Limits::default());
        let names = ["status", "body", "headers"].map(Arc::from).into();
        let fields = vec![Value::Int(200), Value::str(""), Value::Map(Arc::default())];
        let answer = Value::Record(Arc::new(tanda_core::value::Record { name: Some("Resp".into()), names, fields }));
        let made = caller.call(&program.function("make", &format!("fn() -> {ty}")).unwrap(), [], &Answers(|_| Ok(answer.clone())));
        // Where it is too deep it is refused where it is made, and not later.
        let Ok(value) = made else {
            assert_eq!(made.unwrap_err().code, "R009", "{source}");
            continue;
        };
        let end = caller.call(&program.function("take", &format!("fn({ty}) -> Int")).unwrap(), [value], &Nothing);
        assert_eq!(end, Ok(Value::Int(1)), "{source}");
    }
}

/// Looking at them again for each place where they are would take 2^60 times as long.
#[test]
fn parts_that_are_there_many_times_are_looked_at_once() {
    let n = 60;
    let last = n - 1;
    let structs: String = (1..n)
        .map(|i| format!("struct S{i} {{ a: S{0}, b: S{0} }}\nfn s{i}() -> S{i} {{ let s = s{0}(); S{i} {{ a: s, b: s }} }}\n", i - 1))
        .collect();
    let enums: String = (1..n).map(|i| format!("enum E{i} {{ A, B(E{0}, E{0}) }}\n", i - 1)).collect();
    let source = format!(
        "struct S0 {{ n: Int }}\nfn s0() -> S0 {{ S0 {{ n: 1 }} }}\n{structs}enum E0 {{ A, B(Int) }}\n{enums}
fn data() -> Json {{ let mut a: Json = [1]; for i in 0..200 {{ a = [a, a]; }} a }}
fn s(x: S{last}) -> Int {{ 1 }}\nfn e(x: E{last}) -> Int {{ 1 }}\nfn j(x: Json) -> Int {{ 1 }}\nfn list(x: [Json]) -> Int {{ 1 }}"
    );
    let (program, other) = (load(&source), load(&source));
    let mut caller = Caller::new(&program, Limits::default());
    let mut made = |name: &str, ty: &str| caller.call(&program.function(name, &format!("fn() -> {ty}")).unwrap(), [], &Nothing).unwrap();
    let (s, data) = (made(&format!("s{last}"), &format!("S{last}")), made("data", "Json"));
    // An enum of another load of the same program has the same form, and that is found out once for each enum.
    let e = other.variant(&format!("E{last}"), "A", []).unwrap();
    let start = Instant::now();
    for (name, ty, value) in [
        ("s", &*format!("S{last}"), s),
        ("e", &*format!("E{last}"), e),
        ("j", "Json", data.clone()),
        ("list", "[Json]", Value::list(vec![data; 1000])),
    ] {
        let end = caller.call(&program.function(name, &format!("fn({ty}) -> Int")).unwrap(), [value], &Nothing);
        assert_eq!(end, Ok(Value::Int(1)), "{name}");
    }
    assert!(start.elapsed().as_secs() < 20);
}

/// Gives the answer that somebody wants.
struct Answers<F: Fn(&str) -> Result<Value, Error> + Send + Sync>(F);

impl<F: Fn(&str) -> Result<Value, Error> + Send + Sync> Host for Answers<F> {
    fn call(&self, name: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
        (self.0)(name)
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        (self.0)("savepoint").map_or(1, |_| 0)
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        (self.0)("rollback").map(drop)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, line: &str) {
        drop((self.0)(line));
    }
}

#[test]
fn a_wrong_answer_of_the_host_is_an_error() {
    let program = load(
        "needs read, env, net, write\nfn a() -> Int { read(\"x\").len() }\nfn b() -> [Str] { read(\"x\").lines() }
fn c() -> Int { files(\"*\").map(|f| f.size).sum() }\nfn d() -> Str { env(\"x\").or(\"\") }\nfn e() -> Int { get(\"x\").status }
fn f() -> Str { read(\"x\") }\nfn g() -> Str { let mut s = \"\"; for i in 0..3 { s += read(\"x\"); } s }\nfn h() -> Int { write(\"a\", \"b\"); 1 }",
    );
    let values = [
        Value::Null,
        Value::Int(i64::MIN),
        Value::Float(f64::NAN),
        Value::Range(5, -5),
        Value::list(vec![Value::Unit]),
        Value::Map(Arc::default()),
        Value::Tuple(Arc::new(vec![])),
        Value::some(Value::Int(1)),
        Value::Func(Arc::new(1u8)),
        Value::list(vec![Value::Tuple(Arc::new(vec![Value::str("p"), Value::Int(1)]))]),
    ];
    let mut caller = Caller::new(&program, Limits { bytes: 1000, ..Limits::default() });
    for (name, ty) in [("a", "Int"), ("b", "[Str]"), ("c", "Int"), ("d", "Str"), ("e", "Int"), ("f", "Str"), ("g", "Str"), ("h", "Int")] {
        let f = program.function(name, &format!("fn() -> {ty}")).unwrap();
        for value in &values {
            let error = caller.call(&f, [], &Answers(|_| Ok(value.clone()))).unwrap_err().to_string();
            assert!(error.starts_with("R004 the answer of the host to "), "{name} {value:?}: {error}");
        }
    }
    let f = program.function("f", "fn() -> Str").unwrap();
    assert_eq!(caller.call(&f, [], &Answers(|_| Ok(Value::str("good")))), Ok(Value::str("good")));
    let long = caller.call(&f, [], &Answers(|_| Ok(Value::str("x".repeat(1001))))).unwrap_err();
    assert_eq!(long.to_string(), "R009 the answer of the host to read: a text of more than 1000 bytes");
}

#[test]
fn a_panic_of_the_host_leaves_nothing_behind() {
    let program =
        load("needs read\nfn f(xs: [Int], t: Str) -> Int { let ys = xs + [1]; let r = try { read(\"x\") }; print(\"line\"); ys.len() }");
    let f = program.function("f", "fn([Int], Str) -> Int").unwrap();
    let mut caller = Caller::new(&program, Limits::default());
    let xs = Arc::new(vec![Value::Int(1); 40]);
    for place in ["savepoint", "read", "rollback", "line"] {
        let host = Answers(|name| match name {
            name if name == place => panic!("a mistake"),
            "read" => Err(Error::new("R010", "no")),
            _ => Ok(Value::Unit),
        });
        let end = catch_unwind(AssertUnwindSafe(|| caller.call(&f, [Value::List(xs.clone()), Value::str("abc")], &host)));
        assert!(end.is_err(), "{place}");
        assert_eq!(Arc::strong_count(&xs), 1, "{place}");
    }
    // The arguments may panic too.
    let mut left = 2;
    let args = std::iter::from_fn(|| {
        left -= 1;
        assert!(left > 0);
        Some(Value::List(xs.clone()))
    });
    assert!(catch_unwind(AssertUnwindSafe(|| caller.call(&f, args, &Nothing))).is_err());
    assert_eq!(Arc::strong_count(&xs), 1);
    assert_eq!(caller.call(&f, [Value::List(xs), Value::str("abc")], &Nothing), Ok(Value::Int(41)));
}
