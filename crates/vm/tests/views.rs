//! Views in the machine: they write their values straight at the end of the page, and keep to the same limits as any text.
mod common;
use common::Memory;
use tanda_core::Sources;
use tanda_vm::{run, Limits};

const VIEW: &str = "@view page(s: Str, times: Int)\n<b>@for _ in 0..times {{s}}</b>\n";

/// What `program` gives when a host allows texts of 1000 bytes.
fn show(program: &str) -> Result<String, String> {
    let source = format!("use \"v.tanda.html\";\n{program}");
    let mut files = |path: &str| (path == "v.tanda.html").then(|| VIEW.to_string());
    let mut sources = Sources::new(source.as_str());
    let tree = tanda_syntax::load(&mut sources, &mut files).unwrap_or_else(|errors| panic!("{errors:?}"));
    let program = tanda_check::check(&tree, sources.text()).unwrap_or_else(|errors| panic!("{errors:?}"));
    let limits = Limits { bytes: 1000, ..Limits::default() };
    run(&program, &Memory::default(), &limits).map(|value| tanda_std::text(&value)).map_err(|e| format!("{} {}", e.code, e.msg))
}

#[test]
fn a_page_is_not_longer_than_a_text_may_be() {
    let long = Err("R009 a text of more than 1000 bytes".to_string());
    // `<b>` and `</b>` are 7 bytes, and each `<` becomes 4.
    assert_eq!(show("render_html(page(\"<\", 248)).len()"), Ok("999".to_string()));
    // One value that is too long by itself
    assert_eq!(show("render_html(page(\"<\".repeat(300), 1)).len()"), long);
    // Values that are too long only together
    assert_eq!(show("render_html(page(\"<\", 250)).len()"), long);
}
