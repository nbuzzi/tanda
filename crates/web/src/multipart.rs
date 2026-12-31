//! `multipart/form-data` (RFC 7578, with the boundaries of RFC 2046, 5.1): the body of a form that sends files.
//!
//! It works on a body that is whole in memory and copies no data: each part points into the body. The number of parts and the headers of
//! each have limits, and so does each file. The size of all of it is that of the body, which `request` limits. It does one pass over the
//! bytes, has no recursion (a part that is multipart itself stays bytes) and decodes nothing.
use crate::request::{header_line, Refusal};

/// The most parts of one body, unless the caller gives another limit.
pub const MAX_PARTS: usize = 100;
/// The most bytes of the header lines of one part, with their line ends, unless the caller gives another limit.
pub const MAX_PART_HEADER: usize = 8 * 1024;
/// The most bytes of a boundary (RFC 2046, 5.1.1).
const MAX_BOUNDARY: usize = 70;
/// The most bytes of the name that `safe_name` gives.
const MAX_NAME: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub parts: usize,
    /// Bytes of one file
    pub file: usize,
    /// Bytes of the header lines of one part
    pub header: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { parts: MAX_PARTS, file: usize::MAX, header: MAX_PART_HEADER }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part<'a> {
    /// The name of the field
    pub name: String,
    /// For a part with a `filename`, which is a file
    pub file: Option<FileName>,
    pub data: &'a [u8],
}

/// What the client says about a file. Neither text is to be trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileName {
    /// One harmless name of a file, see `safe_name`
    pub name: String,
    /// `type/subtype` in small letters, see `safe_type`
    pub kind: String,
}

fn bad(reason: impl Into<String>) -> Refusal {
    Refusal::new(400, reason)
}

/// The boundary of a `Content-Type` that says `multipart/form-data`.
pub fn boundary(content_type: &str) -> Result<String, Refusal> {
    let (kind, rest) = content_type.split_once(';').unwrap_or((content_type, ""));
    if !kind.trim().eq_ignore_ascii_case("multipart/form-data") {
        return Err(bad("the Content-Type is not multipart/form-data"));
    }
    let mut found = None;
    for (name, value) in parameters(rest)? {
        if name == "boundary" && found.replace(value).is_some() {
            return Err(bad("the Content-Type has two boundaries"));
        }
    }
    let Some(found) = found else { return Err(bad("the Content-Type has no boundary")) };
    let fits = |b: u8| b.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&b);
    if found.is_empty() || found.len() > MAX_BOUNDARY || found.ends_with(' ') || !found.bytes().all(fits) {
        return Err(bad("the boundary of the Content-Type is not 1 to 70 of the signs that a boundary has"));
    }
    Ok(found)
}

/// `name=value; other="a b"`, with names in small letters. In a quoted value `\"` and `\\` are one sign, and any other `\` stays, as the
/// names of files of some clients have it.
fn parameters(mut text: &str) -> Result<Vec<(String, String)>, Refusal> {
    const MOST: usize = 16;
    let wrong = || bad("a header has parameters that cannot be read");
    let space = [' ', '\t'];
    let mut out = vec![];
    loop {
        text = text.trim_start_matches([' ', '\t', ';']);
        if text.is_empty() {
            return Ok(out);
        }
        if out.len() == MOST {
            return Err(bad("a header has too many parameters"));
        }
        let (name, rest) = text.split_once('=').ok_or_else(wrong)?;
        let name = name.trim_end_matches(space);
        if name.is_empty() || !crate::request::is_token(name.as_bytes()) {
            return Err(wrong());
        }
        let rest = rest.trim_start_matches(space);
        let value = match rest.strip_prefix('"') {
            Some(quoted) => {
                let mut value = String::new();
                let mut signs = quoted.char_indices().peekable();
                let end = loop {
                    match signs.next() {
                        None => return Err(wrong()),
                        Some((at, '"')) => break at + 1,
                        Some((_, '\\')) => match signs.peek() {
                            Some(&(_, c @ ('"' | '\\'))) => {
                                value.push(c);
                                signs.next();
                            }
                            _ => value.push('\\'),
                        },
                        Some((_, c)) => value.push(c),
                    }
                };
                text = quoted[end..].trim_start_matches(space);
                if !(text.is_empty() || text.starts_with(';')) {
                    return Err(wrong());
                }
                value
            }
            None => {
                let end = rest.find(';').unwrap_or(rest.len());
                text = &rest[end..];
                rest[..end].trim_end_matches(space).to_string()
            }
        };
        out.push((name.to_ascii_lowercase(), value));
    }
}

/// Where `needle` begins in `bytes`. It begins with CR, which it has nowhere else, so no two places overlap and one pass is enough.
fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    let mut at = 0;
    while at + needle.len() <= bytes.len() {
        at += bytes[at..=bytes.len() - needle.len()].iter().position(|&b| b == b'\r')?;
        if bytes[at..].starts_with(needle) {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// The parts of a body, in their order. A part for which no file was chosen, with an empty name and nothing in it, counts and is left out.
pub fn parse<'a>(body: &'a [u8], boundary: &str, limits: &Limits) -> Result<Vec<Part<'a>>, Refusal> {
    let delimiter = format!("\r\n--{boundary}").into_bytes();
    let cut = || bad("the body ends before its last boundary");
    // Browsers and other clients begin with the first boundary, without a preamble.
    let mut rest = body.strip_prefix(&delimiter[2..]).ok_or_else(|| bad("the body does not begin with its boundary"))?;
    let (mut out, mut count) = (vec![], 0);
    loop {
        // RFC 2046, 5.1.1: what stands after the last boundary is ignored.
        if rest.starts_with(b"--") {
            return Ok(out);
        }
        rest = rest.strip_prefix(b"\r\n").ok_or_else(|| bad("after a boundary comes neither a line end nor --"))?;
        count += 1;
        if count > limits.parts {
            return Err(Refusal::new(413, format!("the body has more than the limit of {} parts", limits.parts)));
        }
        let (mut disposition, mut kind, mut used) = (None, None, 0usize);
        let long = || Refusal::new(413, format!("the headers of a part are longer than the limit of {} bytes", limits.header));
        loop {
            // Looked for no further than the limit reaches.
            let room = limits.header.saturating_sub(used).saturating_add(2);
            let window = &rest[..rest.len().min(room)];
            let Some(end) = window.windows(2).position(|two| two == b"\r\n") else {
                if window.len() == room {
                    return Err(long());
                }
                return Err(cut());
            };
            let line = &rest[..end];
            rest = &rest[end + 2..];
            if line.is_empty() {
                break;
            }
            used += end + 2;
            if used > limits.header {
                return Err(long());
            }
            if line.iter().any(|&b| b == b'\r' || b == b'\n') {
                return Err(bad("a line of the headers of a part has a CR or an LF alone"));
            }
            let (name, value) = header_line(line)?;
            if name.eq_ignore_ascii_case("content-disposition") {
                if disposition.replace(value).is_some() {
                    return Err(bad("a part has two Content-Disposition"));
                }
            } else if name.eq_ignore_ascii_case("content-type") {
                if kind.replace(value).is_some() {
                    return Err(bad("a part has two Content-Type"));
                }
            } else if name.eq_ignore_ascii_case("content-transfer-encoding")
                && !["7bit", "8bit", "binary"].iter().any(|plain| value.eq_ignore_ascii_case(plain))
            {
                // RFC 7578, 4.7: not to be used. Kept as it is, it would be data that nobody has sent.
                return Err(bad("a part has a Content-Transfer-Encoding, which is not decoded here"));
            }
        }
        let Some(disposition) = disposition else { return Err(bad("a part has no Content-Disposition")) };
        let (name, file_name) = disposed(&disposition)?;
        let end = find(rest, &delimiter).ok_or_else(cut)?;
        let data = &rest[..end];
        rest = &rest[end + delimiter.len()..];
        let file = match file_name {
            // A field for a file in which none was chosen.
            Some(chosen) if chosen.is_empty() && data.is_empty() => continue,
            Some(chosen) => {
                if data.len() > limits.file {
                    return Err(Refusal::new(413, format!("a file is longer than the limit of {} bytes", limits.file)));
                }
                Some(FileName { name: safe_name(&chosen), kind: safe_type(kind.as_deref().unwrap_or("")) })
            }
            None => None,
        };
        out.push(Part { name, file, data });
    }
}

/// The name of the field, and that of the file when there is one
fn disposed(value: &str) -> Result<(String, Option<String>), Refusal> {
    let (kind, rest) = value.split_once(';').unwrap_or((value, ""));
    if !kind.trim().eq_ignore_ascii_case("form-data") {
        return Err(bad("the Content-Disposition of a part is not form-data"));
    }
    let (mut name, mut file, mut extended) = (None, None, None);
    for (key, value) in parameters(rest)? {
        let twice = match key.as_str() {
            "name" => name.replace(value).is_some(),
            "filename" => file.replace(value).is_some(),
            // RFC 7578, 4.2: not to be used, and common clients send it beside `filename`. It is never read, so there is one name of a
            // file. It has to end where every reader sees its end, so only the signs that RFC 8187 writes it with are let through.
            "filename*" if value.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~%'".contains(&b)) => {
                extended.replace(value).is_some()
            }
            "filename*" | "name*" => return Err(bad("a part has a name in the form of RFC 5987 that is not accepted")),
            _ => false,
        };
        if twice {
            return Err(bad("a Content-Disposition says a name twice"));
        }
    }
    if extended.is_some() && file.is_none() {
        return Err(bad("a part has filename* without filename, which alone is not accepted"));
    }
    match name {
        Some(name) => Ok((name, file)),
        None => Err(bad("a part has no name")),
    }
}

/// What a client calls a file, as one harmless name: joined to a folder it stays inside of that folder on every system. It is what follows
/// the last `/` or `\`, without control characters and the signs that turn the direction of a text, with `_` for `<>:"|?*`, without dots
/// and spaces at either end, not beginning with `-`, with `_` before a name that Windows keeps for a device, and at most 200 bytes with
/// the ending kept. What is left of nothing is `upload`.
pub fn safe_name(sent: &str) -> String {
    let last = sent.rsplit(['/', '\\']).next().unwrap_or("");
    let hidden = |c: char| {
        c.is_control() || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let mapped: String = last.chars().filter(|&c| !hidden(c)).map(|c| if "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let edge = |c: char| c == '.' || c.is_whitespace();
    let mut name = mapped.trim_matches(edge).to_string();
    if name.len() > MAX_NAME {
        let ending = match name.rfind('.') {
            Some(at) if name.len() - at <= 16 => name[at..].to_string(),
            _ => String::new(),
        };
        let mut end = MAX_NAME - ending.len();
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
        name.truncate(name.trim_end_matches(edge).len());
        name.push_str(&ending);
        name = name.trim_matches(edge).to_string();
    }
    if name.is_empty() {
        return "upload".to_string();
    }
    if name.starts_with('-') {
        name.replace_range(..1, "_");
    }
    if is_device(&name) {
        name.insert(0, '_');
        // The `_` can be one byte too many. With it the name is no device, so this happens once.
        if name.len() > MAX_NAME {
            return safe_name(&name);
        }
    }
    name
}

/// `CON`, `nul.txt`, `COM1`: on Windows these are devices, whatever folder and ending they have.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| {
        let mut rest = stem.strip_prefix(prefix).map(str::chars).into_iter().flatten();
        matches!((rest.next(), rest.next()), (Some('0'..='9' | '¹' | '²' | '³'), None))
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT")
}

/// What the client calls the kind of a file: `type/subtype` in small letters without parameters, or `application/octet-stream`.
pub fn safe_type(sent: &str) -> String {
    let kind = sent.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let token = |part: &str| crate::request::is_token(part.as_bytes());
    match kind.split_once('/') {
        Some((main, sub)) if kind.len() <= 127 && token(main) && token(sub) => kind,
        _ => "application/octet-stream".to_string(),
    }
}
