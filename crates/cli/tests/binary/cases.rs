//! Programs and exactly what the command answers, in `cases/*.txt`:
//!
//! ```text
//! === name | options
//! program
//! --- exit code
//! output, then errors
//! ```
//!
//! Each program runs in a new copy of the project. `TANDA_BLESS=1 cargo test -p tanda-cli cases` writes down the answers of now: read the
//! difference before you keep it.
use super::{project, tanda};
use std::fmt::Write;
use std::path::Path;

struct Case<'a> {
    name: &'a str,
    options: Vec<&'a str>,
    code: &'a str,
    expected: &'a str,
}

fn read(text: &str) -> Vec<Case<'_>> {
    let parts = text.strip_prefix("=== ").expect("a file begins with a case").split("\n=== ");
    let case = |part| -> Case {
        let (head, rest) = str::split_once(part, '\n').expect("a program");
        let (name, options) = head.split_once(" | ").unwrap_or((head, ""));
        let end = (0..10).find_map(|code| rest.find(&format!("\n--- {code}\n")));
        let (code, expected) = rest.split_at(end.map_or(rest.len(), |at| at + 1));
        Case { name, options: options.split_whitespace().collect(), code, expected: expected.trim_end_matches('\n') }
    };
    parts.map(case).collect()
}

fn answer(case: &Case, native: bool) -> String {
    let dir = project();
    let mut args = case.options.clone();
    // `TANDA_CASES=llvm` with `TANDA_CLANG` gives the answers of the code that LLVM makes.
    let llvm = native && std::env::var_os("TANDA_CASES").is_some_and(|which| which == "llvm");
    if native {
        args.push(if llvm { "--llvm" } else { "--native" });
    }
    args.extend(["-e", case.code.trim_end()]);
    let out = tanda(dir.path(), &args);
    // That it runs in another way is no part of the answer.
    let err: String = out.err.split_inclusive('\n').filter(|line| !(llvm && line.starts_with("note: --llvm "))).collect();
    format!("--- {}\n{}{}", out.code, out.out, err).trim_end_matches('\n').to_string()
}

fn run(file: &str) {
    compare(file, false)
}

fn compare(file: &str, native: bool) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/binary/cases").join(file);
    let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    let cases = read(&text);
    let bless = !native && std::env::var_os("TANDA_BLESS").is_some();
    let (mut new, mut wrong) = (String::new(), String::new());
    for case in &cases {
        let found = answer(case, native);
        let options = if case.options.is_empty() { String::new() } else { format!(" | {}", case.options.join(" ")) };
        writeln!(new, "=== {}{options}\n{}\n{found}\n", case.name, case.code.trim_end()).unwrap();
        if found != case.expected {
            writeln!(wrong, "=== {}\n{}\nexpected {}\nfound    {found}\n", case.name, case.code.trim_end(), case.expected).unwrap();
        }
    }
    if bless {
        std::fs::write(&path, new.trim_end_matches('\n').to_string() + "\n").unwrap();
    } else {
        assert!(wrong.is_empty(), "{file}\n{wrong}");
    }
}

#[test]
fn a_program_and_habits() {
    run("section-1-and-habits.txt");
}
#[test]
fn text_of_a_program() {
    run("text.txt");
}
#[test]
fn types() {
    run("types.txt");
}
#[test]
fn expressions() {
    run("expressions.txt");
}
#[test]
fn refused() {
    run("refused.txt");
}
#[test]
fn fails() {
    run("fails.txt");
}
#[test]
fn effects() {
    run("effects.txt");
}
#[test]
fn output() {
    run("output.txt");
}
#[test]
fn faults_of_the_old_language() {
    run("old-faults.txt");
}
#[test]
fn loops() {
    run("loops.txt");
}
/// The way of a request, without a port. `server.rs` has what needs one.
#[test]
fn web() {
    run("web.txt");
}
#[test]
fn generics() {
    run("generics.txt");
}
#[test]
fn methods() {
    run("methods.txt");
}

#[test]
fn classes() {
    run("classes.txt");
}

#[test]
fn shorter() {
    run("shorter.txt");
}

#[test]
fn databases() {
    run("databases.txt");
}

/// The same answers, byte by byte, from code of the processor. With `TANDA_NATIVE=interpreter` they come from the interpreter of the IR.
#[cfg(target_arch = "x86_64")]
mod native {
    use super::compare;

    #[test]
    fn a_program_and_habits() {
        compare("section-1-and-habits.txt", true);
    }
    #[test]
    fn text_of_a_program() {
        compare("text.txt", true);
    }
    #[test]
    fn types() {
        compare("types.txt", true);
    }
    #[test]
    fn expressions() {
        compare("expressions.txt", true);
    }
    #[test]
    fn refused() {
        compare("refused.txt", true);
    }
    #[test]
    fn fails() {
        compare("fails.txt", true);
    }
    #[test]
    fn effects() {
        compare("effects.txt", true);
    }
    #[test]
    fn output() {
        compare("output.txt", true);
    }
    #[test]
    fn faults_of_the_old_language() {
        compare("old-faults.txt", true);
    }
    #[test]
    fn web() {
        compare("web.txt", true);
    }
    #[test]
    fn generics() {
        compare("generics.txt", true);
    }
    #[test]
    fn methods() {
        compare("methods.txt", true);
    }
    #[test]
    fn classes() {
        compare("classes.txt", true);
    }
    #[test]
    fn databases() {
        compare("databases.txt", true);
    }

    #[test]
    fn shorter() {
        compare("shorter.txt", true);
    }
}

/// An agent relies on the codes, so each one is shown at least once with its whole message.
#[test]
fn every_code_is_there() {
    let all = [include_str!("cases/refused.txt"), include_str!("cases/fails.txt"), include_str!("cases/databases.txt")].concat();
    let parser = ["P001", "P002", "P003", "P004", "P005", "P007", "P008", "P009", "P010"];
    let checker = "C010 C011 C020 C021 C022 C023 C024 C030 C031 C040 C041 C050 C060 C061 C062";
    for code in parser.into_iter().chain(checker.split(' ')).chain(tanda_core::host::CODES.iter().copied()) {
        assert!(all.contains(&format!("\n{code} ")), "{code} has no case");
    }
}
