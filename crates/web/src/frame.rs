//! Frames of WebSocket (RFC 6455, 5): reading one from bytes, and writing one. `conn` makes messages out of frames.
use std::fmt;

/// The most bytes of the payload of a control frame: close, ping and pong (RFC 6455, 5.5).
pub const MAX_CONTROL: usize = 125;
/// The most bytes of one message that `conn::Connection` puts together, unless the caller gives another limit.
pub const MAX_MESSAGE: usize = 1024 * 1024;

/// What a frame is (RFC 6455, 5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opcode {
    Continuation = 0,
    Text = 1,
    Binary = 2,
    Close = 8,
    Ping = 9,
    Pong = 10,
}

impl Opcode {
    /// Close, ping and pong: frames about the connection, which may come between the parts of a message.
    pub fn is_control(self) -> bool {
        self as u8 >= 8
    }

    fn from_number(number: u8) -> Option<Opcode> {
        [Opcode::Continuation, Opcode::Text, Opcode::Binary, Opcode::Close, Opcode::Ping, Opcode::Pong]
            .into_iter()
            .find(|o| *o as u8 == number)
    }
}

/// Which side reads. A server reads frames of a client, which have a mask. A client reads frames of a server, which have none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Server,
    Client,
}

/// One frame, with its payload unmasked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// This is the last frame of its message.
    pub fin: bool,
    pub opcode: Opcode,
    pub payload: Vec<u8>,
}

/// What the other side did wrong. The connection ends with the close code of `code()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// One of the three reserved bits is set, and no extension was agreed on.
    Reserved,
    /// An opcode without a meaning.
    Opcode(u8),
    /// A frame of a client without a mask.
    NotMasked,
    /// A frame of a server with a mask.
    Masked,
    /// A length that is not written in its shortest form, or with its highest bit set.
    Length,
    /// A control frame with more than 125 bytes.
    ControlTooLong,
    /// A control frame that is not the last frame of itself.
    ControlSplit,
    /// A continuation, and no message is open.
    Continuation,
    /// A new message begins before the one before it ended.
    Interleaved,
    /// A close frame with one byte: a close code has two.
    CloseLength,
    /// A close code that may not be sent.
    CloseCode(u16),
    /// A text message or the reason of a close that is not UTF-8.
    Utf8,
    /// A frame or a message that is longer than the limit.
    TooBig,
}

impl Fault {
    /// The close code that tells the other side about this fault (RFC 6455, 7.4.1): 1002 for a broken protocol, 1007 for
    /// data that does not fit its type, 1009 for too big.
    pub fn code(self) -> u16 {
        match self {
            Fault::Utf8 => 1007,
            Fault::TooBig => 1009,
            _ => 1002,
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Fault::Reserved => write!(f, "a frame has a reserved bit set"),
            Fault::Opcode(number) => write!(f, "a frame has the unknown opcode {number}"),
            Fault::NotMasked => write!(f, "a frame of a client has no mask"),
            Fault::Masked => write!(f, "a frame of a server has a mask"),
            Fault::Length => write!(f, "the length of a frame is not in its shortest form"),
            Fault::ControlTooLong => write!(f, "a control frame has more than {MAX_CONTROL} bytes"),
            Fault::ControlSplit => write!(f, "a control frame is split"),
            Fault::Continuation => write!(f, "a continuation came, and no message is open"),
            Fault::Interleaved => write!(f, "a new message began before the last one ended"),
            Fault::CloseLength => write!(f, "a close frame has one byte, and a close code has two"),
            Fault::CloseCode(code) => write!(f, "the close code {code} may not be sent"),
            Fault::Utf8 => write!(f, "a text is not UTF-8"),
            Fault::TooBig => write!(f, "a message is longer than the limit"),
        }
    }
}

/// Reads one frame from the start of `bytes`: the frame and how many bytes it used, or `None` when it is not complete yet.
///
/// `role` is who reads. `max_payload` is the most bytes that a data frame may carry: a longer one is `Fault::TooBig` as soon
/// as its header is there, so nobody waits for bytes that would not be kept. A fault is told as early as the bytes show it.
pub fn parse_frame(bytes: &[u8], role: Role, max_payload: usize) -> Result<Option<(Frame, usize)>, Fault> {
    let Some(&first) = bytes.first() else { return Ok(None) };
    // RFC 6455, 5.2: the three bits after FIN are 0 unless an extension gives them a meaning. None does here.
    if first & 0x70 != 0 {
        return Err(Fault::Reserved);
    }
    let Some(opcode) = Opcode::from_number(first & 0x0f) else { return Err(Fault::Opcode(first & 0x0f)) };
    let fin = first & 0x80 != 0;
    // 5.5: control frames are never fragmented
    if opcode.is_control() && !fin {
        return Err(Fault::ControlSplit);
    }
    let Some(&second) = bytes.get(1) else { return Ok(None) };
    // 5.1: a client masks every frame, and a server masks none
    let masked = second & 0x80 != 0;
    match role {
        Role::Server if !masked => return Err(Fault::NotMasked),
        Role::Client if masked => return Err(Fault::Masked),
        _ => {}
    }
    let short = second & 0x7f;
    // 5.5: a control frame has at most 125 bytes, so its length is never in the long forms
    if opcode.is_control() && short as usize > MAX_CONTROL {
        return Err(Fault::ControlTooLong);
    }
    // 5.2: 126 means that 16 bits follow, and 127 that 64 bits follow. The shortest form has to be used.
    let (length, mut at) = match short {
        126 => {
            let Some(next) = bytes.get(2..4) else { return Ok(None) };
            let length = u64::from(u16::from_be_bytes([next[0], next[1]]));
            if length < 126 {
                return Err(Fault::Length);
            }
            (length, 4)
        }
        127 => {
            let Some(next) = bytes.get(2..10) else { return Ok(None) };
            let length = u64::from_be_bytes(next.try_into().expect("eight bytes"));
            if length < 65536 || length >> 63 != 0 {
                return Err(Fault::Length);
            }
            (length, 10)
        }
        _ => (u64::from(short), 2),
    };
    if !opcode.is_control() && length > max_payload as u64 {
        return Err(Fault::TooBig);
    }
    let length = length as usize;
    let key = if masked {
        let Some(key) = bytes.get(at..at + 4) else { return Ok(None) };
        at += 4;
        Some([key[0], key[1], key[2], key[3]])
    } else {
        None
    };
    let Some(end) = at.checked_add(length) else { return Err(Fault::TooBig) };
    let Some(data) = bytes.get(at..end) else { return Ok(None) };
    let mut payload = data.to_vec();
    if let Some(key) = key {
        mask(&mut payload, key);
    }
    Ok(Some((Frame { fin, opcode, payload }, end)))
}

/// RFC 6455, 5.3: byte i of the payload is combined with byte i mod 4 of the key. Doing it twice gives the payload back.
fn mask(payload: &mut [u8], key: [u8; 4]) {
    for (at, byte) in payload.iter_mut().enumerate() {
        *byte ^= key[at % 4];
    }
}

/// The bytes of one frame. A server gives no mask. A client gives a key of four bytes that are random and new for each
/// frame (RFC 6455, 5.3): the caller brings them, because this crate has no source of randomness.
///
/// The only faults are those of a control frame: more than 125 bytes, or not `fin`.
pub fn write_frame(fin: bool, opcode: Opcode, payload: &[u8], key: Option<[u8; 4]>) -> Result<Vec<u8>, Fault> {
    if opcode.is_control() && payload.len() > MAX_CONTROL {
        return Err(Fault::ControlTooLong);
    }
    if opcode.is_control() && !fin {
        return Err(Fault::ControlSplit);
    }
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(if fin { 0x80 } else { 0 } | opcode as u8);
    let masked = if key.is_some() { 0x80 } else { 0 };
    match payload.len() {
        length @ 0..=125 => out.push(masked | length as u8),
        length @ 126..=65535 => {
            out.push(masked | 126);
            out.extend_from_slice(&(length as u16).to_be_bytes());
        }
        length => {
            out.push(masked | 127);
            out.extend_from_slice(&(length as u64).to_be_bytes());
        }
    }
    let start = out.len() + if key.is_some() { 4 } else { 0 };
    if let Some(key) = key {
        out.extend_from_slice(&key);
    }
    out.extend_from_slice(payload);
    if let Some(key) = key {
        mask(&mut out[start..], key);
    }
    Ok(out)
}

/// The close codes that may be in a close frame (RFC 6455, 7.4): 1000 to 1003 and 1007 to 1011 of the RFC, 1012 to 1014
/// that were registered after it, and 3000 to 4999 for libraries and programs. 1005, 1006 and 1015 are never sent.
pub fn close_code_is_valid(code: u16) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}
