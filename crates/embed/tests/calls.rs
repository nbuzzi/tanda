//! What `docs/embedding.md` promises about a program that is loaded once and called many times.
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tanda_core::value::{EnumValue, Key, Map, Record};
use tanda_embed::{field, Caller, Error, Host, Limits, Need, Nothing, Prints, Program, Sources, Type, Value, STACK};

fn load(source: &str) -> Program {
    Program::load(source).unwrap_or_else(|errors| panic!("{}", errors[0].render(source)))
}
fn caller(program: &Program) -> Caller {
    Caller::new(program, Limits::default())
}
fn int(x: i64) -> Value {
    Value::Int(x)
}
fn ints(xs: &[i64]) -> Value {
    Value::list(xs.iter().copied().map(Value::Int).collect())
}
fn message<T>(result: Result<T, Error>) -> String {
    result.map(|_| ()).unwrap_err().to_string()
}

#[test]
fn a_function_keeps_a_state_between_calls() {
    let source = "const STEP: Int = 10;
struct State { total: Int, seen: [Int] }
fn add(n: Int, state: State) -> State { State { total: state.total + n * STEP, seen: state.seen + [n] } }
fail(\"the statements do not run when it is loaded\");";
    let program = load(source);
    let add = program.function("add", "fn(Int, State) -> State").unwrap();
    assert_eq!((add.name(), add.params().len(), add.result().to_string()), ("add", 2, "State".to_string()));
    let mut caller = caller(&program);
    let mut state = program.record("State", [("seen", ints(&[])), ("total", int(0))]).unwrap();
    for n in 1..=100 {
        let before = state.clone();
        state = caller.call(&add, [int(n), state], &Nothing).unwrap();
        // The host may keep what it gave.
        assert_eq!(field(&before, "seen"), Some(&ints(&(1..n).collect::<Vec<_>>())));
    }
    assert_eq!(field(&state, "total"), Some(&int(50_500)));
    assert_eq!(field(&state, "nothing"), None);
    assert_eq!(message(caller.run(&Nothing)), "R008 the statements do not run when it is loaded");
}

#[test]
fn a_mistake_in_the_program_or_in_the_name_is_explained() {
    let source = "fn f(n: Int) -> Int { n }\nfn g() { }\nlet x: Int = \"a\";";
    let errors = Program::load(source).map(|_| ()).unwrap_err();
    assert_eq!((errors[0].code, errors[0].span.place(source)), ("C023", (3, 14)));
    assert!(Program::load("fn f( {").is_err());

    let program = load(
        "struct P { x: Int }\nfn decide(p: P, m: {Str: [Float]}) -> (Int, Bool) { (p.x, true) }\nfn g() { }\nfn h(f: fn(Int) -> Int) { }",
    );
    assert!(program.function("decide", " fn( P,{Str:[Float]} )->(Int,Bool) ").is_ok());
    assert!(program.function("g", "fn() -> ()").is_ok() && program.function("g", "fn()").is_ok());
    assert_eq!(message(program.function("decid", "fn()")), "C010 there is no function \"decid\", did you mean \"decide\"?");
    assert_eq!(
        message(program.function("decide", "fn(P) -> Int")),
        "C023 decide is fn(P, {Str: [Float]}) -> (Int, Bool), and not fn(P) -> Int"
    );
    assert_eq!(
        message(program.function("h", "fn(fn(Int) -> Int)")),
        "C023 h is fn(fn(Int) -> Int) -> (), and a function cannot go into a program or out of it"
    );

    assert_eq!(message(program.record("Q", [])), "C010 no function takes or gives back a struct \"Q\"");
    assert_eq!(message(program.record("P", [])), "C020 the field \"x\" of P is missing");
    assert_eq!(message(program.record("P", [("y", int(1))])), "C020 P has no field \"y\"");
    assert_eq!(message(program.record("P", [("x", int(1)), ("x", int(1))])), "C011 the field \"x\" of P is there twice");
    assert_eq!(message(program.record("P", [("x", Value::str("a"))])), "R004 P: x: expected Int, found Str");
}

#[test]
fn nothing_remains_of_a_failed_call() {
    let program = load(
        "fn f(n: Int, xs: [Int]) -> Int {
  let kept = xs + [n];
  let text = \"x\".repeat(3000);
  if n == 1 { fail(text) }
  if n == 2 { while true { } }
  if n == 3 { f(3, xs) } else { kept.len() + text.len() }
}
fn deeper(n: Int) -> Int { if n == 0 { 0 } else { deeper(n - 1) } }",
    );
    let f = program.function("f", "fn(Int, [Int]) -> Int").unwrap();
    let mut caller = caller(&program);
    caller.limits.steps = 5000;
    let xs = Arc::new(vec![int(7); 10]);
    for _ in 0..3 {
        for (n, code) in [(1, "R008"), (2, "R009"), (3, "R009"), (4, "")] {
            let end = caller.call(&f, [int(n), Value::List(xs.clone())], &Nothing);
            match code {
                "" => assert_eq!(end, Ok(int(3011))),
                _ => assert_eq!(end.unwrap_err().code, code),
            }
            assert_eq!(Arc::strong_count(&xs), 1, "the caller still holds an argument");
        }
        // The steps are those of the last call, and the limit is for each one.
        assert_eq!(caller.steps(), 2 * (3000 / 1024));
        assert_eq!(caller.call(&f, [int(2), ints(&[])], &Nothing).unwrap_err().to_string(), "R009 more than 5000 steps");
        assert_eq!(caller.steps(), 5000);
    }
    let deeper = program.function("deeper", "fn(Int) -> Int").unwrap();
    assert_eq!(caller.call(&deeper, [int(900)], &Nothing), Ok(int(0)));
    assert_eq!(caller.steps(), 900);
    assert_eq!(message(caller.call(&deeper, [int(1001)], &Nothing)), "R009 more than 1000 calls inside of each other");
    assert_eq!(caller.call(&deeper, [int(900)], &Nothing), Ok(int(0)));
}

#[test]
fn wrong_arguments_do_not_get_in() {
    let program = load(
        "struct P { at: (Int, Float), tags: {Str: [Bool]} }\nenum E { A, B(Int, [Int]) }
fn f(p: P) -> Int { p.at.0 }\nfn g(e: E) -> E { e }\nfn two(a: Int, b: Int) -> Int { a + b }\nfn j(j: Json) -> Json { j }\nfn list(xs: [Int]) -> Int { xs.len() }",
    );
    let mut caller = caller(&program);
    let two = program.function("two", "fn(Int, Int) -> Int").unwrap();
    assert_eq!(message(caller.call(&two, [int(1)], &Nothing)), "R004 two takes 2 arguments, found 1");
    assert_eq!(message(caller.call(&two, std::iter::repeat(int(1)), &Nothing)), "R004 two takes 2 arguments, found more");
    assert_eq!(message(caller.call(&two, [int(1), Value::Float(1.0)], &Nothing)), "R004 argument 2 of two: expected Int, found Float");
    assert_eq!(caller.steps(), 0);

    let f = program.function("f", "fn(P) -> Int").unwrap();
    let tags = |value: Value| Value::Map(Arc::new([(Key(Value::str("a")), value)].into_iter().collect::<Map>()));
    let p = |name: Option<&str>, names: [&str; 2], fields: Vec<Value>| {
        let names = names.iter().map(|n| Arc::from(*n)).collect();
        Value::Record(Arc::new(Record { name: name.map(Arc::from), names, fields }))
    };
    let at = |x: Value| Value::Tuple(Arc::new(vec![x, Value::Float(0.5)]));
    let bools = || Value::list(vec![Value::Bool(true)]);
    assert_eq!(caller.call(&f, [p(None, ["at", "tags"], vec![at(int(3)), tags(bools())])], &Nothing), Ok(int(3)));
    let mut wrong = |value: Value| message(caller.call(&f, [value], &Nothing));
    let start = "R004 argument 1 of f: ";
    assert_eq!(
        wrong(p(None, ["at", "tags"], vec![at(int(3)), tags(ints(&[1]))])),
        format!("{start}tags[\"a\"][0]: expected Bool, found Int")
    );
    assert_eq!(wrong(p(None, ["at", "tags"], vec![at(bools()), tags(bools())])), format!("{start}at.0: expected Int, found a list"));
    let order = "expected P with the fields at, tags, in this order, found";
    assert_eq!(wrong(p(None, ["tags", "at"], vec![tags(bools()), at(int(3))])), format!("{start}{order} tags, at"));
    assert_eq!(wrong(p(Some("Q"), ["at", "tags"], vec![at(int(3)), tags(bools())])), format!("{start}{order} at, tags"));
    assert!(wrong(p(None, ["at", "tags"], vec![at(int(3))])).starts_with(start));

    let g = program.function("g", "fn(E) -> E").unwrap();
    let b = program.variant("E", "B", [int(1), ints(&[2])]).unwrap();
    assert_eq!(caller.call(&g, [b.clone()], &Nothing), Ok(b.clone()));
    assert_eq!(message(program.variant("E", "C", [])), "C020 E has no C");
    assert_eq!(message(program.variant("E", "A", [int(1)])), "R004 E: E::A holds 0 values, found 1");
    let Value::Enum(b) = b else { panic!() };
    for (variant, args) in [(9, vec![]), (1, vec![int(1)]), (1, vec![int(1), int(2)]), (0, vec![int(1)])] {
        let bad = Value::Enum(Arc::new(EnumValue { of: b.of.clone(), variant, args }));
        assert_eq!(caller.call(&g, [bad], &Nothing).unwrap_err().code, "R004");
    }

    // Json data has less in it than values can have, and it is not deeper than data of a program.
    let j = program.function("j", "fn(Json) -> Json").unwrap();
    let nest = |levels: usize| (0..levels).fold(Value::Null, |inside, _| Value::list(vec![Value::list(vec![]), inside]));
    assert!(caller.call(&j, [nest(255)], &Nothing).is_ok());
    assert_eq!(message(caller.call(&j, [nest(256)], &Nothing)).split(": ").last(), Some("data nested deeper than 256 levels"));
    assert_eq!(caller.call(&j, [nest(257)], &Nothing).unwrap_err().code, "R004");
    for bad in [Value::None, Value::Unit, Value::Float(f64::NAN), Value::Range(0, 1), Value::Func(Arc::new(1))] {
        let error = message(caller.call(&j, [Value::list(vec![Value::Null, bad])], &Nothing));
        assert!(error.starts_with("R004 argument 1 of j: [1]: "), "{error}");
    }
    // The limits hold for what comes in as well.
    caller.limits.items = 100;
    let list = program.function("list", "fn([Int]) -> Int").unwrap();
    assert_eq!(message(caller.call(&list, [ints(&[0; 101])], &Nothing)), "R009 argument 1 of list: a list of more than 100 values");
    assert_eq!(caller.call(&list, [ints(&[0; 100])], &Nothing), Ok(int(100)));
}

/// A service answers what others send. Nothing in a text ends the call, and the next one gets its answer.
#[test]
fn a_text_that_is_too_deep_ends_no_service() {
    let source = "struct Ask { id: Int, body: Json }
fn answer(kind: Str, text: Str) -> Str {
    let r = try {
        let body: Json = match kind { \"yaml\" => text.yaml(), \"toml\" => text.toml(), \"ask\" => text.json::<Ask>().body, _ => text.json() };
        let answer: Json = {data: body};
        answer.to_json()
    };
    match r { Ok(text) => f\"200 {text.len()}\", Err(why) => f\"400 {why}\" }
}";
    let program = load(source);
    let answer = program.function("answer", "fn(Str, Str) -> Str").unwrap();
    let mut caller = caller(&program);
    let mut ask = |kind: &str, text: String| {
        let Value::Str(said) = caller.call(&answer, [Value::str(kind), Value::str(text)], &Nothing).unwrap() else { panic!() };
        said.to_string()
    };
    let lists = |n: usize| "[".repeat(n) + &"]".repeat(n);
    let built = "400 data nested deeper than 256 levels";
    let read = |format: &str, place: &str, levels: &str| format!("400 {format} {place}: {levels}");
    for (kind, text, want) in [
        ("json", lists(255), "200 519".into()),
        ("json", lists(256), built.into()),
        ("json", lists(257), read("JSON", "1:257", "data nested deeper than 256 levels")),
        ("json", "[".repeat(100_000), read("JSON", "1:257", "data nested deeper than 256 levels")),
        ("ask", format!("{{\"id\":1,\"body\":{}}}", lists(255)), "200 519".into()),
        ("ask", format!("{{\"id\":1,\"body\":{}}}", lists(256)), read("JSON", "1:271", "data nested deeper than 256 levels")),
        ("yaml", "- ".repeat(255) + "1", "200 520".into()),
        ("yaml", "- ".repeat(256) + "1", built.into()),
        ("yaml", "- ".repeat(257) + "1", read("YAML", "1:513", "data nested deeper than 256 levels")),
        ("yaml", lists(256), read("YAML", "1:256", "nested deeper than 255 levels in brackets")),
        ("toml", format!("a = {}", lists(80)), "200 175".into()),
        ("toml", format!("a = {}", lists(81)), read("TOML", "1:85", "nested deeper than 80 levels in one value or one key")),
    ] {
        assert_eq!(ask(kind, text), want, "{kind}");
        assert_eq!(ask("json", "[1]".into()), "200 12", "after {kind}");
    }
}

/// A host may allow fewer values than the default. What was cut or read out of one text is then as much a mistake of the text, also where
/// the long list is inside of it: `try` catches it, and does not meet it later. What the program makes itself is a limit of the call.
#[test]
fn a_text_with_more_values_than_the_host_allows_ends_no_service() {
    let source = "struct Row { xs: [Int], m: {Str: Int} }
enum E { Many([Int]) }
fn count(kind: Str, t: Str) -> Int {
    let r = try {
        match kind {
            \"lines\" => t.lines().len(),
            \"words\" => t.words().len(),
            \"chars\" => t.chars().len(),
            \"split\" => t.split(\",\").len(),
            \"find_all\" => t.find_all(\"x\").len(),
            \"bytes\" => t.bytes().list().len(),
            \"jsonl\" => t.jsonl::<Int>().len(),
            \"jsonl of lists\" => t.jsonl::<[Int]>()[1].len(),
            \"csv\" => t.csv().len(),
            \"csv of columns\" => t.csv()[0].len(),
            \"json\" => t.json().list().len(),
            \"json of a map\" => t.json().keys().len(),
            \"json inside\" => t.json()[0].a.list().len(),
            \"a record\" => t.json::<Row>().xs.len(),
            \"a map in a record\" => t.json::<Row>().m.len(),
            \"an option\" => t.json::<[Option<[Int]>]>()[0].or([]).len(),
            \"a tuple\" => t.json::<(Int, [Int])>().1.len(),
            \"an enum\" => match t.json::<E>() { Many(xs) => xs.len() },
            \"yaml\" => t.yaml().a.list().len(),
            \"toml\" => t.toml().a.list().len(),
            _ => { let mut xs = [0]; for i in 1..t.len() { xs.push(i); } xs.len() }
        }
    };
    match r { Ok(n) => n, Err(why) => if why == \"a list of more than 1000 values\" { -1 } else { fail(why) } }
}";
    let program = load(source);
    let count = program.function("count", "fn(Str, Str) -> Int").unwrap();
    let mut caller = Caller::new(&program, Limits { items: 1000, ..Limits::default() });
    let list = |n: usize| format!("[{}0]", "0,".repeat(n - 1));
    let map = |n: usize| format!("{{{}}}", (0..n).map(|i| format!("\"{i}\":0")).collect::<Vec<_>>().join(","));
    let names = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    type Text<'a> = dyn Fn(usize) -> String + 'a;
    let cases: [(&str, &Text<'_>); 20] = [
        ("lines", &|n| "\n".repeat(n)),
        ("words", &|n| "x ".repeat(n)),
        ("chars", &|n| "ñ".repeat(n)),
        ("split", &|n| ",".repeat(n - 1)),
        ("find_all", &|n| "x".repeat(n)),
        ("bytes", &|n| "x".repeat(n)),
        ("jsonl", &|n| "0\n".repeat(n)),
        ("jsonl of lists", &|n| format!("[]\n{}", list(n))),
        ("csv", &|n| format!("a\n{}", "0\n".repeat(n))),
        ("csv of columns", &|n| format!("{}\n{}0", names(n), "0,".repeat(n - 1))),
        ("json", &list),
        ("json of a map", &map),
        ("json inside", &|n| format!("[{{\"b\":1,\"a\":{}}}]", list(n))),
        ("a record", &|n| format!("{{\"xs\":{},\"m\":{{}}}}", list(n))),
        ("a map in a record", &|n| format!("{{\"xs\":[],\"m\":{}}}", map(n))),
        ("an option", &|n| format!("[{}]", list(n))),
        ("a tuple", &|n| format!("[0,{}]", list(n))),
        ("an enum", &|n| format!("{{\"Many\":{}}}", list(n))),
        ("yaml", &|n| format!("a:\n{}", "- 0\n".repeat(n))),
        ("toml", &|n| format!("a = {}", list(n))),
    ];
    for (kind, text) in cases {
        let mut ask =
            |n: usize| caller.call(&count, [Value::str(kind), Value::str(text(n))], &Nothing).unwrap_or_else(|e| panic!("{kind} {n}: {e}"));
        assert_eq!([999, 1000, 1001, 5000, 1].map(&mut ask), [999, 1000, -1, -1, 1].map(int), "{kind}");
    }
    let own = caller.call(&count, [Value::str("own"), Value::str("x".repeat(1001))], &Nothing);
    assert_eq!(message(own), "R009 a list of more than 1000 values");
}

/// Every kind of value into every type: it fits, or it is an error, and the function sees nothing else.
#[test]
fn only_values_of_the_type_reach_the_function() {
    let types = [
        "()",
        "Bool",
        "Int",
        "Float",
        "Str",
        "Bytes",
        "Range",
        "[Int]",
        "{Str: Int}",
        "(Int, Int)",
        "{a: Int}",
        "Option<Int>",
        "Result<Int, Str>",
    ];
    let source: String = types.iter().enumerate().map(|(i, ty)| format!("fn f{i}(x: {ty}) -> {ty} {{ let y = [x, x]; y[1] }}\n")).collect();
    let program = load(&source);
    let record = Record { name: None, names: [Arc::from("a")].into(), fields: vec![int(1)] };
    let map: Map = [(Key(Value::str("a")), int(1))].into_iter().collect();
    // At the same position as its type, and then some that fit nowhere
    let values = [
        Value::Unit,
        Value::Bool(true),
        int(1),
        Value::Float(1.0),
        Value::str("a"),
        Value::Bytes(Arc::new(vec![1])),
        Value::Range(0, 3),
        ints(&[1]),
        Value::Map(Arc::new(map)),
        Value::Tuple(Arc::new(vec![int(1), int(2)])),
        Value::Record(Arc::new(record)),
        Value::some(int(1)),
        Value::Err(Arc::new(Value::str("no"))),
        Value::Null,
        Value::Func(Arc::new("not from here")),
        Value::list(vec![Value::Unit]),
        Value::Tuple(Arc::new(vec![int(1)])),
        Value::some(Value::None),
        Value::Ok(Arc::new(Value::str("no"))),
    ];
    let mut caller = caller(&program);
    for (i, ty) in types.iter().enumerate() {
        let f = program.function(&format!("f{i}"), &format!("fn({ty}) -> {ty}")).unwrap();
        for (k, value) in values.iter().enumerate() {
            let end = caller.call(&f, [value.clone()], &Nothing);
            if i == k {
                assert_eq!(end.as_ref(), Ok(value), "{ty}");
            } else {
                assert_eq!(end.map_err(|e| e.code), Err("R004"), "{ty} {value:?}");
            }
        }
    }
}

#[test]
fn a_function_belongs_to_its_program() {
    let source = "fn f(n: Int) -> Int { n }";
    let (one, other) = (load(source), load(source));
    let f = other.function("f", "fn(Int) -> Int").unwrap();
    assert_eq!(message(caller(&one).call(&f, [int(1)], &Nothing)), "R004 f belongs to another program than this caller");
    // A copy of a program is the same one.
    assert_eq!(caller(&other.clone()).call(&f, [int(1)], &Nothing), Ok(int(1)));
}

/// Keeps what was written, like a host that changes files at the end.
#[derive(Default)]
struct Files {
    written: Mutex<Vec<String>>,
    panics: bool,
}

impl Host for Files {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        assert!(!self.panics, "the host has a mistake");
        match (name, args) {
            ("write", [Value::Str(path), _]) => self.written.lock().unwrap().push(path.to_string()),
            _ => return Err(Error::new("R010", name)),
        }
        Ok(Value::Unit)
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        self.written.lock().unwrap().len()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.written.lock().unwrap().truncate(savepoint);
        Ok(())
    }
    fn commit(&self) -> Result<Vec<tanda_core::Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _: &str) {}
}

#[test]
fn only_the_host_gives_access() {
    let program =
        load("needs write\nfn save(n: Int) { write(f\"{n}\", \"\"); if n == 2 { fail(\"two\") } write(f\"{n}+\", \"\"); print(n); }");
    assert_eq!(program.needs().len(), 1);
    let save = program.function("save", "fn(Int)").unwrap();
    let mut caller = caller(&program);
    assert_eq!(message(caller.call(&save, [int(1)], &Nothing)), "R011 write is not allowed here");

    let files = Files::default();
    for n in 1..=3 {
        assert_eq!(caller.call(&save, [int(n)], &files).is_ok(), n != 2);
    }
    assert_eq!(*files.written.lock().unwrap(), ["1", "1+", "3", "3+"], "a failed call leaves nothing in the host");

    // A host that panics does not break the caller.
    let broken = Files { panics: true, ..Files::default() };
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| caller.call(&save, [int(1)], &broken)));
    assert!(panic.is_err());
    assert_eq!(caller.call(&save, [int(1)], &files), Ok(Value::Unit));
}

/// The time of a game or a test: each look at it is a quarter of a second later.
struct Quarters(std::sync::atomic::AtomicU32);

impl Host for Quarters {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        match name {
            "clock" => Ok(Value::Float(f64::from(self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst)) / 4.0)),
            _ => Nothing.call(name, args, types),
        }
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        Nothing.declare(needs)
    }
    fn savepoint(&self) -> usize {
        Nothing.savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        Nothing.rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<tanda_core::Change>, Error> {
        Nothing.commit()
    }
    fn print(&self, line: &str) {
        Nothing.print(line)
    }
}

#[test]
fn the_host_gives_the_time() {
    let program = load("fn took() -> Float { let start = clock(); clock() - start }");
    let took = program.function("took", "fn() -> Float").unwrap();
    let mut caller = caller(&program);
    assert_eq!(caller.call(&took, [], &Quarters(Default::default())), Ok(Value::Float(0.25)));
    assert_eq!(message(caller.call(&took, [], &Nothing)), "R011 clock is not allowed here");
}

#[test]
fn a_call_stays_on_its_thread() {
    let program = load(
        "fn slow(n: Int) -> Int { print(n); let mut left = 20000; while left > 0 { left -= 1; } n * 2 }
fn all(n: Int) -> [Int] { (0..n).par_map(slow) }
(0..8).par_map(slow)",
    );
    let threads = Mutex::new(HashSet::new());
    let lines = AtomicUsize::new(0);
    let host = Prints(|_: &str| {
        threads.lock().unwrap().insert(std::thread::current().id());
        lines.fetch_add(1, Ordering::Relaxed);
    });
    let mut caller = caller(&program);
    let all = program.function("all", "fn(Int) -> [Int]").unwrap();
    assert_eq!(caller.call(&all, [int(4)], &host), Ok(ints(&[0, 2, 4, 6])));
    assert_eq!(caller.run(&host), Ok(ints(&[0, 2, 4, 6, 8, 10, 12, 14])));
    assert_eq!(lines.load(Ordering::Relaxed), 12);
    assert_eq!(*threads.lock().unwrap(), HashSet::from([std::thread::current().id()]));
}

/// Each thread has a caller of its own, and all share the program.
#[test]
fn several_threads_share_a_program() {
    let program = load("const WORDS: [Str] = [\"a\", \"b\"];\nfn f(n: Int) -> Str { WORDS.map(|w| w.repeat(n)).join(\"\") }");
    let f = program.function("f", "fn(Int) -> Str").unwrap();
    std::thread::scope(|scope| {
        for n in 1..5 {
            let (mut caller, f) = (caller(&program), f.clone());
            let work = move || {
                for _ in 0..200 {
                    assert_eq!(caller.call(&f, [int(n)], &Nothing), Ok(Value::str("a".repeat(n as usize) + &"b".repeat(n as usize))));
                }
            };
            std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, work).unwrap();
        }
    });
}

/// Types so deep that a value of them would need more stack than was promised are refused when the program is loaded.
#[test]
fn types_that_are_too_deep_are_refused() {
    let nested = |levels: usize| {
        let more: String = (1..levels).map(|i| format!("struct S{i} {{ s: S{} }}\n", i - 1)).collect();
        format!("struct S0 {{ n: Int }}\n{more}fn f(s: S{}) {{ }}", levels - 1)
    };
    assert!(Program::load(&nested(64)).is_ok());
    let errors = Program::load(&nested(65)).map(|_| ()).unwrap_err();
    assert_eq!((errors[0].code, &*errors[0].msg), ("R009", "a type with more than 64 levels inside of each other"));
    // Twice in each struct: looking at each of them once is enough.
    let twice: String = (1..60).map(|i| format!("struct T{i} {{ a: T{0}, b: T{0} }}\n", i - 1)).collect();
    assert!(Program::load(&format!("struct T0 {{ n: Int }}\n{twice}fn f(t: T59) {{ }}")).is_ok());
}

#[test]
fn a_program_of_several_files() {
    let mut files = |path: &str| match path {
        "lib/a.tanda" => Some("use \"b.tanda\";\nfn half(n: Int) -> Int\n  requires n % TWO == 0\n{ n / TWO }".to_string()),
        "lib/b.tanda" => Some("const TWO = 2;".to_string()),
        _ => None,
    };
    let mut sources = Sources::new("use \"lib/a.tanda\";\nfn quarter(n: Int) -> Int { half(half(n)) }");
    let program = Program::load_with(&mut sources, &mut files).unwrap_or_else(|e| panic!("{}", sources.render(&e[0])));
    let quarter = program.function("quarter", "fn(Int) -> Int").unwrap();
    let mut caller = caller(&program);
    assert_eq!(caller.call(&quarter, [int(12)], &Nothing), Ok(int(3)));
    let error = caller.call(&quarter, [int(6)], &Nothing).unwrap_err();
    let span = error.span.unwrap();
    assert_eq!((error.code, sources.other(span), sources.place(span)), ("R006", Some("lib/a.tanda"), (3, 12)));

    let mut sources = Sources::new("use \"lib/c.tanda\";");
    let errors = Program::load_with(&mut sources, &mut files).map(|_| ()).unwrap_err();
    assert_eq!(sources.render(&errors[0]), "P010 1:5 there is no file \"lib/c.tanda\"");
    // Nobody gave any
    let errors = Program::load("use \"lib/a.tanda\";").map(|_| ()).unwrap_err();
    assert_eq!((errors.len(), errors[0].code), (1, "P010"));
}

/// Has one kind of thing that stays open, as a program that embeds Tanda would add it.
struct Opens(tanda_core::open::Table);
struct Nobody;
impl tanda_core::open::Thing for Nobody {}

impl Host for Opens {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        match name {
            "open.close" => Ok(self.0.close(&args[0]).map_or(Value::Unit, |()| Value::Unit)),
            _ => Nothing.call(name, args, types),
        }
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        Nothing.declare(needs)
    }
    fn savepoint(&self) -> usize {
        0
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        Ok(())
    }
    fn commit(&self) -> Result<Vec<tanda_core::Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _: &str) {}
}

#[test]
fn what_is_open_goes_in_and_out() {
    let program = load("fn same(s: Tcp) -> [Tcp] { [s, s].unique() }\nfn done(s: Tcp) { s.close() }");
    let same = program.function("same", "fn(Tcp) -> [Tcp]").unwrap();
    let done = program.function("done", "fn(Tcp)").unwrap();
    let host = Opens(tanda_core::open::Table::new(9));
    let (value, other) = (host.0.add("Tcp", Nobody).unwrap(), host.0.add("Udp", Nobody).unwrap());
    let mut caller = caller(&program);
    assert_eq!(caller.call(&same, [value.clone()], &host), Ok(Value::list(vec![value.clone()])));
    assert_eq!(host.0.len(), 2, "it stays open from one call to the next");
    assert_eq!(caller.call(&done, [value.clone()], &host), Ok(Value::Unit));
    assert_eq!(host.0.len(), 1);
    assert_eq!(message(caller.call(&done, [other], &host)), "R004 argument 1 of done: expected Tcp, found Udp");
    // A host that has no such things
    assert_eq!(message(caller.call(&done, [value], &Nothing)), "R011 open.close is not allowed here");
}

#[test]
fn a_caller_gives_every_parameter() {
    let program = load("const N = 2;\nfn f(a: Int, b: Int = N, c: [Int] = [7]) -> Int { a + b + c[0] }\nfn g() -> Int { f(1) }");
    assert!(message(program.function("f", "fn(Int) -> Int")).contains("f is fn(Int, Int, [Int]) -> Int"));
    let f = program.function("f", "fn(Int, Int, [Int]) -> Int").unwrap();
    let g = program.function("g", "fn() -> Int").unwrap();
    let mut caller = caller(&program);
    assert_eq!(caller.call(&g, [], &Nothing).unwrap(), int(10));
    assert_eq!(caller.call(&f, [int(1), int(5), ints(&[4])], &Nothing).unwrap(), int(10));
    assert!(caller.call(&f, [int(1)], &Nothing).is_err());
}

/// A step costs the same in whatever file it is, and what passes a limit is told in the file where it is.
#[test]
fn steps_and_places_in_a_file_that_is_used() {
    let library = "const PART = \"ab\";\nfn long(n: Int) -> Str {\n  let t = PART.repeat(n * 1024);\n  \"a\" + t + t\n}";
    let own = "fn twice(n: Int) -> Int { (long(n) + long(n)).len() }";
    let source = format!("use \"lib/a.tanda\";\n{own}");
    let mut sources = Sources::new(&source);
    let mut files = |path: &str| (path == "lib/a.tanda").then(|| library.to_string());
    let several = Program::load_with(&mut sources, &mut files).unwrap_or_else(|e| panic!("{}", sources.render(&e[0])));
    let one = load(&format!("{library}\n{own}"));
    let run = |program: &Program, steps: u64| {
        let twice = program.function("twice", "fn(Int) -> Int").unwrap();
        let mut caller = Caller::new(program, Limits { steps, ..Limits::default() });
        (caller.call(&twice, [int(10)], &Nothing), caller.steps())
    };
    let all = run(&one, u64::MAX);
    assert_eq!(all.0, Ok(int(2 * 40961)));
    assert_eq!(run(&several, u64::MAX), all);
    // The call, the 20 of repeat, and the first chain with 40, which is on line 4
    for steps in [21, 60] {
        let (end, used) = run(&several, steps);
        let error = end.unwrap_err();
        let span = error.span.unwrap();
        assert_eq!((error.msg.as_str(), used), (format!("more than {steps} steps").as_str(), steps));
        assert_eq!((sources.other(span), sources.place(span)), (Some("lib/a.tanda"), (4, 3)));
    }
    // Taking in a file is no step.
    let mut caller = caller(&several);
    assert_eq!((caller.run(&Nothing), caller.steps()), (Ok(Value::Unit), 0));
}
