mod errors;
mod files;
mod habits;
mod robust;
mod show;
mod syntax;
mod views;

use crate::parse;
use tanda_core::{ast::*, Diag};

fn program(source: &str) -> Program {
    parse(source).unwrap_or_else(|e| panic!("{source}\n{}", lines(source, &e)))
}

fn lines(source: &str, errors: &[Diag]) -> String {
    errors.iter().map(|e| e.render(source)).collect::<Vec<_>>().join("\n")
}

/// The statements of a program in a short form where every bracket is visible
fn shown(source: &str) -> String {
    show::body(&program(source).main)
}

fn errors(source: &str) -> String {
    match parse(source) {
        Ok(p) => panic!("no error in {source}\n{p:?}"),
        Err(e) => lines(source, &e),
    }
}

/// Puts in what the messages propose.
fn repaired(source: &str) -> String {
    let mut text = source.to_string();
    let mut found = parse(source).expect_err("an error");
    found.sort_by_key(|e| std::cmp::Reverse(e.fix.as_ref().map_or(0, |f| f.span.start)));
    for fix in found.into_iter().filter_map(|e| e.fix) {
        text.replace_range(fix.span.start as usize..fix.span.end as usize, &fix.text);
    }
    text
}
