//! Every program that this repository shows somewhere: the cases of the command, the examples of the guide and of the website, and the
//! solutions of the benchmarks. Each one runs in the interpreter and as IR, each time in a new copy of the project, with the real host.
mod common;
use common::*;
use std::path::{Path, PathBuf};
use tanda_core::{hir, Host};
use tanda_host::{Allow, LocalHost, Options};
use tanda_lower::Lowered;
use tanda_vm::Limits;

/// The project of the cases, as `crates/cli/tests/binary/main.rs` makes it
const FILES: &[(&str, &str)] = &[
    ("sizes.csv", "name,size,owner\na,5000,ann\nb,10,\nc,7000,\n"),
    ("src/a.rs", "const MAX: u32 = 5;\nfn one() { old_name() }\n"),
    ("src/b.rs", "fn two() { old_name() }\n"),
    ("src/lib.rs", "const MAX: Int = 5;\n"),
    ("servers.json", r#"[{"host":"x","port":80},{"host":"y","port":81,"tags":["t"],"extra":1}]"#),
    ("config.json", r#"{"server":{"port":8080},"hosts":["h1","h2"]}"#),
    ("deps.json", r#"[{"name":"big","size":2000},{"name":"small","size":1},{"name":"huge","size":9000,"tag":"x"}]"#),
    ("a.json", r#"{"server":{"port":81}}"#),
    ("b.json", "not json"),
];

struct Program {
    name: String,
    options: Vec<String>,
    code: String,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn all_files(from: &Path, ending: &[&str], out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(from).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if path.is_dir() && !matches!(&*name, "node_modules" | "target" | ".git") {
            all_files(&path, ending, out);
        } else if ending.iter().any(|e| name.ends_with(e)) {
            out.push(path);
        }
    }
}

fn cases() -> Vec<Program> {
    let mut files = vec![];
    all_files(&root().join("crates/cli/tests/binary/cases"), &[".txt"], &mut files);
    let mut out = vec![];
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
        for part in text.strip_prefix("=== ").unwrap().split("\n=== ") {
            let (head, rest) = part.split_once('\n').unwrap();
            let (name, options) = head.split_once(" | ").unwrap_or((head, ""));
            let end = (0..10).find_map(|code| rest.find(&format!("\n--- {code}\n")));
            let code = &rest[..end.unwrap_or(rest.len())];
            out.push(Program {
                name: name.into(),
                options: options.split_whitespace().map(String::from).collect(),
                code: code.trim_end().into(),
            });
        }
    }
    out
}

/// What stands between lines that begin with three backticks and `tanda`
fn examples() -> Vec<Program> {
    let mut files = vec![root().join("GUIDE.md"), root().join("README.md"), root().join("SPEC.md")];
    all_files(&root().join("site/src/content"), &[".md", ".mdx"], &mut files);
    all_files(&root().join("docs"), &[".md"], &mut files);
    let mut out = vec![];
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
        for (i, part) in text.split("\n```tanda").skip(1).chain(text.split("\n```rust").skip(1)).enumerate() {
            let code = part.split_once('\n').map_or("", |(_, rest)| rest).split("\n```").next().unwrap_or("");
            out.push(Program { name: format!("{} {i}", file.display()), options: vec![], code: code.into() });
        }
    }
    out
}

fn solutions() -> Vec<Program> {
    let mut files = vec![];
    all_files(&root().join("bench/agents"), &[".tanda"], &mut files);
    all_files(&root().join("crates/syntax"), &[".tanda"], &mut files);
    files.iter().map(|f| Program { name: f.display().to_string(), options: vec![], code: std::fs::read_to_string(f).unwrap() }).collect()
}

/// The lines of a log have the time of day, so they do not stand with those that are compared.
fn options(program: &Program, dir: &Path) -> (Options, Limits) {
    let (mut options, mut limits) = (Options { root: dir.into(), log_stderr: true, ..Options::default() }, Limits::default());
    let mut words = program.options.iter();
    while let Some(word) = words.next() {
        let (name, value) = word.split_once('=').unwrap_or((word, ""));
        let allow = || if value.is_empty() { Allow::All } else { Allow::These(value.split(',').map(String::from).collect()) };
        match name {
            "--allow-exec" => options.exec = allow(),
            "--allow-net" => options.net = allow(),
            "--allow-env" => options.env = allow(),
            "--read-only" => options.read_only = true,
            "--plan" => options.plan = true,
            // The host ends what waits, and the machine what computes.
            "--seconds" => {
                limits.seconds = Some(words.next().unwrap().parse().unwrap());
                options.seconds = limits.seconds;
            }
            "--steps" => limits.steps = words.next().unwrap().parse().unwrap(),
            _ => {}
        }
    }
    (options, limits)
}

/// The value or the error, the steps, what was printed, and the changes
fn run_in(
    program: &Program,
    tree: &hir::Program,
    main: Option<usize>,
    code: Option<&Lowered>,
    limit: Option<&dyn Fn(&mut Limits)>,
) -> (Out, Vec<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in FILES {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(dir.path().join("binary.dat"), [0, 159, 146, 150]).unwrap();
    let (options, mut limits) = options(program, dir.path());
    if let Some(limit) = limit {
        limit(&mut limits);
    }
    let host = LocalHost::new(options).unwrap();
    let result = &main.map_or(&tree.main, |i| &tree.tests[i].1).result;
    let mut out = match (host.declare(&tree.needs), code, main) {
        (Err(error), ..) => Out { end: Err(error), steps: 0 },
        (Ok(()), Some(code), _) => run(code, result, &host, &limits),
        (Ok(()), None, None) => interpreted(tree, &host, &limits),
        (Ok(()), None, Some(i)) => {
            let end = tanda_vm::run_test(tree, i, &host, &limits);
            Out { end: end.map(|()| "()".into()), steps: 0 }
        }
    };
    if main.is_some() || out.end.as_ref().is_err_and(|e| e.msg.contains("it took more than")) {
        // Nobody counted, or how far it got depends on the computer.
        out.steps = 0;
    }
    if main.is_some() && out.end.is_ok() {
        out.end = Ok("()".into());
    }
    let place = dir.path().display().to_string();
    // Writing them takes most of the time, so once is enough.
    let changes = if out.end.is_ok() && limit.is_none() { format!("{:?}", host.commit()) } else { String::new() };
    (out, host.printed(), changes.replace(&place, "PROJECT"))
}

fn compare(programs: Vec<Program>) {
    std::env::set_var("TANDA_TEST_VALUE", "set");
    let (mut ran, mut wrong) = (0, vec![]);
    for program in &programs {
        let result = std::panic::catch_unwind(|| {
            deep(|| {
                let tree = checked(&program.code).filter(tanda_lower::can_run)?;
                let mains = std::iter::once(None).chain((0..tree.tests.len()).map(Some));
                let mut differs = String::new();
                for main in mains {
                    let code = lowered(&tree, main.map_or(&tree.main, |i| &tree.tests[i].1));
                    let mut both = |limit: Option<&dyn Fn(&mut Limits)>| {
                        let (want, found) = (run_in(program, &tree, main, None, limit), run_in(program, &tree, main, Some(&code), limit));
                        if want != found && differs.is_empty() {
                            differs = format!("expected {want:?}\nfound    {found:?}");
                        }
                        want.0.steps
                    };
                    let steps = both(None);
                    // Every place where the program may have to stop
                    for part in [1, 2, 3, 5, 8] {
                        both(Some(&|limits| limits.steps = steps.saturating_sub(1) * part / 8));
                    }
                    for few in 0..4 {
                        both(Some(&|limits| limits.depth = few));
                        // One of them has two items in an Option, where nobody looks until it is taken out.
                        both(Some(&|limits| limits.items = few + 2));
                    }
                }
                Some(differs)
            })
        });
        match result {
            Ok(None) => {}
            Ok(Some(differs)) => {
                ran += 1;
                if !differs.is_empty() {
                    wrong.push(format!("=== {}\n{}\n{differs}", program.name, program.code));
                }
            }
            Err(panic) => {
                let text = panic.downcast_ref::<String>().cloned().unwrap_or_default();
                let first: String = text.lines().take(4).collect::<Vec<_>>().join("\n");
                wrong.push(format!("=== {}\n{}\n{first}", program.name, program.code));
            }
        }
    }
    println!("{ran} of {} programs ran", programs.len());
    assert!(ran > programs.len() / 3, "only {ran} of {} programs were accepted", programs.len());
    assert!(wrong.is_empty(), "{} of {ran}\n{}", wrong.len(), wrong.join("\n\n"));
}

/// The examples of docs/steps.md: each line stands after the same beginning.
fn counted() -> Vec<Program> {
    let text = std::fs::read_to_string(root().join("docs/steps.md")).unwrap().replace("\r\n", "\n");
    let part = |name: &str| text.split(&format!("```rust {name}\n")).nth(1).unwrap().split("\n```").next().unwrap().to_string();
    let (data, lines) = (part("data"), part("counted"));
    let lines = lines.lines().filter(|line| !line.is_empty() && !line.starts_with("//"));
    // Native code cannot call a C library, so only the lines that call one keep its declarations.
    let (before, rest) = data.split_once("extern ").unwrap();
    let library: Vec<&str> = before.lines().filter(|line| line.starts_with("needs lib")).collect();
    assert!(!library.is_empty(), "docs/steps.md declares its library before `extern`");
    let without = rest.split_once("\n}\n").unwrap().1;
    lines
        .map(|line| {
            let calls = line.contains("seen(") || line.contains("mix(");
            let data = if calls { &data } else { without };
            Program { name: line.into(), options: vec![], code: format!("{data}\n{line}") }
        })
        .collect()
}

#[test]
fn examples_of_steps() {
    compare(counted());
}

#[test]
fn cases_of_the_command() {
    compare(cases());
}

#[test]
fn examples_of_the_documentation() {
    compare(examples());
}

#[test]
fn solutions_of_the_benchmark() {
    compare(solutions());
}
