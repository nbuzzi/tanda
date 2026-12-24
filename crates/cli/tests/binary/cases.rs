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

fn answer(case: &Case) -> String {
    let dir = project();
    let mut args = case.options.clone();
    args.extend(["-e", case.code.trim_end()]);
    let out = tanda(dir.path(), &args);
    format!("--- {}\n{}{}", out.code, out.out, out.err).trim_end_matches('\n').to_string()
}

fn run(file: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/binary/cases").join(file);
    let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    let cases = read(&text);
    let bless = std::env::var_os("TANDA_BLESS").is_some();
    let (mut new, mut wrong) = (String::new(), String::new());
    for case in &cases {
        let found = answer(case);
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
fn changes() {
    run("changes.txt");
}
#[test]
fn lends() {
    run("lends.txt");
}
#[test]
fn letters() {
    run("letters.txt");
}
#[test]
fn operators() {
    run("operators.txt");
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

/// An agent relies on the codes, so each one is shown at least once with its whole message.
#[test]
fn every_code_is_there() {
    let all = [include_str!("cases/refused.txt"), include_str!("cases/fails.txt")].concat();
    let parser = ["P001", "P002", "P003", "P004", "P005", "P007", "P008", "P009", "P010"];
    let checker = "C010 C011 C020 C021 C022 C023 C024 C030 C031 C040 C041 C050 C060 C061 C062";
    for code in parser.into_iter().chain(checker.split(' ')).chain(tanda_core::host::CODES.iter().copied()) {
        assert!(all.contains(&format!("\n{code} ")), "{code} has no case");
    }
}
