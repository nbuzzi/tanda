//! One connection of WebSocket after its handshake (RFC 6455, 5 to 7): frames become messages, and every answer that the
//! protocol asks for is made here: a pong for a ping, the closing handshake, and the close code for each fault.
//!
//! It holds no socket. The caller gives it the bytes that came, sends the bytes that it hands back, and closes when it says so.
use crate::frame::{close_code_is_valid, parse_frame, write_frame, Fault, Frame, Opcode, Role, MAX_CONTROL};
use std::fmt;

/// The key for `read` and `send` of a server, which masks nothing. A client gives four random bytes, new for each call.
pub const NO_KEY: [u8; 4] = [0; 4];

/// What came from the other side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A whole text message, put together from its fragments and checked as UTF-8.
    Text(String),
    /// A whole binary message.
    Binary(Vec<u8>),
    /// A ping with these bytes. The pong is in `Outcome::send` already.
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    /// The other side closed, or answered the close of this side. The connection is over.
    Close {
        code: Option<u16>,
        reason: String,
    },
    /// The other side broke the protocol. A close with the code of the fault is in `Outcome::send`, and the connection is over.
    Fault(Fault),
}

/// What `read` found at the start of the bytes.
///
/// A caller sends `send`, drops the first `used` bytes, handles `event`, closes the socket when `close` says so, and calls
/// `read` again with what is left. When `used` is 0 and `close` is false, more bytes have to come first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub used: usize,
    pub event: Option<Event>,
    /// Bytes to send now, before anything else.
    pub send: Vec<u8>,
    /// Close the socket after `send` went out. A client may also wait until the server closes it (RFC 6455, 7.1.1).
    pub close: bool,
}

/// What this side wants to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out<'a> {
    Text(&'a str),
    Binary(&'a [u8]),
    Ping(&'a [u8]),
    Pong(&'a [u8]),
    /// Begins the closing handshake, with a close code and a reason of at most 123 bytes.
    Close(Option<u16>, &'a str),
}

/// Why nothing was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendError {
    /// The connection is closed, or this side sent its close already.
    Closed,
    /// A ping or pong with more than 125 bytes, or a reason of a close with more than 123.
    ControlTooLong,
    /// A close code that may not be sent.
    CloseCode(u16),
    /// A reason without a close code.
    ReasonWithoutCode,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            SendError::Closed => write!(f, "the WebSocket is closed or closing, so nothing more can be sent"),
            SendError::ControlTooLong => {
                write!(f, "a ping or pong has at most {MAX_CONTROL} bytes, and the reason of a close {}", MAX_CONTROL - 2)
            }
            SendError::CloseCode(code) => {
                write!(f, "{code} is not a close code that may be sent: use 1000 to 1003, 1007 to 1014, or 3000 to 4999")
            }
            SendError::ReasonWithoutCode => write!(f, "a close with a reason needs a close code"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Open,
    /// This side sent its close and waits for the close of the other side.
    Closing,
    Closed,
}

/// A message whose last fragment did not come yet.
#[derive(Debug)]
struct Partial {
    text: bool,
    data: Vec<u8>,
    /// So many bytes at the start of a text are known to be good UTF-8.
    checked: usize,
}

/// The state of one connection: who reads, the limit of a message, and what is open.
#[derive(Debug)]
pub struct Connection {
    role: Role,
    max_message: usize,
    state: State,
    partial: Option<Partial>,
}

impl Connection {
    /// A connection right after the handshake. `max_message` is the most bytes of one message, such as `frame::MAX_MESSAGE`:
    /// this is all the memory that the other side can make this one keep.
    pub fn new(role: Role, max_message: usize) -> Connection {
        Connection { role, max_message, state: State::Open, partial: None }
    }

    /// The closing handshake is done, or a fault ended the connection. Nothing is read or sent anymore.
    pub fn is_closed(&self) -> bool {
        self.state == State::Closed
    }

    /// The mask of what this side sends (RFC 6455, 5.1).
    fn mask(&self, key: [u8; 4]) -> Option<[u8; 4]> {
        match self.role {
            Role::Client => Some(key),
            Role::Server => None,
        }
    }

    /// Reads at most one frame from the start of `bytes`, which is everything that came and was not used yet.
    ///
    /// `key` masks what a client sends back. A server gives `NO_KEY`.
    pub fn read(&mut self, bytes: &[u8], key: [u8; 4]) -> Outcome {
        if self.state == State::Closed {
            return Outcome { used: 0, event: None, send: Vec::new(), close: true };
        }
        let room = self.max_message - self.partial.as_ref().map_or(0, |partial| partial.data.len());
        let (frame, used) = match parse_frame(bytes, self.role, room) {
            Ok(None) => return Outcome { used: 0, event: None, send: Vec::new(), close: false },
            Ok(Some(found)) => found,
            Err(fault) => return self.fail(fault, key),
        };
        match self.take(frame, key) {
            Ok((event, send)) => Outcome { used, event, send, close: self.state == State::Closed },
            Err(fault) => self.fail(fault, key),
        }
    }

    /// RFC 6455, 7.1.7: fail the connection. A close frame with the code goes out, unless this side sent its close already.
    fn fail(&mut self, fault: Fault, key: [u8; 4]) -> Outcome {
        let send = if self.state == State::Open { self.close_frame(Some(fault.code()), &fault.to_string(), key) } else { Vec::new() };
        self.state = State::Closed;
        self.partial = None;
        Outcome { used: 0, event: Some(Event::Fault(fault)), send, close: true }
    }

    fn close_frame(&self, code: Option<u16>, reason: &str, key: [u8; 4]) -> Vec<u8> {
        let mut payload = Vec::new();
        if let Some(code) = code {
            payload.extend_from_slice(&code.to_be_bytes());
            payload.extend_from_slice(reason.as_bytes());
        }
        payload.truncate(MAX_CONTROL);
        write_frame(true, Opcode::Close, &payload, self.mask(key)).expect("a close frame is short and whole")
    }

    /// One good frame: the event that it makes, if any, and the bytes to send back.
    fn take(&mut self, frame: Frame, key: [u8; 4]) -> Result<(Option<Event>, Vec<u8>), Fault> {
        match frame.opcode {
            // RFC 6455, 5.5.2: a ping is answered with a pong that has the same bytes, unless a close was sent already
            Opcode::Ping => {
                let pong = if self.state == State::Open {
                    write_frame(true, Opcode::Pong, &frame.payload, self.mask(key)).expect("the ping was short and whole")
                } else {
                    Vec::new()
                };
                Ok((Some(Event::Ping(frame.payload)), pong))
            }
            Opcode::Pong => Ok((Some(Event::Pong(frame.payload)), Vec::new())),
            Opcode::Close => {
                // RFC 6455, 5.5.1: nothing, or a code of two bytes and then a reason in UTF-8
                let (code, reason) = match frame.payload.as_slice() {
                    [] => (None, String::new()),
                    [_] => return Err(Fault::CloseLength),
                    [high, low, reason @ ..] => {
                        let code = u16::from_be_bytes([*high, *low]);
                        if !close_code_is_valid(code) {
                            return Err(Fault::CloseCode(code));
                        }
                        (Some(code), std::str::from_utf8(reason).map_err(|_| Fault::Utf8)?.to_string())
                    }
                };
                // The same section: a close is answered with a close, which usually has the same code. Then it is over.
                let answer = if self.state == State::Open { self.close_frame(code, "", key) } else { Vec::new() };
                self.state = State::Closed;
                self.partial = None;
                Ok((Some(Event::Close { code, reason }), answer))
            }
            Opcode::Text | Opcode::Binary => {
                // RFC 6455, 5.4: the fragments of one message are not mixed with another message
                if self.partial.is_some() {
                    return Err(Fault::Interleaved);
                }
                self.partial = Some(Partial { text: frame.opcode == Opcode::Text, data: Vec::new(), checked: 0 });
                self.fragment(frame).map(|event| (event, Vec::new()))
            }
            Opcode::Continuation => {
                if self.partial.is_none() {
                    return Err(Fault::Continuation);
                }
                self.fragment(frame).map(|event| (event, Vec::new()))
            }
        }
    }

    /// Adds one fragment to the open message, and gives the message when this was its last.
    fn fragment(&mut self, frame: Frame) -> Result<Option<Event>, Fault> {
        let partial = self.partial.as_mut().expect("a message is open");
        // `parse_frame` was given the room that is left, so this stays under the limit
        if partial.data.is_empty() {
            partial.data = frame.payload;
        } else {
            partial.data.extend_from_slice(&frame.payload);
        }
        if partial.text {
            // RFC 6455, 8.1: text that is not UTF-8 fails the connection. A character may be cut by the end of a fragment,
            // so only an error that more bytes cannot repair counts before the last one.
            match std::str::from_utf8(&partial.data[partial.checked..]) {
                Ok(_) => partial.checked = partial.data.len(),
                Err(error) if error.error_len().is_none() && !frame.fin => partial.checked += error.valid_up_to(),
                Err(_) => return Err(Fault::Utf8),
            }
        }
        if !frame.fin {
            return Ok(None);
        }
        let whole = self.partial.take().expect("a message is open");
        Ok(Some(if whole.text { Event::Text(String::from_utf8(whole.data).map_err(|_| Fault::Utf8)?) } else { Event::Binary(whole.data) }))
    }

    /// The bytes of one message, ping, pong or close of this side. Messages go out in one frame.
    ///
    /// `key` masks the frame of a client. A server gives `NO_KEY`. After `Out::Close` nothing more can be sent, and `read`
    /// goes on until the close of the other side comes.
    pub fn send(&mut self, out: Out, key: [u8; 4]) -> Result<Vec<u8>, SendError> {
        if self.state != State::Open {
            return Err(SendError::Closed);
        }
        let (opcode, payload) = match out {
            Out::Text(text) => (Opcode::Text, text.as_bytes()),
            Out::Binary(data) => (Opcode::Binary, data),
            Out::Ping(data) => (Opcode::Ping, data),
            Out::Pong(data) => (Opcode::Pong, data),
            Out::Close(code, reason) => {
                match code {
                    Some(code) if !close_code_is_valid(code) => return Err(SendError::CloseCode(code)),
                    None if !reason.is_empty() => return Err(SendError::ReasonWithoutCode),
                    _ => {}
                }
                if reason.len() > MAX_CONTROL - 2 {
                    return Err(SendError::ControlTooLong);
                }
                self.state = State::Closing;
                return Ok(self.close_frame(code, reason, key));
            }
        };
        write_frame(true, opcode, payload, self.mask(key)).map_err(|_| SendError::ControlTooLong)
    }
}
