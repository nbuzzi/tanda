//! Elements, their attributes, and components.
use super::names::{decode, inside, place, Inside, Place, VOID};
use super::reader::{call, made, text, Around, End, Read, Reader, Sink};
use tanda_core::ast::*;
use tanda_core::{Diag, Span};

/// A part of the value of an attribute
enum Bit {
    Text(String, Span),
    Value(Expr),
}

struct Attribute {
    name: Name,
    /// None for `disabled` alone
    value: Option<Vec<Bit>>,
}

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.')
}

impl Reader<'_> {
    /// From a `<` on. True when it closed the element that is being read.
    pub fn tag(&mut self, end: End, around: Around, sink: &mut Sink) -> Read<bool> {
        let (at, rest) = (self.at, self.rest());
        let sign = Span::new(at, at + 1);
        if around.inside == Inside::Text && !closes(rest, end) {
            sink.text("&lt;", at);
            self.at += 1;
            return Ok(false);
        }
        if rest.starts_with("<!--") {
            let Some(len) = rest.find("-->") else { return self.stop(Span::new(at, at + 4), "this comment is not closed, expected `-->`") };
            sink.text(&rest[..len + 3], at);
            self.at += len + 3;
            return Ok(false);
        }
        if rest.len() > 9 && rest.as_bytes()[..9].eq_ignore_ascii_case(b"<!doctype") {
            let Some(len) = rest.find('>') else { return self.stop(sign, "this `<` is not closed, expected `>`") };
            sink.text(&rest[..=len], at);
            self.at += len + 1;
            return Ok(false);
        }
        if rest.starts_with("</") {
            return self.closing(end);
        }
        if !self.byte(1).is_ascii_alphabetic() {
            self.say(Diag::new("P011", sign, "a `<` in the text is written `&lt;`").fix(sign, "&lt;"));
            self.at += 1;
            return Ok(false);
        }
        let len = rest[1..].bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')).count();
        let name = &rest[1..1 + len];
        self.at += 1 + len;
        let (attributes, alone) = self.attributes(name)?;
        if name.as_bytes()[0].is_ascii_uppercase() {
            self.use_component(name, at, attributes, alone, around, sink)?;
        } else {
            self.element(name, at, attributes, alone, around, sink)?;
        }
        Ok(false)
    }

    fn closing(&mut self, end: End) -> Read<bool> {
        let at = self.at;
        let rest = &self.rest()[2..];
        let len = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')).count();
        let name = &rest[..len];
        let after = rest[len..].trim_start();
        let span = Span::new(at, at + 2 + len);
        if !after.starts_with('>') {
            return self.stop(span, "expected `>` after the name of a closing tag");
        }
        self.at = self.src.len() - after.len() + 1;
        match end {
            End::Tag(tag, _) if tag.eq_ignore_ascii_case(name) => Ok(true),
            End::Tag(tag, open) => {
                let line = self.line(open);
                self.stop(span, format!("expected </{tag}>, found </{name}>: the <{tag}> is from line {line}"))
            }
            End::Brace(open) => {
                let line = self.line(open);
                self.stop(
                    span,
                    format!("</{name}> closes nothing in this block, whose `{{` is from line {line}: a block has whole elements"),
                )
            }
            End::View => self.stop(span, format!("</{name}> closes nothing")),
        }
    }

    // ---- attributes ----

    fn attributes(&mut self, tag: &str) -> Read<(Vec<Attribute>, bool)> {
        let open = self.at - tag.len() - 1;
        let mut out: Vec<Attribute> = vec![];
        loop {
            self.space();
            let at = self.at;
            let sign = Span::new(at, at + 1);
            match self.byte(0) {
                b'>' => {
                    self.at += 1;
                    return Ok((out, false));
                }
                b'/' if self.byte(1) == b'>' => {
                    self.at += 2;
                    return Ok((out, true));
                }
                b'@' => {
                    return self.stop(sign, "logic stands between tags. An attribute that is there or not is written selected={condition}")
                }
                b'{' => return self.stop(sign, "a value in a tag needs the name of its attribute: class={name}"),
                b if name_byte(b) && !b.is_ascii_digit() => {}
                _ => return self.stop(Span::new(open, open + 1 + tag.len()), format!("expected an attribute or `>` in <{tag}>")),
            }
            let len = self.rest().bytes().take_while(|b| name_byte(*b)).count();
            let name = Name { text: self.rest()[..len].into(), span: Span::new(at, at + len) };
            self.at += len;
            if out.iter().any(|a| a.name.text.eq_ignore_ascii_case(&name.text)) {
                self.wrong(name.span, format!("{} is there twice in <{tag}>", name.text));
            }
            let after = self.at;
            self.space();
            let value = if self.byte(0) == b'=' {
                self.at += 1;
                self.space();
                Some(self.value(&name)?)
            } else {
                self.at = after;
                None
            };
            out.push(Attribute { name, value });
        }
    }

    fn value(&mut self, name: &Name) -> Read<Vec<Bit>> {
        let at = self.at;
        let quote = self.byte(0);
        if quote == b'{' {
            self.at += 1;
            return Ok(self.hole()?.map(Bit::Value).into_iter().collect());
        }
        if !matches!(quote, b'"' | b'\'') {
            let len = self.rest().bytes().take_while(|b| !b.is_ascii_whitespace() && !b"\"'=<>`{}".contains(b)).count();
            if len == 0 {
                return self.stop(name.span, format!("expected a value after {}=, in quotes or as {{value}}", name.text));
            }
            // `<a href=/x/>`: the slash belongs to the value, as in a browser.
            self.at += len;
            return Ok(vec![Bit::Text(self.src[at..at + len].into(), Span::new(at, at + len))]);
        }
        self.at += 1;
        let mut out = vec![];
        loop {
            let from = self.at;
            let Some(len) = self.rest().bytes().position(|b| b == quote || b == b'{') else {
                return self.stop(Span::new(at, at + 1), format!("the value of {} is not closed", name.text));
            };
            if len > 0 {
                out.push(Bit::Text(self.rest()[..len].into(), Span::new(from, from + len)));
            }
            self.at += len + 1;
            if self.src.as_bytes()[self.at - 1] == quote {
                return Ok(out);
            }
            if let Some(value) = self.hole()? {
                out.push(Bit::Value(value));
            }
        }
    }

    // ---- elements ----

    fn element(&mut self, name: &str, open: usize, attributes: Vec<Attribute>, alone: bool, around: Around, sink: &mut Sink) -> Read<()> {
        let tag = name.to_ascii_lowercase();
        sink.text("<", open);
        sink.text(name, open);
        let kind = self.write_attributes(&tag, attributes, sink);
        sink.text(">", open);
        if VOID.contains(&tag.as_str()) {
            return Ok(());
        }
        if !alone {
            let inside = inside(&tag);
            if inside == Inside::Raw {
                self.raw(name, open, &tag, &kind, sink)?;
            } else {
                let around = Around { inside, spaces: around.spaces || matches!(tag.as_str(), "pre" | "textarea") };
                self.content(End::Tag(name, open), around, sink)?;
            }
        }
        sink.text("</", self.at);
        sink.text(name, self.at);
        sink.text(">", self.at);
        Ok(())
    }

    /// Gives the `type` of a script.
    fn write_attributes(&mut self, tag: &str, attributes: Vec<Attribute>, sink: &mut Sink) -> String {
        let fixed = |name: &str| {
            let found = attributes.iter().find(|a| a.name.text.eq_ignore_ascii_case(name))?;
            match found.value.as_deref() {
                Some([Bit::Text(text, _)]) => Some(text.trim().to_ascii_lowercase()),
                _ => None,
            }
        };
        let kind = fixed("type").unwrap_or_default();
        let refresh = tag == "meta" && fixed("http-equiv").is_some_and(|v| v == "refresh");
        let has = |name: &str| attributes.iter().any(|a| a.name.text.eq_ignore_ascii_case(name));
        let (own_action, own_method) = (has("action"), has("method"));
        let mut listens = false;
        for Attribute { name, value } in attributes {
            let lower = name.text.to_ascii_lowercase();
            let bits = value.unwrap_or_default();
            let values = bits.iter().any(|b| matches!(b, Bit::Value(_)));
            if let Some(event) = lower.strip_prefix("on:") {
                // A browser keeps the first of two attributes with one name, so a second one would never be heard.
                if std::mem::replace(&mut listens, true) {
                    self.wrong(
                        name.span,
                        format!("{} is a second on: attribute, and an element has one: put it on an element inside", name.text),
                    );
                    continue;
                }
                let form = tag == "form" && event == "submit";
                if form && !own_action {
                    // Without JavaScript the browser sends the form to the same place.
                    self.quoted("action", Place::Address, copy(&bits), sink);
                }
                if form && !own_method {
                    sink.text(" method=\"post\"", name.span.start as usize);
                }
                self.quoted("data-tanda-action", Place::Address, bits, sink);
                sink.text(&format!(" data-tanda-event=\"{event}\""), name.span.start as usize);
                continue;
            }
            let mut place = place(tag, &lower);
            if refresh && lower == "content" {
                place = Place::Never("it can lead anywhere: answer with a redirection instead");
            }
            if tag == "script" && lower == "type" {
                place = Place::Never("it decides how the text between the tags is read");
            }
            if let (Place::Never(why), true) = (place, values) {
                self.wrong(name.span, format!("no value can stand in {}: {why}", name.text));
                continue;
            }
            if bits.is_empty() {
                sink.text(" ", name.span.start as usize);
                sink.text(&name.text, name.span.start as usize);
                continue;
            }
            self.quoted(&name.text, place, bits, sink);
        }
        kind
    }

    /// ` name="value"`
    fn quoted(&mut self, name: &str, place: Place, mut bits: Vec<Bit>, sink: &mut Sink) {
        if let [Bit::Value(_)] = bits.as_slice() {
            // One value alone also decides whether the attribute is there.
            let Some(Bit::Value(value)) = bits.pop() else { return };
            let span = value.span;
            let how = match place {
                Place::Address => "html.attr_url",
                Place::Style => "html.attr_css",
                _ => "html.attr",
            };
            return sink.value(call(how, vec![text(name, span), value], span));
        }
        let at = |bit: &Bit| match bit {
            Bit::Text(_, span) => span.start as usize,
            Bit::Value(value) => value.span.start as usize,
        };
        let from = bits.first().map_or(self.at, at);
        sink.text(&format!(" {name}=\""), from);
        let several = bits.len() > 1;
        for (i, bit) in bits.into_iter().enumerate() {
            match bit {
                Bit::Text(text, span) => {
                    let scheme = text.trim_start().to_ascii_lowercase();
                    if several
                        && i == 0
                        && place == Place::Address
                        && (scheme.starts_with("javascript:") || scheme.starts_with("vbscript:"))
                    {
                        self.wrong(span, "no value can stand in this address, because it is code: use a script and a data- attribute");
                    }
                    sink.text(&text.replace('"', "&quot;"), span.start as usize);
                }
                Bit::Value(value) => {
                    let span = value.span;
                    let how = match place {
                        Place::Address if i == 0 => "html.url",
                        Place::Address => "html.url_part",
                        Place::Style => "html.css",
                        _ => "html.part",
                    };
                    sink.value(call(how, vec![value], span));
                }
            }
        }
        sink.text("\"", self.at);
    }

    /// `script` and `style`: the text as it stands, up to the closing tag
    fn raw(&mut self, name: &str, open: usize, tag: &str, kind: &str, sink: &mut Sink) -> Read<()> {
        let end = format!("</{tag}");
        let data = tag == "script" && (kind.ends_with("json") || matches!(kind, "importmap" | "speculationrules"));
        let stop = loop {
            // Again after each value, because a text in it may have this tag too.
            let Some(len) = self.rest().to_ascii_lowercase().find(&end) else {
                return self.stop(Span::new(open, open + 1 + name.len()), format!("<{name}> is not closed, expected </{name}>"));
            };
            let stop = self.at + len;
            let Some(next) = self.src[self.at..stop].find("@{") else { break stop };
            sink.text(&self.src[self.at..self.at + next], self.at);
            self.at += next + 2;
            let begin = self.at - 2;
            let Some(value) = self.hole()? else { continue };
            let span = value.span;
            match tag {
                "style" => sink.value(call("html.css", vec![value], span)),
                _ if data => sink.value(call("html.data", vec![value], span)),
                _ => self.wrong(
                    Span::new(begin, self.at),
                    "no value can stand in code: write <script type=\"application/json\" id=\"data\">@{value}</script>, and read it with JSON.parse(document.getElementById(\"data\").textContent)",
                ),
            }
        };
        sink.text(&self.src[self.at..stop], self.at);
        self.at = stop;
        self.closing(End::Tag(name, open)).map(|_| ())
    }

    // ---- components ----

    fn use_component(
        &mut self,
        name: &str,
        open: usize,
        attributes: Vec<Attribute>,
        alone: bool,
        around: Around,
        sink: &mut Sink,
    ) -> Read<()> {
        let tag = Name { text: name.into(), span: Span::new(open + 1, open + 1 + name.len()) };
        let mut args = vec![];
        for Attribute { name, value } in attributes {
            let span = name.span;
            let value = match value {
                None => Some(made(ExprKind::Bool(true), span)),
                Some(bits) => self.argument(bits, span),
            };
            args.extend(value.map(|value| (name, value)));
        }
        let (mut children, mut sections) = (None, vec![]);
        if !alone {
            let mut inner = Sink::with_sections();
            let from = self.at;
            self.content(End::Tag(name, open), Around { inside: Inside::Markup, ..around }, &mut inner)?;
            sections = inner.sections.take().unwrap_or_default();
            if !inner.is_blank() {
                let span = Span::new(from, self.at);
                children = Some(made(ExprKind::Block(inner.node(span)), span));
            }
        }
        if let Some(value) = self.component(&tag, args, children, sections) {
            sink.value(call("html.value", vec![value], tag.span));
        }
        Ok(())
    }

    /// The value for a parameter of a component. It is no HTML yet, so `&amp;` is an `&`.
    fn argument(&mut self, mut bits: Vec<Bit>, span: Span) -> Option<Expr> {
        if let [Bit::Value(_)] = bits.as_slice() {
            let Some(Bit::Value(value)) = bits.pop() else { return None };
            return Some(value);
        }
        let mut parts = vec![];
        let mut whole = span;
        for bit in bits {
            match bit {
                Bit::Text(text, at) => {
                    whole = at;
                    match decode(&text) {
                        Ok(text) => parts.push(Part::Text(text)),
                        Err(name) => {
                            self.wrong(at, format!("{name} is not known here: write the character itself"));
                            return None;
                        }
                    }
                }
                Bit::Value(value) => parts.push(Part::Value(value, None)),
            }
        }
        Some(match parts.pop() {
            None => text("", span),
            Some(Part::Text(only)) if parts.is_empty() => text(only, whole),
            Some(last) => {
                parts.push(last);
                made(ExprKind::Interp(parts), span)
            }
        })
    }
}

/// The value of `on:submit` stands in two attributes.
fn copy(bits: &[Bit]) -> Vec<Bit> {
    let one = |bit: &Bit| match bit {
        Bit::Text(text, span) => Bit::Text(text.clone(), *span),
        Bit::Value(value) => Bit::Value(value.clone()),
    };
    bits.iter().map(one).collect()
}

/// In a `textarea` or `title` only its own closing tag is one.
fn closes(rest: &str, end: End) -> bool {
    let End::Tag(tag, _) = end else { return false };
    let Some(rest) = rest.strip_prefix("</") else { return false };
    rest.len() > tag.len() && rest.as_bytes()[..tag.len()].eq_ignore_ascii_case(tag.as_bytes()) && !name_byte(rest.as_bytes()[tag.len()])
}
