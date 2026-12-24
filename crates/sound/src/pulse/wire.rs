//! The messages of PulseAudio. Each has a head of five numbers. Then come samples, or fields that each begin with a letter for their
//! kind. All numbers are big-endian; only the samples are as the stream says.
use crate::Error;
use std::io::{Read, Write};
use std::time::Duration;

pub(crate) const HEAD: usize = 20;

pub(crate) fn head(out: &mut Vec<u8>, size: usize, channel: u32) {
    // The last three are where in the stream it goes: right after the one before.
    out.extend([size as u32, channel, 0, 0, 0].iter().flat_map(|n| n.to_be_bytes()));
}

/// Its size, and what it belongs to
pub(crate) fn read_head(head: &[u8; HEAD]) -> (usize, u32) {
    let [a, b, c, d, e, f, g, h, ..] = *head;
    (u32::from_be_bytes([a, b, c, d]) as usize, u32::from_be_bytes([e, f, g, h]))
}

#[derive(Default)]
pub(crate) struct Message(pub Vec<u8>);

impl Message {
    fn put(mut self, kind: u8, bytes: &[u8]) -> Message {
        self.0.push(kind);
        self.0.extend(bytes);
        self
    }

    pub fn u32(self, value: u32) -> Message {
        self.put(b'L', &value.to_be_bytes())
    }

    pub fn flag(self, value: bool) -> Message {
        self.put(if value { b'1' } else { b'0' }, &[])
    }

    pub fn flags(self, values: &[bool]) -> Message {
        values.iter().fold(self, |m, v| m.flag(*v))
    }

    pub fn no_text(self) -> Message {
        self.put(b'N', &[])
    }

    pub fn bytes(mut self, bytes: &[u8]) -> Message {
        self = self.put(b'x', &(bytes.len() as u32).to_be_bytes());
        self.0.extend(bytes);
        self
    }

    pub fn format(self, format: u8, channels: u8, rate: u32) -> Message {
        let [a, b, c, d] = rate.to_be_bytes();
        self.put(b'a', &[format, channels, a, b, c, d])
    }

    pub fn channels(mut self, places: &[u8]) -> Message {
        self = self.put(b'm', &[places.len() as u8]);
        self.0.extend(places);
        self
    }

    pub fn volumes(mut self, volumes: &[u32]) -> Message {
        self = self.put(b'v', &[volumes.len() as u8]);
        self.0.extend(volumes.iter().flat_map(|v| v.to_be_bytes()));
        self
    }

    /// Texts with names. As bytes they end in a zero.
    pub fn properties(mut self, list: &[(&str, &str)]) -> Message {
        self = self.put(b'P', &[]);
        for (name, text) in list {
            let (name, text) = ([name.as_bytes(), &[0]].concat(), [text.as_bytes(), &[0]].concat());
            self = self.put(b't', &name).u32(text.len() as u32).bytes(&text);
        }
        self.no_text()
    }
}

/// Reads fields from the front. One that is missing or of another kind is an error.
pub(crate) trait Fields {
    fn u32(&mut self) -> Result<u32, Error>;
}

impl Fields for &[u8] {
    fn u32(&mut self) -> Result<u32, Error> {
        let [b'L', a, b, c, d, rest @ ..] = *self else { return Err(super::lost("it sent a message that makes no sense")) };
        *self = rest;
        Ok(u32::from_be_bytes([*a, *b, *c, *d]))
    }
}

/// A socket
pub(crate) trait Stream: Read + Write + Send {
    fn patience(&self, read: Duration, write: Duration) -> std::io::Result<()>;
}

impl Stream for std::os::unix::net::UnixStream {
    fn patience(&self, read: Duration, write: Duration) -> std::io::Result<()> {
        self.set_read_timeout(Some(read)).and(self.set_write_timeout(Some(write)))
    }
}

impl Stream for std::net::TcpStream {
    fn patience(&self, read: Duration, write: Duration) -> std::io::Result<()> {
        self.set_read_timeout(Some(read)).and(self.set_write_timeout(Some(write)))
    }
}
