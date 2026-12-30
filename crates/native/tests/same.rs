//! Every program in the cases of the command, in the interpreter, in the interpreter of the IR and as code of the processor: the same value
//! or error, the same place, the same output, the same changes and the same number of steps. With `TANDA_CLANG` set to the full path of a
//! `clang`, also as code that LLVM makes.
//!
//! In a debug build each native run also ends with an error when a block is left, freed twice or used after it was freed.
use std::path::Path;
use tanda_core::{hir, Host};
use tanda_host::{LocalHost, Options as Allowed};
use tanda_native::{run, Checks, Engine, Limits, Options, Start};

/// The programs of the files in `crates/cli/tests/binary/cases` that the checker accepts, with their names
/// and their limit of steps.
fn programs() -> Vec<(String, hir::Program, u64)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cli/tests/binary/cases");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).collect();
    files.sort();
    let mut out = vec![];
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
        for part in text.strip_prefix("=== ").unwrap().split("\n=== ") {
            let (name, rest) = part.split_once('\n').unwrap();
            let code = &rest[..rest.find("\n--- ").unwrap()];
            // Programs that never end are for the test of the command, which gives them a second.
            if name.contains("--seconds") {
                continue;
            }
            // Routes and `Shared` only run in the machine: the command does not make native code of such a program.
            if code.contains("web_ask(") || code.contains("shared(") {
                continue;
            }
            let steps = name.split_once("--steps ").map_or(u64::MAX, |(_, n)| n.parse().unwrap());
            if let Some(program) = checked(code).filter(tanda_native::can_run) {
                out.push((format!("{} {name}", file.file_name().unwrap().display()), program, steps));
            }
        }
    }
    assert!(out.len() > 100, "only {} programs", out.len());
    out
}

fn checked(code: &str) -> Option<hir::Program> {
    tanda_check::check(&tanda_syntax::parse(code).ok()?, code).ok()
}

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("sizes.csv", "name,size,owner\na,5000,ann\nb,10,\nc,7000,\n"),
        ("src/a.rs", "const MAX: u32 = 5;\nfn one() { old_name() }\n"),
        ("src/b.rs", "fn two() { old_name() }\n"),
        ("config.json", r#"{"server":{"port":8080},"hosts":["h1","h2"]}"#),
        ("deps.json", r#"[{"name":"big","size":2000},{"name":"small","size":1},{"name":"huge","size":9000,"tag":"x"}]"#),
    ] {
        std::fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.path().join(path), text).unwrap();
    }
    dir
}

/// Everything that can be seen of a run, as text. Nothing is written.
fn seen(root: &Path, program: &hir::Program, steps: u64, engine: Option<Engine>) -> (String, u64) {
    let host = LocalHost::new(Allowed { root: root.into(), plan: true, ..Allowed::default() }).unwrap();
    let mut out = String::new();
    let mut counted = 0;
    let mut all = vec![(Start::Main, None)];
    all.extend((0..program.tests.len()).map(|i| (Start::Test(i), Some(i))));
    for (start, test) in all {
        let limits = tanda_vm::Limits { steps, ..tanda_vm::Limits::default() };
        let end = host.declare(&program.needs).map(|()| match (engine, test) {
            (Some(engine), _) => {
                let ours = Limits { steps, ..Limits::default() };
                run(program, start, &host, &ours, &Options { engine, ..Options::default() })
            }
            (None, None) => tanda_vm::run_counted(program, &host, &limits),
            (None, Some(i)) => {
                // As a program of its own, which also tells the steps
                let alone = hir::Program { main: program.tests[i].1.clone(), ..program.clone() };
                tanda_vm::run_counted(&alone, &host, &limits)
            }
        });
        if let Ok((_, steps)) = &end {
            counted += steps;
        }
        let changes = host.commit().map(|changes| changes.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>());
        out += &format!("{end:?}\n{:?}\n{changes:?}\n", host.printed());
        let _ = host.rollback(0);
    }
    (out, counted)
}

fn engines() -> Vec<Engine> {
    let mut engines = vec![Engine::Interpreter];
    if cfg!(target_arch = "x86_64") {
        engines.push(Engine::Machine);
    }
    if tanda_native::llvm::SUPPORTED && std::env::var_os(tanda_native::llvm::CLANG).is_some() {
        engines.push(Engine::Llvm);
    }
    engines
}

#[test]
fn all_cases() {
    let dir = project();
    let mut wrong = String::new();
    for (name, program, most) in programs() {
        let (want, steps) = seen(dir.path(), &program, most, None);
        // The time and what the system says differ from run to run.
        let same = |found: &str| found == want || seen(dir.path(), &program, most, None).0 != want;
        for engine in engines() {
            let (found, _) = seen(dir.path(), &program, most, Some(engine));
            if !same(&found) {
                wrong += &format!("=== {name}, {engine:?}\n{want}--- found\n{found}\n");
                continue;
            }
            // The budget ends at the same place.
            for steps in [steps, steps.saturating_sub(1), steps / 2, 1] {
                let (want, _) = seen(dir.path(), &program, steps, None);
                let (found, _) = seen(dir.path(), &program, steps, Some(engine));
                if !same(&found) && found != want {
                    wrong += &format!("=== {name}, {engine:?}, with {steps} steps\n{want}--- found\n{found}\n");
                    break;
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

const BUSY: &str = r#"
struct Row { name: Str, tags: [Str], at: Option<(Int, Str)> }
enum Shape { Dot, Named(Str, [Int]), Wide(Float, Float, Row) }
fn make(i: Int) -> Row { Row { name: f"row {i}", tags: ["a", f"{i}"], at: if i % 2 == 0 { Some((i, "even")) } else { None } } }
let mut rows: [Row] = [];
for i in 0..6 { rows.push(make(i)); }
let mut seen: {Str: [Int]} = {};
for r in rows { seen[r.name] = r.tags.map(|t| t.len()); }
let shapes = [Shape::Dot, Shape::Named("n", [1, 2]), Shape::Wide(1.0, 2.0, rows[1])];
let names = shapes.map(|s| match s { Shape::Dot => "dot", Shape::Named(n, xs) => n + f"{xs}", Shape::Wide(_, _, r) => r.name });
let caught = try { rows.map(|r| r.at?.0) };
let add = |x: Int| x + rows.len();
let json: Json = {"rows": rows, "n": add(1)};
f"{names} {caught:?} {seen} {json}".split(" ").sort_by(|w| w.len()).join("|")
"#;

/// Without memory from any request on, the run ends with one error, and nothing is worse.
#[test]
#[cfg(debug_assertions)]
fn memory_ends_anywhere() {
    let program = checked(BUSY).expect("a good program");
    let dir = project();
    let host = LocalHost::new(Allowed { root: dir.path().into(), ..Allowed::default() }).unwrap();
    for engine in engines() {
        for n in 1.. {
            let options = Options { engine, checks: Checks { keep: true, fail_at: Some(n) }, ..Options::default() };
            match run(&program, Start::Main, &host, &Limits::default(), &options).0 {
                Ok(value) => {
                    assert_eq!(Ok(value), tanda_vm::run(&program, &host, &tanda_vm::Limits::default()));
                    assert!(n > 50, "{n} requests");
                    break;
                }
                Err(error) => assert_eq!(error.to_string(), "R009 there is no more memory", "request {n}, {engine:?}"),
            }
        }
    }
}

/// So that a call that is too deep is an error and not the end of the process
#[test]
fn deep_calls() {
    let code =
        "fn down(n: Int, a: Str) -> Int { let b = a + \"x\"; if n == 0 { b.len() } else { down(n - 1, b) + 1 } } down(100000000, \"\")";
    let program = checked(code).unwrap();
    let host = LocalHost::new(Allowed { root: project().path().into(), ..Allowed::default() });
    let host = host.unwrap_or_else(|_| LocalHost::new(Allowed::default()).unwrap());
    for depth in [1000, 100_000_000] {
        let limits = Limits { depth, bytes: 20 << 20, ..Limits::default() };
        for engine in engines() {
            let end = run(&program, Start::Main, &host, &limits, &Options { engine, ..Options::default() }).0;
            let error = end.unwrap_err();
            assert_eq!(error.code, "R009");
            if depth == 1000 {
                assert_eq!(error.msg, "more than 1000 calls inside of each other");
            }
            if engine == Engine::Interpreter {
                break;
            }
        }
    }
}

/// Where values change their form, or are the largest or deepest that there may be
#[test]
fn edges() {
    let dir = project();
    let wide = "let w = (1, \"b\", 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, [17], true);";
    for code in [
        "fn one(x: Int) -> Int { x + 1 } let m = {\"f\": one}; (m, one, |x: Int| x)",
        "let k = 5; let m = {\"f\": |x: Int| x + k}; let g = m; (m[\"f\"])(1) + (g[\"f\"])(2)",
        "let mut f = |x: Int| x; for i in 0..3000 { let g = f; f = |x: Int| x + i + g(0) * 0; } 1",
        "let mut j: Json = 1; for i in 0..255 { j = [j]; } let mut o: Json = {\"a\": 1}; o.a = j; o.to_json().len()",
        "let mut j: Json = 1; for i in 0..256 { j = [j]; } let mut o: Json = {\"a\": 1}; o.a = j; 1",
        "let mut j: Json = 1; for i in 0..300 { j = [j]; } 1",
        "let mut m: {Str: {Int: [(Str, Int)]}} = {}; m[\"a\"] = {1: [(\"x\", 1)]}; let old = m; m[\"a\"][1][0].1 += 5; m[\"a\"][1].push((\"y\", 2)); m[\"a\"][2][0].1 = 3; (old, m)",
        "let mut m: {Str: {Int: [(Str, Int)]}} = {}; m[\"a\"] = {1: [(\"x\", 1)]}; let old = m; m[\"a\"][1][0].1 += 5; m[\"a\"][1].push((\"y\", 2)); (old, m)",
        &format!("{wide} let mut v = w; v.0 += 1; v.16.push(1); v.1 += \"c\"; let l = [w, v, w]; (l.contains(v), l.index_of(v), l.sort_by(|x| -x.0), Some(v), l == l, l[0] < l[1])"),
        &format!("{wide} fn f(a: Option<Int>) -> Result<Int, Str> {{ Ok(a?) }} let m = {{1: w}}; for (k, v) in m {{ print(v.1); }} for p in m {{ print(p.1); }} (m[1], m.get(2), m.get(1))"),
        "[0.0, -0.0, 1.0 / 0.0, 0.0 / 0.0, -(0.0 / 0.0), 1.5].sort_by(|x| x).map(|x| f\"{x} {x:.2}\")",
        "let n = 0.0 / 0.0; ([n] == [n], [n] < [n], [1.0, n] < [2.0, n], n == n, [n].contains(n))",
        "let x = [(), ()]; (x.len(), x == [(), ()], x + [()], x.map(|u| 1))",
        "let a: Option<Option<Str>> = Some(None); let b: Option<Option<Str>> = None; let c: Option<()> = Some(()); (a == b, a.is_some(), b.is_some(), c.is_some(), [a, b, Some(Some(\"\"))])",
        "let s = \"añ日😀\"; (s.len(), s[1..3], s[2..], s.chars(), s.find(\"日\"), s[1..9])",
        "let s = \"añ日😀\"; let mut o = \"\"; for c in s { o = c + o; } o + o[0..1]",
        "9223372036854775807.pow(2)",
        "let j = r#\"{\"a\": [1, 2.5, null, \"x\"]}\"#.json(); for x in j.a { print(x); } for x in j { print(x); }",
        "let r = try { let xs = [1, 2]; let s = f\"{xs}\"; [s, \"b\"].map(|t| t.int()) }; r",
        "let mut xs = 0..5000; let t = xs.map(|x| f\"{x}\").join(\",\"); (t.len(), t.sha256(), t.split(\",\").map(|x| x.int()).sum())",
        "needs write(\"new\"); write(\"new/a.txt\", \"one\\ntwo\"); let r = try { write(\"new/b.txt\", \"x\"); fail(\"no\") }; (r, exists(\"new/b.txt\"), read(\"new/a.txt\").lines())",
        "[3, 1, 2].par_map(|x| if x == 1 { fail(\"one\") } else { x })",
    ] {
        let program = checked(code).unwrap_or_else(|| panic!("{:?}", tanda_check::check(&tanda_syntax::parse(code).unwrap(), code).err()));
        let (want, steps) = seen(dir.path(), &program, u64::MAX, None);
        for engine in engines() {
            assert_eq!(seen(dir.path(), &program, u64::MAX, Some(engine)), (want.clone(), steps), "{code}");
        }
    }
}
