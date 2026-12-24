//! Every program that this repository shows somewhere: the cases of the command, the examples of the guide and of the website, and the
//! solutions of the benchmarks. Each one runs in the interpreter and as IR, each time in a new copy of the project, with the real host.
mod common;
use common::*;
use std::path::{Path, PathBuf};
use tanda_core::Host;
use tanda_host::{Allow, LocalHost, Options};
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

fn options(program: &Program, dir: &Path) -> (Options, Limits) {
    let (mut options, mut limits) = (Options { root: dir.into(), ..Options::default() }, Limits::default());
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
            "--seconds" => limits.seconds = words.next().unwrap().parse().unwrap(),
            "--steps" => limits.steps = words.next().unwrap().parse().unwrap(),
            _ => {}
        }
    }
    (options, limits)
}

/// The value or the error, the steps, what was printed, and the changes
fn run(
    program: &Program,
    tree: &tanda_core::hir::Program,
    main: Option<usize>,
    native_code: bool,
    limit: &dyn Fn(&mut Limits),
) -> (Out, Vec<String>, String) {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in FILES {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(dir.path().join("binary.dat"), [0, 159, 146, 150]).unwrap();
    let (options, mut limits) = options(program, dir.path());
    limit(&mut limits);
    let host = LocalHost::new(options).unwrap();
    let mut out = match (host.declare(&tree.needs), main) {
        (Err(error), _) => Out { end: Err(error), steps: 0 },
        (Ok(()), None) if native_code => native(tree, &tree.main, &host, &limits),
        (Ok(()), None) => interpreted(tree, &host, &limits),
        (Ok(()), Some(i)) if native_code => native(tree, &tree.tests[i].1, &host, &limits),
        (Ok(()), Some(i)) => {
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
    let changes = if out.end.is_ok() { format!("{:?}", host.commit()) } else { String::new() };
    (out, host.printed(), changes.replace(&place, "PROJECT"))
}

fn compare(programs: Vec<Program>) {
    std::env::set_var("TANDA_TEST_VALUE", "set");
    let (mut ran, mut wrong) = (0, vec![]);
    for program in &programs {
        let result = std::panic::catch_unwind(|| {
            deep(|| {
                let tree = checked(&program.code)?;
                let mains = std::iter::once(None).chain((0..tree.tests.len()).map(Some));
                let mut differs = String::new();
                for main in mains {
                    let mut both = |limit: &dyn Fn(&mut Limits)| {
                        let (want, found) = (run(program, &tree, main, false, limit), run(program, &tree, main, true, limit));
                        if want != found && differs.is_empty() {
                            differs = format!("expected {want:?}\nfound    {found:?}");
                        }
                        want.0.steps
                    };
                    let steps = both(&|_| {});
                    // Every place where the program may have to stop
                    for part in [1, 2, 3, 5, 8] {
                        both(&|limits| limits.steps = steps.saturating_sub(1) * part / 8);
                    }
                    for few in 0..4 {
                        both(&|limits| limits.depth = few);
                        // One of them has two items in an Option, where nobody looks until it is taken out.
                        both(&|limits| limits.items = few + 2);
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
