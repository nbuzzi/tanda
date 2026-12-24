//! The programs of `crates/cli/tests/binary/cases`, each in two copies of a project.
use crate::{checked, lowered, native, roomy, same_as};
use std::path::Path;
use tanda_core::{Host, Value};
use tanda_host::{Allow, LocalHost, Options};
use tanda_lower::What;
use tanda_vm::Limits;

/// As in `crates/cli/tests/binary/main.rs`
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

fn project(root: &Path) {
    for (path, text) in FILES {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(root.join("binary.dat"), [0, 159, 146, 150]).unwrap();
}

/// Each program with its name and options
fn read(text: &str) -> Vec<(String, String, String)> {
    let text = text.replace("\r\n", "\n");
    let parts = text.strip_prefix("=== ").expect("a file begins with a case").split("\n=== ");
    let case = |part: &str| {
        let (head, rest) = part.split_once('\n').expect("a program");
        let (name, options) = head.split_once(" | ").unwrap_or((head, ""));
        let end = (0..10).find_map(|code| rest.find(&format!("\n--- {code}\n"))).unwrap_or(rest.len());
        (name.to_string(), options.to_string(), rest[..end].trim_end().to_string())
    };
    parts.map(case).collect()
}

fn limits(options: &str) -> Limits {
    let mut limits = Limits::default();
    let mut words = options.split_whitespace();
    while let Some(word) = words.next() {
        match word {
            "--steps" => limits.steps = words.next().unwrap().parse().unwrap(),
            "--seconds" => limits.seconds = words.next().unwrap().parse().unwrap(),
            _ => {}
        }
    }
    limits
}

fn host(root: &Path, options: &str) -> LocalHost {
    let allow = |word: &str| if options.contains(word) { Allow::All } else { Allow::Nothing };
    LocalHost::new(Options {
        root: root.to_path_buf(),
        read_only: options.contains("--read-only"),
        plan: options.contains("--plan"),
        exec: allow("--allow-exec"),
        env: allow("--allow-env"),
        net: allow("--allow-net"),
        ..Options::default()
    })
    .unwrap()
}

#[test]
fn the_cases_of_the_command() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cli/tests/binary/cases");
    let (mut wrong, mut ran, mut refused, mut timed) = (vec![], 0, 0, 0);
    roomy(|| {
        let mut files: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|f| f.unwrap().path()).collect();
        files.sort();
        for path in files {
            for (name, options, code) in read(&std::fs::read_to_string(&path).unwrap()) {
                let Ok(program) = checked(&code) else {
                    refused += 1;
                    continue;
                };
                // How long it takes until the clock is looked at is no matter of the lowering, and the steps are not the same twice.
                if options.contains("--seconds") {
                    timed += 1;
                    continue;
                }
                let told = |e: String| format!("=== {name}\n{code}\n{e}\n");
                let limits = limits(&options);
                let mine = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lowered(&program))) {
                    Ok(Ok(mine)) => mine,
                    Ok(Err(e)) => {
                        wrong.push(told(e));
                        continue;
                    }
                    Err(p) => {
                        wrong.push(told(format!("lowering fell over: {}", crate::words(p))));
                        continue;
                    }
                };
                ran += 1;
                let dirs = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
                dirs.iter().for_each(|d| project(d.path()));
                let turn = std::cell::Cell::new(0);
                let next = || {
                    let i = turn.replace(turn.get() + 1);
                    host(dirs[i].path(), &options)
                };
                let did = |host: LocalHost| {
                    let printed = host.printed();
                    format!("{printed:?} {:?}", host.commit())
                };
                if let Err(e) = same_as(&mine, &program, &limits, &next, &did) {
                    wrong.push(told(e));
                }
                for (i, (name, _)) in program.tests.iter().enumerate() {
                    project(dirs[0].path());
                    let (a, b) = (host(dirs[0].path(), &options), host(dirs[0].path(), &options));
                    let want = tanda_vm::run_test(&program, i, &a, &limits).map(|_| Value::Unit);
                    match native(&mine, &What::Test(i as u32), &b, &limits, 100_000_000) {
                        Ok((got, _)) if format!("{got:?}") == format!("{want:?}") => {}
                        other => wrong.push(told(format!("test {name}: {other:?}\ninstead of {want:?}"))),
                    }
                }
            }
        }
    });
    println!("{ran} programs ran, {refused} were refused by the checker, {timed} are about the clock");
    assert!(wrong.is_empty(), "{} of {ran}\n{}", wrong.len(), wrong.join("\n"));
    assert!(ran > 100);
}
