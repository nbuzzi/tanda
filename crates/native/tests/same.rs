//! Every program in the cases of the command, in the interpreter, in the interpreter of the IR and as code of the processor: the same value
//! or error, the same place, the same output, the same changes and the same number of steps.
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
            let steps = name.split_once("--steps ").map_or(u64::MAX, |(_, n)| n.parse().unwrap());
            if let Some(program) = checked(code) {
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
let json = {"rows": rows.to_json(), "n": add(1)};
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
            let options = Options { engine, checks: Checks { keep: true, fail_at: Some(n) } };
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
