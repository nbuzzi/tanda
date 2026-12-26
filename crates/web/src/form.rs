//! Percent-decoding, and the pairs of `application/x-www-form-urlencoded`: the body of a form and the query of an address.
use std::fmt;

/// The most pairs that one form or one query may have.
pub const MAX_FORM_PAIRS: usize = 1000;

/// Why a text could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormError {
    /// A `%` that two hexadecimal digits do not follow, at this byte.
    Escape(usize),
    /// The bytes after decoding are not UTF-8.
    Utf8,
    /// More pairs than `MAX_FORM_PAIRS`.
    TooMany,
}

impl fmt::Display for FormError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            FormError::Escape(at) => write!(f, "at byte {at} a % has no two hexadecimal digits after it"),
            FormError::Utf8 => write!(f, "the text is not UTF-8 after decoding"),
            FormError::TooMany => write!(f, "there are more than {MAX_FORM_PAIRS} pairs"),
        }
    }
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Turns every `%XX` into its byte (RFC 3986, 2.1), and every `+` into a space when `plus_is_space` says so, as forms do.
pub fn percent_decode(text: &[u8], plus_is_space: bool) -> Result<Vec<u8>, FormError> {
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        match text[at] {
            b'%' => {
                let digits = (text.get(at + 1).copied().and_then(hex), text.get(at + 2).copied().and_then(hex));
                let (Some(high), Some(low)) = digits else { return Err(FormError::Escape(at)) };
                out.push(high << 4 | low);
                at += 3;
                continue;
            }
            b'+' if plus_is_space => out.push(b' '),
            other => out.push(other),
        }
        at += 1;
    }
    Ok(out)
}

/// The pairs of a form or a query, in their order: `a=1&b=x+y` gives `("a", "1")` and `("b", "x y")`.
///
/// A piece without `=` is a name with an empty value. An empty piece, as in `a=1&&b=2`, is passed over. Names may repeat.
pub fn parse_form(body: &[u8]) -> Result<Vec<(String, String)>, FormError> {
    let mut pairs = Vec::new();
    let mut start = 0;
    for piece in body.split(|&b| b == b'&') {
        let here = start;
        start += piece.len() + 1;
        if piece.is_empty() {
            continue;
        }
        if pairs.len() == MAX_FORM_PAIRS {
            return Err(FormError::TooMany);
        }
        let cut = piece.iter().position(|&b| b == b'=');
        let (name, value) = match cut {
            Some(cut) => (&piece[..cut], &piece[cut + 1..]),
            None => (piece, &piece[piece.len()..]),
        };
        let text = |part: &[u8], offset: usize| -> Result<String, FormError> {
            let bytes = percent_decode(part, true).map_err(|e| match e {
                FormError::Escape(at) => FormError::Escape(here + offset + at),
                other => other,
            })?;
            String::from_utf8(bytes).map_err(|_| FormError::Utf8)
        };
        pairs.push((text(name, 0)?, text(value, name.len() + 1)?));
    }
    Ok(pairs)
}
