//! `f"{x:>8}"`: the useful part of the formats of Rust, and `,` for thousands.
use crate::{bad, kind, quote, room, show, text};
use std::sync::Arc;
use tanda_core::value::Record;
use tanda_core::{Error, Type, Value};

/// `[[fill]align][sign][#][0][width][,][.precision][kind]` with `<^>` to align, and `x X b o e E ?` as kinds. `d`, `f` and `s`, which other
/// languages write, are accepted for numbers without and with decimals and for text.
#[derive(Debug, Default, PartialEq)]
struct Spec {
    fill: Option<char>,
    align: Option<char>,
    plus: bool,
    alternate: bool,
    zero: bool,
    width: usize,
    thousands: bool,
    precision: Option<usize>,
    kind: Option<char>,
}

const MAX_DECIMALS: i64 = 1000;

fn parse(spec: &str) -> Option<Spec> {
    let chars: Vec<char> = spec.chars().collect();
    let (mut out, mut at) = (Spec::default(), 0);
    let is_align = |c: Option<&char>| matches!(c, Some('<' | '^' | '>'));
    if is_align(chars.get(1)) {
        (out.fill, out.align, at) = (Some(chars[0]), Some(chars[1]), 2);
    } else if is_align(chars.first()) {
        (out.align, at) = (Some(chars[0]), 1);
    }
    let take = |at: &mut usize, c: char| {
        let found = chars.get(*at) == Some(&c);
        *at += usize::from(found);
        found
    };
    out.plus = take(&mut at, '+');
    if !out.plus {
        take(&mut at, '-');
    }
    out.alternate = take(&mut at, '#');
    out.zero = take(&mut at, '0');
    let number = |at: &mut usize| {
        let start = *at;
        while chars.get(*at).is_some_and(char::is_ascii_digit) {
            *at += 1;
        }
        chars[start..*at].iter().collect::<String>()
    };
    let width = number(&mut at);
    if !width.is_empty() {
        out.width = width.parse().unwrap_or(usize::MAX);
    }
    out.thousands = take(&mut at, ',');
    if take(&mut at, '.') {
        out.precision = Some(number(&mut at).parse().ok()?);
    }
    if let Some(c) = chars.get(at) {
        if !"xXboeE?dfs".contains(*c) {
            return None;
        }
        (out.kind, at) = (Some(*c), at + 1);
    }
    (at == chars.len()).then_some(out)
}

/// Whether values of this type can be shown with this format, so that a mistake in it is found before the program runs.
pub fn check_format(spec: &str, ty: &Type) -> Result<(), Error> {
    let nothing = || Arc::new(vec![]);
    let sample = match ty {
        Type::Option(t) => return check_format(spec, t),
        // What it will be is not known: one kind of value has to go with it.
        Type::Json => {
            let samples = [Value::Int(0), Value::Float(0.0), Value::str("")];
            let mut errors = samples.iter().filter_map(|v| format(v, spec).err());
            return if errors.by_ref().count() < samples.len() { Ok(()) } else { format(&samples[0], spec).map(|_| ()) };
        }
        Type::Unit => Value::Unit,
        Type::Bool => Value::Bool(false),
        Type::Int => Value::Int(0),
        Type::Float => Value::Float(0.0),
        Type::Str => Value::str(""),
        Type::Range => Value::Range(0, 0),
        Type::List(_) => Value::list(vec![]),
        Type::Map(..) => Value::Map(Arc::default()),
        Type::Tuple(_) => Value::Tuple(nothing()),
        Type::Result(..) => Value::Ok(Arc::new(Value::Unit)),
        Type::Record(_) => Value::Record(Arc::new(Record { name: None, names: Arc::from([]), fields: vec![] })),
        // Refused elsewhere, or without a value to try
        _ => return Ok(()),
    };
    format(&sample, spec).map(|_| ())
}

/// A number with exactly this many decimals.
pub fn decimals(x: f64, count: i64) -> Result<String, Error> {
    if !(0..=MAX_DECIMALS).contains(&count) {
        return Err(Error::new("R001", format!("{count} decimals; 0 to {MAX_DECIMALS} are possible")));
    }
    Ok(format!("{x:.*}", count as usize))
}

/// Shows a value as the text after `:` in an f-string asks for. Numbers stand on the right and everything else on the left when nothing
/// is said. An Int with a precision gets decimals: `{5:.2}` is `5.00`.
pub fn format(value: &Value, spec: &str) -> Result<String, Error> {
    if let Value::Some(v) = value {
        if !spec.trim_end().ends_with('?') {
            return format(v, spec);
        }
    }
    let unknown = || bad(format!("unknown format {}; it is [fill][<^>][+][#][0][width][,][.precision][x X b o e ?]", quote(spec)));
    let mut s = parse(spec.trim_end()).ok_or_else(unknown)?;
    if let Value::None = value {
        // An empty Option is shown as `None` in the width, whatever its value would have looked like.
        s = Spec { fill: s.fill, align: s.align, width: s.width, ..Spec::default() };
    }
    let refuse = |what: &str| bad(format!("format {} is for {what}, this is {}", quote(spec), kind(value)));
    room(s.width)?;
    let number = matches!(value, Value::Int(_) | Value::Float(_));
    if !number && (s.plus || s.zero || s.thousands || (s.alternate && s.kind != Some('?'))) {
        return Err(refuse("numbers"));
    }
    if s.alternate && !matches!(s.kind, Some('x' | 'X' | 'b' | 'o' | '?')) {
        return Err(refuse("x, X, b, o and ? of Int"));
    }
    if s.precision.is_some() && matches!(s.kind, Some('x' | 'X' | 'b' | 'o' | 'd' | '?')) {
        return Err(bad(format!("format {}: a precision does not go with this kind", quote(spec))));
    }
    if s.thousands && (s.zero || s.kind.is_some_and(|k| k != 'd' && k != 'f')) {
        return Err(bad(format!("format {}: , goes with plain numbers only, without 0 in front", quote(spec))));
    }
    let places = s.precision.map_or(Ok(None), |p| match value {
        Value::Str(_) => Ok(Some(p)),
        _ if p as u64 > MAX_DECIMALS as u64 => Err(bad(format!("format {}: at most {MAX_DECIMALS} decimals", quote(spec)))),
        _ => Ok(Some(p)),
    })?;
    // The sign, what stands between the sign and the digits, and the rest
    let (mut negative, mut prefix) = (false, "");
    let body = match (s.kind, value) {
        (Some('?'), v) if s.alternate => format!("{v:#?}"),
        (Some('?'), v) => format!("{v:?}"),
        (Some(k @ ('x' | 'X' | 'b' | 'o')), Value::Int(x)) => {
            if s.alternate {
                prefix = match k {
                    'b' => "0b",
                    'o' => "0o",
                    _ => "0x",
                };
            }
            match k {
                'x' => format!("{x:x}"),
                'X' => format!("{x:X}"),
                'b' => format!("{x:b}"),
                _ => format!("{x:o}"),
            }
        }
        (Some('x' | 'X' | 'b' | 'o' | 'd'), _) if !matches!(value, Value::Int(_)) => return Err(refuse("Int")),
        (Some('e' | 'E' | 'f'), _) if !number => return Err(refuse("numbers")),
        (Some(k @ ('e' | 'E')), v) => {
            let shown = match (v, places) {
                (Value::Int(x), None) => {
                    negative = *x < 0;
                    format!("{:e}", x.unsigned_abs())
                }
                (Value::Int(x), Some(p)) => {
                    negative = *x < 0;
                    format!("{:.p$e}", x.unsigned_abs())
                }
                (Value::Float(x), None) => {
                    negative = minus(*x);
                    format!("{:e}", x.abs())
                }
                (Value::Float(x), Some(p)) => {
                    negative = minus(*x);
                    format!("{:.p$e}", x.abs())
                }
                _ => return Err(refuse("numbers")),
            };
            if k == 'E' {
                shown.to_uppercase()
            } else {
                shown
            }
        }
        (Some('s'), _) if !matches!(value, Value::Str(_)) => return Err(refuse("Str")),
        (k, Value::Int(x)) => {
            negative = *x < 0;
            let decimals = places.or((k == Some('f')).then_some(6)).unwrap_or(0);
            let point = if decimals > 0 { "." } else { "" };
            format!("{}{point}{}", group(&x.unsigned_abs().to_string(), s.thousands), "0".repeat(decimals))
        }
        (k, Value::Float(x)) => {
            negative = minus(*x);
            let shown = match places.or((k == Some('f')).then_some(6)) {
                Some(p) => format!("{:.p$}", x.abs()),
                None => {
                    let mut out = String::new();
                    show::float(&mut out, x.abs());
                    out
                }
            };
            group(&shown, s.thousands)
        }
        (_, Value::Str(text)) => places.map_or_else(|| text.to_string(), |p| text.chars().take(p).collect()),
        _ if places.is_some() => return Err(refuse("numbers and text")),
        (_, v) => text(v),
    };
    let sign = if negative {
        "-"
    } else if s.plus {
        "+"
    } else {
        ""
    };
    let missing = s.width.saturating_sub(body.chars().count() + sign.len() + prefix.len());
    if s.zero && !matches!(value, Value::Float(x) if !x.is_finite()) {
        return Ok(format!("{sign}{prefix}{}{body}", "0".repeat(missing)));
    }
    let left = match s.align.unwrap_or(if number { '>' } else { '<' }) {
        '<' => 0,
        '^' => missing / 2,
        _ => missing,
    };
    let fill = |n: usize| std::iter::repeat_n(s.fill.unwrap_or(' '), n).collect::<String>();
    room(body.len().saturating_add(missing.saturating_mul(s.fill.unwrap_or(' ').len_utf8())))?;
    Ok(format!("{}{sign}{prefix}{body}{}", fill(left), fill(missing - left)))
}

fn minus(x: f64) -> bool {
    x.is_sign_negative() && !x.is_nan()
}

/// `1234567.891` as `1,234,567.891`
fn group(number: &str, thousands: bool) -> String {
    let whole = number.find(|c: char| !c.is_ascii_digit()).unwrap_or(number.len());
    if !thousands || number[whole..].contains('e') {
        return number.to_string();
    }
    let mut out = String::with_capacity(number.len() * 4 / 3 + 1);
    for (i, c) in number[..whole].char_indices() {
        if i > 0 && (whole - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out + &number[whole..]
}
