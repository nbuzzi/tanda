//! The outside of a message: `Content-Length: 42`, an empty line, and 42 bytes of JSON.
use serde_json::Value;
use std::io::{self, BufRead, Read, Write};

/// Nobody edits a program of this size, and a wrong number should not take all memory.
const MOST: usize = 256 << 20;

pub enum Message {
    Json(Value),
    /// The bytes were no JSON. The next message can still be read.
    Broken(String),
}

/// None at the end of the input.
pub fn read(input: &mut impl BufRead) -> io::Result<Option<Message>> {
    let wrong = |text: &str| io::Error::new(io::ErrorKind::InvalidData, text.to_string());
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.by_ref().take(8192).read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            if length.is_some() {
                break;
            }
            continue;
        }
        let (name, value) = line.split_once(':').ok_or_else(|| wrong("a header without `:`"))?;
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse::<usize>().map_err(|_| wrong("Content-Length is not a number"))?);
        }
    }
    let length = length.filter(|n| *n <= MOST).ok_or_else(|| wrong("the message is too large"))?;
    let mut bytes = vec![];
    if input.by_ref().take(length as u64).read_to_end(&mut bytes)? < length {
        return Ok(None);
    }
    Ok(Some(match serde_json::from_slice(&bytes) {
        Ok(json) => Message::Json(json),
        Err(e) => Message::Broken(e.to_string()),
    }))
}

pub fn write(output: &mut impl Write, message: &Value) -> io::Result<()> {
    let text = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n{text}", text.len())?;
    output.flush()
}
