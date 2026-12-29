//! What the names of HTML mean for a view: which elements have no end, whose text is no markup, and what a value in an attribute can do.

/// Elements that end with their opening tag
pub const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// What stands between the tags
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Inside {
    Markup,
    /// `textarea` and `title`: values, and no tags
    Text,
    /// `script` and `style`: nothing of a view, only `@{value}` where it is safe
    Raw,
}

pub fn inside(tag: &str) -> Inside {
    match tag {
        "textarea" | "title" => Inside::Text,
        "script" | "style" => Inside::Raw,
        _ => Inside::Markup,
    }
}

/// How a value in an attribute has to be written.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Plain,
    /// It leads somewhere, so `javascript:` in it would run.
    Address,
    Style,
    /// Code, or a whole document: no value of a program can stand there. What to do instead.
    Never(&'static str),
}

const ADDRESSES: &[&str] = &[
    "href",
    "src",
    "action",
    "formaction",
    "poster",
    "cite",
    "data",
    "background",
    "ping",
    "srcset",
    "imagesrcset",
    "manifest",
    "longdesc",
    "usemap",
    "profile",
    "codebase",
    "classid",
    "archive",
    "icon",
    "xlink:href",
    "xml:base",
];

/// `tag` and `name` in small letters
pub fn place(tag: &str, name: &str) -> Place {
    if name.starts_with("on") {
        return Place::Never("it is code: put the value into a data- attribute, and read it from there in a script");
    }
    match name {
        "srcdoc" => Place::Never("it is a whole document: give the frame a src with a page of its own"),
        "style" => Place::Style,
        // An animation can set the href of a link.
        "to" | "from" | "by" | "values" if matches!(tag, "set" | "animate") => Place::Address,
        _ if ADDRESSES.contains(&name) => Place::Address,
        _ => Place::Plain,
    }
}

/// `TodoItem` is the function `todo_item`.
pub fn snake(tag: &str) -> String {
    let mut out = String::new();
    for (i, c) in tag.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// `todo_item` is written `<TodoItem>`.
pub fn camel(name: &str) -> String {
    let part = |part: &str| part[..1].to_ascii_uppercase() + &part[1..];
    name.split('_').filter(|p| !p.is_empty()).map(part).collect()
}

/// The text that `&amp;` and its relatives stand for. Err has the one that is not known here.
pub fn decode(text: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let len = rest[1..].bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'#').count();
        if len == 0 || rest.as_bytes().get(1 + len) != Some(&b';') {
            out.push('&');
            rest = &rest[1..];
            continue;
        }
        let name = &rest[1..1 + len];
        let number = |digits: &str, radix| u32::from_str_radix(digits, radix).ok().and_then(char::from_u32);
        let found = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => match (name.strip_prefix("#x").or(name.strip_prefix("#X")), name.strip_prefix('#')) {
                (Some(hex), _) => number(hex, 16),
                (None, Some(digits)) => number(digits, 10),
                (None, None) => None,
            },
        };
        out.push(found.ok_or_else(|| format!("&{name};"))?);
        rest = &rest[len + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_components() {
        assert_eq!(
            (snake("TodoItem"), snake("Card"), camel("todo_item"), camel("card")),
            ("todo_item".into(), "card".into(), "TodoItem".into(), "Card".into())
        );
    }

    #[test]
    fn decodes_what_is_written_in_an_attribute() {
        assert_eq!(decode("Tom &amp; Ana &lt;3 &#233; &#xE9; a & b &c").unwrap(), "Tom & Ana <3 é é a & b &c");
        assert_eq!(decode("&eacute;").unwrap_err(), "&eacute;");
        assert!(decode("&#x110000;").is_err());
    }
}
