//! What a view (`x.tanda.html`) does with its values. The compiler knows the place of each one, and calls the builtin for that place.
//! What comes out can be written into the page as it is.
use crate::ssr::html_node_record;
use crate::{arg, bad, room, show, string, text, wrong, Lib, Table};
use std::borrow::Cow;
use std::sync::Arc;
use tanda_core::value::{Key, Map, Record};
use tanda_core::{Error, Value};

pub const TABLE: Table = &[
    ("html.value", Lib::Pure(|a, _| content(arg(a, 0)?))),
    ("html.part", Lib::Pure(|a, _| inline(arg(a, 0)?, |text| Ok(escaped(text))))),
    ("html.attr", Lib::Pure(|a, _| attribute(string(a, 0)?, arg(a, 1)?, escaped))),
    ("html.attr_url", Lib::Pure(|a, _| attribute(string(a, 0)?, arg(a, 1)?, if is_list(string(a, 0)?) { addresses } else { address }))),
    ("html.attr_css", Lib::Pure(|a, _| attribute(string(a, 0)?, arg(a, 1)?, |text| Cow::Borrowed(style(text))))),
    ("html.url", Lib::Pure(|a, _| inline(arg(a, 0)?, |text| Ok(address(text))))),
    ("html.url_part", Lib::Pure(|a, _| inline(arg(a, 0)?, |text| Ok(Cow::Owned(encoded(text)))))),
    ("html.css", Lib::Pure(|a, _| inline(arg(a, 0)?, |text| Ok(Cow::Borrowed(style(text)))))),
    ("html.data", Lib::Pure(|a, _| data(arg(a, 0)?))),
    ("form", Lib::Pure(|a, _| form(arg(a, 0)?))),
    ("html.node", Lib::Pure(|a, _| Ok(html_node_record(arg(a, 0)?.clone())))),
];

/// Stands in the page where an address was that could run code.
const BLOCKED: &str = "about:invalid#blocked";
/// The same for a style: no browser knows it, so it changes nothing.
const NO_STYLE: &str = "blocked";

/// Text for between tags and for between quotes
fn escaped(text: &str) -> Cow<'_, str> {
    let special = |b: &u8| matches!(b, b'&' | b'<' | b'>' | b'"' | b'\'');
    let Some(first) = text.bytes().position(|b| special(&b)) else { return Cow::Borrowed(text) };
    let mut out = String::with_capacity(text.len() + 16);
    out.push_str(&text[..first]);
    let mut from = first;
    for (at, b) in text.bytes().enumerate().skip(first) {
        let with = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&#39;",
            _ => continue,
        };
        out.push_str(&text[from..at]);
        out.push_str(with);
        from = at + 1;
    }
    out.push_str(&text[from..]);
    Cow::Owned(out)
}

fn made(text: Cow<str>, was: &Value) -> Result<Value, Error> {
    room(text.len())?;
    Ok(match (text, was) {
        // Nothing in it had to change.
        (Cow::Borrowed(new), Value::Str(old)) if std::ptr::eq(new, &**old) => was.clone(),
        (text, _) => Value::str(text),
    })
}

fn content(value: &Value) -> Result<Value, Error> {
    match value {
        Value::Str(s) => made(escaped(s), value),
        Value::Int(_) | Value::Float(_) => Ok(Value::str(text(value))),
        Value::None => Ok(Value::str("")),
        Value::Some(inner) => content(inner),
        Value::Record(_) => crate::ssr::html(value).map(Value::str),
        Value::List(items) => {
            let mut out = String::new();
            for item in items.iter() {
                if let Value::Str(one) = content(item)? {
                    out.push_str(&one);
                }
                room(out.len())?;
            }
            Ok(Value::str(out))
        }
        other => Err(wrong("a value that a page can show", Some(other))),
    }
}

fn inline(value: &Value, write: impl Fn(&str) -> Result<Cow<'_, str>, Error>) -> Result<Value, Error> {
    match value {
        Value::Str(s) => made(write(s)?, value),
        Value::Int(_) | Value::Float(_) => {
            let text = text(value);
            let out = write(&text)?.into_owned();
            Ok(Value::str(out))
        }
        Value::None => Ok(Value::str("")),
        Value::Some(inner) => inline(inner, write),
        other => Err(wrong("a value for an attribute", Some(other))),
    }
}

/// Attributes for which "false" is a word of its own
fn has_words(name: &str) -> bool {
    let starts = |with: &str| name.len() > with.len() && name.as_bytes()[..with.len()].eq_ignore_ascii_case(with.as_bytes());
    starts("aria-") || starts("data-") || ["contenteditable", "draggable", "spellcheck"].iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// ` name="value"`, ` name` or nothing
fn attribute(name: &str, value: &Value, write: impl Fn(&str) -> Cow<'_, str>) -> Result<Value, Error> {
    let quoted = |text: &str| {
        let text = write(text);
        room(text.len())?;
        Ok(Value::str([" ", name, "=\"", &text, "\""].concat()))
    };
    match value {
        Value::None => Ok(Value::str("")),
        Value::Some(inner) => attribute(name, inner, write),
        Value::Bool(on) if has_words(name) => quoted(if *on { "true" } else { "false" }),
        Value::Bool(true) => Ok(Value::str([" ", name].concat())),
        Value::Bool(false) => Ok(Value::str("")),
        Value::Str(s) => quoted(s),
        Value::Int(_) | Value::Float(_) => quoted(&text(value)),
        Value::List(items) => {
            let words = items.iter().map(|item| match item {
                Value::Str(word) => Ok(&**word),
                other => Err(wrong("Str", Some(other))),
            });
            let words: Vec<&str> = words.collect::<Result<_, Error>>()?;
            quoted(&words.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
        }
        other => Err(wrong("a value for an attribute", Some(other))),
    }
}

/// An address that somebody else may have written. Only those that load something or write to somebody are let through: a list of
/// what is good cannot be cheated with spaces and line breaks inside of `javascript:`.
fn address(text: &str) -> Cow<'_, str> {
    if leads_out(text) {
        escaped(text)
    } else {
        Cow::Borrowed(BLOCKED)
    }
}

/// `a.png 1x, b.png 2x`
fn addresses(text: &str) -> Cow<'_, str> {
    if text.split(',').all(leads_out) {
        escaped(text)
    } else {
        Cow::Borrowed(BLOCKED)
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
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => drop(write!(out, "%{b:02X}")),
        }
    }
    out
}

/// A color, a size or a name. Nothing that ends the value, loads something or is a comment.
fn style(text: &str) -> &str {
    let good = |b: u8| b.is_ascii_alphanumeric() || b >= 128 || matches!(b, b' ' | b'#' | b'.' | b',' | b'%' | b'-' | b'+' | b'_');
    if text.bytes().all(good) {
        text
    } else {
        NO_STYLE
    }
}

/// JSON that cannot end the script that it stands in
fn data(value: &Value) -> Result<Value, Error> {
    let json = show::written(value, false).map_err(|e| bad(e.msg))?;
    if !json.contains(['<', '>', '&', '\u{2028}', '\u{2029}']) {
        return Ok(Value::str(json));
    }
    let mut out = String::with_capacity(json.len() + 32);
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
    room(out.len())?;
    Ok(Value::str(out))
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

    #[test]
    fn text_is_escaped() {
        assert_eq!(run("html.value", &[Value::str("<b a=\"1\" c='2'>&é")]), "&lt;b a=&quot;1&quot; c=&#39;2&#39;&gt;&amp;é");
        assert_eq!(run("html.value", &[Value::str("plain é")]), "plain é");
        assert_eq!(run("html.value", &[Value::Int(-3)]), "-3");
        assert_eq!(run("html.value", &[Value::None]), "");
        assert_eq!(run("html.value", &[Value::some(Value::str("<"))]), "&lt;");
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

    /// What is refused is replaced, also when the replacement is exactly as long as it.
    #[test]
    fn a_refused_text_of_the_length_of_its_replacement_is_refused() {
        for (name, given, written) in [("html.css", "</style", NO_STYLE), ("html.url", "javascript:alert(123)", BLOCKED)] {
            assert_eq!(given.len(), written.len());
            assert_eq!(run(name, &[Value::str(given)]), written, "{name}");
            assert_eq!(run(name, &[Value::some(Value::str(given))]), written, "{name}");
        }
    }
}
