//! What a view (`x.tanda.html`) does with its values. The compiler knows the place of each one, and calls the builtin for that place.
//! What comes out can be written into the page as it is. A view has the machine write it straight at the end of its page, with `writer`.
use crate::ssr::html_node_record;
use crate::{arg, bad, room, show, string, text, wrong, Lib, Table};
use std::sync::Arc;
use tanda_core::value::{Key, Map, Record};
use tanda_core::{Error, Value};

/// Writes what one of these builtins gives at the end of `out`. After an error, what it has written so far is still there.
pub type ViewFn = fn(&[Value], &mut String) -> Result<(), Error>;

/// The builtins whose whole result can be written at the end of a text.
pub fn writer(name: &str) -> Option<ViewFn> {
    Some(match name {
        "html.value" => |a, out| content(arg(a, 0)?, out),
        "html.part" => |a, out| inline(arg(a, 0)?, escape, out),
        "html.attr" => |a, out| attribute(string(a, 0)?, arg(a, 1)?, escape, out),
        "html.attr_url" => |a, out| attribute(string(a, 0)?, arg(a, 1)?, if is_list(string(a, 0)?) { addresses } else { address }, out),
        "html.attr_css" => |a, out| attribute(string(a, 0)?, arg(a, 1)?, style, out),
        "html.url" => |a, out| inline(arg(a, 0)?, address, out),
        "html.url_part" => |a, out| inline(arg(a, 0)?, encode, out),
        "html.css" => |a, out| inline(arg(a, 0)?, style, out),
        "html.data" => |a, out| data(arg(a, 0)?, out),
        _ => return None,
    })
}

/// The same builtin as a value of its own.
fn alone(name: &str, args: &[Value]) -> Result<Value, Error> {
    let write = writer(name).ok_or_else(|| bad(format!("{name} writes nothing")))?;
    let mut out = String::new();
    write(args, &mut out)?;
    // Nothing in the text had to change: the two share it.
    let given = args.last().map(|value| match value {
        Value::Some(inner) => &**inner,
        value => value,
    });
    Ok(match given {
        Some(Value::Str(text)) if **text == *out => Value::Str(text.clone()),
        _ => Value::str(out),
    })
}

pub const TABLE: Table = &[
    ("html.value", Lib::Pure(|a, _| alone("html.value", a))),
    ("html.part", Lib::Pure(|a, _| alone("html.part", a))),
    ("html.attr", Lib::Pure(|a, _| alone("html.attr", a))),
    ("html.attr_url", Lib::Pure(|a, _| alone("html.attr_url", a))),
    ("html.attr_css", Lib::Pure(|a, _| alone("html.attr_css", a))),
    ("html.url", Lib::Pure(|a, _| alone("html.url", a))),
    ("html.url_part", Lib::Pure(|a, _| alone("html.url_part", a))),
    ("html.css", Lib::Pure(|a, _| alone("html.css", a))),
    ("html.data", Lib::Pure(|a, _| alone("html.data", a))),
    ("form", Lib::Pure(|a, _| form(arg(a, 0)?))),
    ("html.node", Lib::Pure(|a, _| Ok(html_node_record(arg(a, 0)?.clone())))),
];

/// Stands in the page where an address was that could run code.
const BLOCKED: &str = "about:invalid#blocked";
/// The same for a style: no browser knows it, so it changes nothing.
const NO_STYLE: &str = "blocked";

/// Text for between tags and for between quotes
fn escape(text: &str, out: &mut String) {
    let mut rest = text;
    loop {
        let at = show::plain(rest.as_bytes(), |b| (b == b'&') | (b == b'<') | (b == b'>') | (b == b'"') | (b == b'\''));
        out.push_str(&rest[..at]);
        let Some(&b) = rest.as_bytes().get(at) else { return };
        out.push_str(match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            _ => "&#39;",
        });
        rest = &rest[at + 1..];
    }
}

fn content(value: &Value, out: &mut String) -> Result<(), Error> {
    let start = out.len();
    match value {
        Value::Str(s) => escape(s, out),
        Value::Int(x) => show::int(out, *x),
        Value::Float(_) => out.push_str(&text(value)),
        Value::None => {}
        Value::Some(inner) => return content(inner, out),
        Value::Record(_) => out.push_str(crate::ssr::html(value)?),
        Value::List(items) => {
            for item in items.iter() {
                content(item, out)?;
                room(out.len() - start)?;
            }
        }
        other => return Err(wrong("a value that a page can show", Some(other))),
    }
    room(out.len() - start)
}

fn inline(value: &Value, write: fn(&str, &mut String), out: &mut String) -> Result<(), Error> {
    let start = out.len();
    match value {
        Value::Str(s) => write(s, out),
        Value::Int(_) | Value::Float(_) => write(&text(value), out),
        Value::None => {}
        Value::Some(inner) => return inline(inner, write, out),
        other => return Err(wrong("a value for an attribute", Some(other))),
    }
    room(out.len() - start)
}

/// Attributes for which "false" is a word of its own
fn has_words(name: &str) -> bool {
    let starts = |with: &str| name.len() > with.len() && name.as_bytes()[..with.len()].eq_ignore_ascii_case(with.as_bytes());
    starts("aria-") || starts("data-") || ["contenteditable", "draggable", "spellcheck"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// ` name="value"`, ` name` or nothing
fn attribute(name: &str, value: &Value, write: fn(&str, &mut String), out: &mut String) -> Result<(), Error> {
    let quoted = |text: &str, out: &mut String| {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        let start = out.len();
        write(text, out);
        room(out.len() - start)?;
        out.push('"');
        Ok(())
    };
    match value {
        Value::None => Ok(()),
        Value::Some(inner) => attribute(name, inner, write, out),
        Value::Bool(on) if has_words(name) => quoted(if *on { "true" } else { "false" }, out),
        Value::Bool(true) => {
            out.push(' ');
            out.push_str(name);
            Ok(())
        }
        Value::Bool(false) => Ok(()),
        Value::Str(s) => quoted(s, out),
        Value::Int(_) | Value::Float(_) => quoted(&text(value), out),
        Value::List(items) => {
            let words = items.iter().map(|item| match item {
                Value::Str(word) => Ok(&**word),
                other => Err(wrong("Str", Some(other))),
            });
            let words: Vec<&str> = words.collect::<Result<_, Error>>()?;
            quoted(&words.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "), out)
        }
        other => Err(wrong("a value for an attribute", Some(other))),
    }
}

/// An address that somebody else may have written. Only those that load something or write to somebody are let through: a list of
/// what is good cannot be cheated with spaces and line breaks inside of `javascript:`.
fn address(text: &str, out: &mut String) {
    if leads_out(text) {
        escape(text, out);
    } else {
        out.push_str(BLOCKED);
    }
}

/// `a.png 1x, b.png 2x`
fn addresses(text: &str, out: &mut String) {
    if text.split(',').all(leads_out) {
        escape(text, out);
    } else {
        out.push_str(BLOCKED);
    }
}

fn is_list(name: &str) -> bool {
    name.eq_ignore_ascii_case("srcset") || name.eq_ignore_ascii_case("imagesrcset")
}

fn leads_out(url: &str) -> bool {
    let url = url.trim_start_matches(|c: char| c <= ' ');
    let Some(end) = url.find([':', '/', '?', '#']) else { return true };
    !url[end..].starts_with(':') || ["http", "https", "mailto", "tel", "sms"].iter().any(|s| url[..end].eq_ignore_ascii_case(s))
}

/// One part of a path or of a query, which cannot become two
pub fn encoded(text: &str) -> String {
    let mut out = String::new();
    encode(text, &mut out);
    out
}

/// The same, at the end of `out`.
fn encode(text: &str, out: &mut String) {
    use std::fmt::Write;
    out.reserve(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => drop(write!(out, "%{b:02X}")),
        }
    }
}

/// A color, a size or a name. Nothing that ends the value, loads something or is a comment.
fn style(text: &str, out: &mut String) {
    let good = |b: u8| b.is_ascii_alphanumeric() || b >= 128 || matches!(b, b' ' | b'#' | b'.' | b',' | b'%' | b'-' | b'+' | b'_');
    out.push_str(if text.bytes().all(good) { text } else { NO_STYLE });
}

/// JSON that cannot end the script that it stands in
fn data(value: &Value, out: &mut String) -> Result<(), Error> {
    let json = show::written(value, false).map_err(|e| bad(e.msg))?;
    if !json.contains(['<', '>', '&', '\u{2028}', '\u{2029}']) {
        out.push_str(&json);
        return Ok(());
    }
    let start = out.len();
    out.reserve(json.len() + 32);
    for c in json.chars() {
        match c {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    room(out.len() - start)
}

/// `Form { values, errors }`
pub fn form_record(values: Map, errors: Map) -> Value {
    let names: Arc<[Arc<str>]> = Arc::from([Arc::from("values"), Arc::from("errors")]);
    let fields = vec![Value::Map(Arc::new(values)), Value::Map(Arc::new(errors))];
    Value::Record(Arc::new(Record { name: Some(Arc::from("Form")), names, fields }))
}

fn form(value: &Value) -> Result<Value, Error> {
    let Value::Record(record) = value else { return Err(wrong("a record", Some(value))) };
    let mut values = Map::default();
    for (name, value) in record.names.iter().zip(&record.fields) {
        let value = if let Value::Some(inner) = value { inner } else { value };
        if !matches!(value, Value::None) {
            values.insert(Key(Value::Str(name.clone())), Value::str(text(value)));
        }
    }
    Ok(form_record(values, Map::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(name: &str, args: &[Value]) -> String {
        let Some(Lib::Pure(run)) = crate::lookup(name) else { panic!("{name}") };
        match run(args, &[]).unwrap() {
            Value::Str(text) => text.to_string(),
            other => panic!("{other:?}"),
        }
    }

    /// What is refused is replaced, also when the replacement is exactly as long as it.
    #[test]
    fn a_refused_text_of_the_length_of_its_replacement_is_refused() {
        for (name, given, written) in [("html.css", "</style", NO_STYLE), ("html.url", "javascript:alert(123)", BLOCKED)] {
            assert_eq!(given.len(), written.len());
            assert_eq!(run(name, &[Value::str(given)]), written, "{name}");
            assert_eq!(run(name, &[Value::some(Value::str(given))]), written, "{name}");
        }
    }

    /// Native code calls these builtins for their value. A long text that needs no escaping is not there twice then.
    #[test]
    fn text_that_needs_no_change_is_shared() {
        let given = Value::str("plain ".repeat(100));
        for name in ["html.value", "html.part", "html.css"] {
            for value in [given.clone(), Value::some(given.clone())] {
                let Some(Lib::Pure(run)) = TABLE.iter().find(|(n, _)| *n == name).map(|(_, lib)| *lib) else { panic!("{name}") };
                let (Ok(Value::Str(out)), Value::Str(text)) = (run(&[value], &[]), &given) else { panic!("{name}") };
                assert!(std::sync::Arc::ptr_eq(&out, text), "{name}");
            }
        }
    }

    #[test]
    fn every_builtin_adds_to_what_is_there_already() {
        for (name, args, written) in [
            ("html.value", vec![Value::list(vec![Value::str("<"), Value::Int(1), Value::None])], "&lt;1"),
            ("html.part", vec![Value::str("a&b")], "a&amp;b"),
            ("html.attr", vec![Value::str("title"), Value::str("\"")], " title=\"&quot;\""),
            ("html.attr_url", vec![Value::str("href"), Value::str("javascript:x")], " href=\"about:invalid#blocked\""),
            ("html.attr_css", vec![Value::str("style"), Value::str("red")], " style=\"red\""),
            ("html.url", vec![Value::str("/a")], "/a"),
            ("html.url_part", vec![Value::str("a b")], "a%20b"),
            ("html.css", vec![Value::str("a:b")], "blocked"),
            ("html.data", vec![Value::str("<")], "\"\\u003c\""),
        ] {
            let mut out = String::from("é<");
            writer(name).unwrap()(&args, &mut out).unwrap();
            assert_eq!(out, format!("é<{written}"), "{name}");
        }
        assert!(writer("html.node").is_none());
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(run("html.value", &[Value::str("<b a=\"1\" c='2'>&é")]), "&lt;b a=&quot;1&quot; c=&#39;2&#39;&gt;&amp;é");
        assert_eq!(run("html.value", &[Value::str("plain é")]), "plain é");
        assert_eq!(run("html.value", &[Value::Int(-3)]), "-3");
        assert_eq!(run("html.value", &[Value::None]), "");
        assert_eq!(run("html.value", &[Value::some(Value::str("<"))]), "&lt;");
    }

    /// Text is looked at sixteen bytes at a time, so what has to change stands at every place of such a piece.
    #[test]
    fn what_has_to_change_is_found_at_every_place() {
        for before in 0..40 {
            for (special, written) in [("&", "&amp;"), ("<", "&lt;"), (">", "&gt;"), ("\"", "&quot;"), ("'", "&#39;")] {
                let (a, b) = ("x".repeat(before), "é".repeat(20));
                let text = [&a, special, &b, special].concat();
                assert_eq!(run("html.value", &[Value::str(text)]), [&a, written, &b, written].concat(), "{before} {special}");
            }
        }
    }

    #[test]
    fn attributes_are_there_or_not() {
        let attr = |name: &str, value: Value| run("html.attr", &[Value::str(name), value]);
        assert_eq!(attr("title", Value::str("a\"b")), " title=\"a&quot;b\"");
        assert_eq!(attr("disabled", Value::Bool(true)), " disabled");
        assert_eq!((attr("disabled", Value::Bool(false)), attr("title", Value::None)), (String::new(), String::new()));
        assert_eq!(attr("aria-expanded", Value::Bool(false)), " aria-expanded=\"false\"");
        assert_eq!(attr("class", Value::list(vec![Value::str("a"), Value::str(""), Value::str("b<")])), " class=\"a b&lt;\"");
    }

    #[test]
    fn addresses_that_run_code_are_blocked() {
        for bad in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            " \t\n\u{1}javascript:alert(1)",
            "java\nscript:alert(1)",
            "java\tscript:alert(1)",
            "vbscript:x",
            "data:text/html,<script>alert(1)</script>",
            "blob:x",
            "view-source:javascript:x",
            "javascript&colon;alert(1):",
        ] {
            assert_eq!(run("html.url", &[Value::str(bad)]), BLOCKED, "{bad:?}");
        }
        for good in
            ["/a/b?c=d", "https://example.com/a:b", "mailto:a@b.c", "a/b:c", "?q=a:b", "#a:b", "", "https://a.b/?q=c,d:e", "//example.com"]
        {
            assert_eq!(run("html.url", &[Value::str(good)]), good);
        }
        let set = |text: &str| run("html.attr_url", &[Value::str("srcset"), Value::str(text)]);
        assert_eq!(set("a.png 1x, b.png 2x"), " srcset=\"a.png 1x, b.png 2x\"");
        assert_eq!(set("a.png, javascript:alert(1) 2x"), format!(" srcset=\"{BLOCKED}\""));
        assert_eq!(run("html.url", &[Value::str("/a?b=1&c=\"")]), "/a?b=1&amp;c=&quot;");
    }

    #[test]
    fn a_part_of_an_address_stays_one_part() {
        assert_eq!(run("html.url_part", &[Value::str("../a b?c&d=é#\"<:")]), "..%2Fa%20b%3Fc%26d%3D%C3%A9%23%22%3C%3A");
        assert_eq!(run("html.url_part", &[Value::Int(7)]), "7");
    }

    #[test]
    fn styles_cannot_get_out() {
        for bad in ["red;background:url(//x)", "url(x)", "expression(1)", "a/*", "\"", "'", "\\", "}", "<", "@import x", "a:b"] {
            assert_eq!(run("html.css", &[Value::str(bad)]), NO_STYLE, "{bad:?}");
        }
        for good in ["#ff8800", "12.5%", "red", "1px solid", "-3em"] {
            assert_eq!(run("html.css", &[Value::str(good)]), good);
        }
    }

    #[test]
    fn data_cannot_end_its_script() {
        assert_eq!(run("html.data", &[Value::str("</script><!--&\u{2028}")]), "\"\\u003c/script\\u003e\\u003c!--\\u0026\\u2028\"");
        assert_eq!(run("html.data", &[Value::list(vec![Value::Int(1)])]), "[1]");
    }
}
