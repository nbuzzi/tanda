//! Files of views. What they show is tested with the command, in `cli/tests/binary/views.rs`.
use crate::load;
use tanda_core::ast::Program;
use tanda_core::{Diag, Sources, Span};

const SAMPLE: &str = include_str!("sample.tanda.html");
const PAGE: &str =
    "@view page(title: Str, children: HtmlNode, active: Str = \"\", side: Option<HtmlNode> = None)\n<main>{children}</main>\n
@view card(title: Str, children: HtmlNode, foot: Option<HtmlNode> = None)\n<div>{children}</div>\n";

/// The tree, or the errors, with all texts
fn read(view: &str) -> (Result<Program, Vec<Diag>>, String) {
    let mut sources = Sources::new("use \"a.tanda.html\";");
    let view = view.to_string();
    let mut files = move |path: &str| match path {
        "a.tanda.html" => Some(view.clone()),
        "page.tanda.html" => Some(PAGE.to_string()),
        _ => None,
    };
    let found = load(&mut sources, &mut files);
    (found, sources.text().to_string())
}

fn sound(view: &str) {
    let (Err(found), text) = read(view) else { return };
    let good = |s: Span| s.start <= s.end && text.get(s.start as usize..s.end as usize).is_some();
    assert!(!found.is_empty(), "no message for\n{view}");
    for e in &found {
        assert!(good(e.span) && e.fix.as_ref().is_none_or(|f| good(f.span)), "{e:?}\n{view}");
    }
}

#[test]
fn the_sample_is_read() {
    let (found, _) = read(SAMPLE);
    let program = found.unwrap_or_else(|e| panic!("{e:?}"));
    let names: Vec<&str> = program.funcs.iter().map(|f| f.name.text.as_str()).collect();
    assert_eq!(names, ["shop", "badge", "page", "card"]);
    assert_eq!(program.funcs[0].attrs[0].name.text, "page");
}

#[test]
fn broken_views_give_messages() {
    let places: Vec<usize> = SAMPLE.char_indices().map(|(i, _)| i).collect();
    for &at in &places {
        sound(&SAMPLE[..at]);
        // Without one character, and with one that does not belong there
        let rest = &SAMPLE[at..];
        sound(&[&SAMPLE[..at], &rest[rest.chars().next().map_or(0, char::len_utf8)..]].concat());
    }
    for sign in ["{", "}", "<", ">", "\"", "@", "@if ", "é", "</", "/>", "*@", "'", "=>", "@{"] {
        for &at in places.iter().step_by(3) {
            sound(&[&SAMPLE[..at], sign, &SAMPLE[at..]].concat());
        }
    }
}

#[test]
fn an_element_has_one_on_attribute() {
    let (found, _) = read("@view v\n<form on:submit=\"/save\" on:input=\"/check\"></form>");
    let messages: Vec<String> = found.unwrap_err().into_iter().map(|e| e.msg).collect();
    assert_eq!(messages, ["on:input is a second on: attribute, and an element has one: put it on an element inside"]);
}

#[test]
fn nesting_has_a_limit() {
    let run = || {
        for (open, core, close) in
            [("<b>", "x", "</b>"), ("@if a { ", "x", " }"), ("<Card title=\"a\">", "x", "</Card>"), ("@else if a { }", "", "")]
        {
            for n in [20, 98, 5000] {
                let text = format!("@use \"page.tanda.html\"\n@view v(a: Bool)\n@if a {{ }}{}{core}{}", open.repeat(n), close.repeat(n));
                let (found, _) = read(&text);
                match n {
                    20 => assert!(found.is_ok(), "{open} {found:?}"),
                    5000 => assert!(found.unwrap_err().iter().any(|e| e.code == "P006"), "{open}"),
                    _ => drop(found),
                }
            }
        }
        for open in ["(", "[", "f(", "-", "|x| "] {
            let text = format!("@view v(a: Bool)\n{}{{{}1}}{}", "<b>".repeat(90), open.repeat(5000), "</b>".repeat(90));
            assert!(read(&text).0.is_err());
        }
    };
    std::thread::Builder::new().stack_size(2 << 20).spawn(run).unwrap().join().unwrap();
}
