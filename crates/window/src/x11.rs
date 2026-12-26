//! A window of X11, spoken directly over its socket: no library is needed, and none is loaded. Desktops with Wayland answer it with
//! Xwayland. `wire.rs` writes and reads the messages, `auth.rs` finds the server and the key to it, `keymap.rs` knows what keys type.
//!
//! The numbers are those of the documents "X Window System Protocol" and "The X Keyboard Extension: Protocol Specification".
use crate::input::{push, Button, Event};
use crate::window::{at_scale, Options, System};
use crate::{Error, Key};
use keymap::Keymap;
use std::time::{Duration, Instant};
use wire::{Connection, Fields, Request};

pub(crate) mod auth;
pub(crate) mod keymap;
pub(crate) mod wire;

/// Longer than this no server needs for an answer.
const PATIENCE: Duration = Duration::from_secs(10);

// Atoms that every server has
const ATOM: u32 = 4;
const RESOURCE_MANAGER: u32 = 23;
const STRING: u32 = 31;
const WM_HINTS: u32 = 35;
const WM_NAME: u32 = 39;
const WM_NORMAL_HINTS: u32 = 40;
const WM_SIZE_HINTS: u32 = 41;
const WM_CLASS: u32 = 67;

/// Key and button down and up, movement, which keys are down after a change of the focus, what has to be drawn, changes of the window,
/// focus
const WANTED: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x40 | 0x4000 | 0x8000 | 0x2_0000 | 0x20_0000;
/// So often one look asks for a new keyboard. Each question can bring the next change.
const KEYBOARDS: u32 = 8;

pub(crate) struct Client {
    server: Connection,
    window: u32,
    brush: u32,
    protocols: u32,
    delete: u32,
    net_name: u32,
    utf8: u32,
    keymap: Keymap,
    /// The keyboard is another one now, and nobody asked for it yet.
    old_keymap: bool,
    keyboards: u32,
    /// The codes of the keys that are down, a bit for each
    held: [u8; 32],
    focused: bool,
    /// The last picture as it was sent, and in how many messages
    out: Vec<u8>,
    parts: u32,
    /// The server has lost a part of it.
    show_again: bool,
}

impl Client {
    pub fn open(options: &Options) -> Result<Client, Error> {
        let end = Instant::now() + PATIENCE;
        let (stream, screen, key) = auth::connect(end)?;
        Client::start(Connection::start(stream, screen, key, end)?, options)
    }

    pub(crate) fn start(mut server: Connection, options: &Options) -> Result<Client, Error> {
        let mut atom = |name: &str| -> Result<u32, Error> {
            let answer = server.ask(Request::new(16, 0).u16(name.len() as u16).u16(0).bytes(name.as_bytes()))?;
            answer.u32(8)
        };
        let (protocols, delete) = (atom("WM_PROTOCOLS")?, atom("WM_DELETE_WINDOW")?);
        let (net_name, utf8) = (atom("_NET_WM_NAME")?, atom("UTF8_STRING")?);
        let scale = density(&mut server)?;
        let (width, height) = at_scale(options, scale, server.screen.size);
        let keymap = Keymap::ask(&mut server)?;

        let screen = server.screen.clone();
        let (window, brush) = (server.id(1), server.id(2));
        // Black behind everything, and the events that are wanted
        let create = Request::new(1, 0).u32(window).u32(screen.root).u16(0).u16(0).u16(width as u16).u16(height as u16);
        server.send(create.u16(0).u16(1).u32(0).u32(0x2 | 0x800).u32(screen.black).u32(WANTED))?;
        server.send(Request::new(55, 0).u32(brush).u32(window).u32(0))?;
        let mut client = Client {
            server,
            window,
            brush,
            protocols,
            delete,
            net_name,
            utf8,
            keymap,
            old_keymap: false,
            keyboards: 0,
            held: [0; 32],
            focused: false,
            out: vec![],
            parts: 0,
            show_again: false,
        };
        client.property(protocols, ATOM, 32, &delete.to_le_bytes())?;
        client.property(WM_CLASS, STRING, 8, b"tanda\0tanda\0")?;
        // It wants the keyboard.
        client.words(WM_HINTS, WM_HINTS, &[1, 1, 0, 0, 0, 0, 0, 0, 0])?;
        if !options.resizable {
            let mut hints = [0; 18];
            hints[0] = 0x10 | 0x20;
            (hints[5], hints[6], hints[7], hints[8]) = (width, height, width, height);
            client.words(WM_NORMAL_HINTS, WM_SIZE_HINTS, &hints)?;
        }
        client.title(&options.title)?;
        client.server.send(Request::new(8, 0).u32(window))?;
        // The answer to a question comes after the errors of everything before it.
        client.server.ask(Request::new(43, 0))?;
        client.server.end = None;
        client.server.events.push_front(Event::Scaled(scale).into());
        client.server.events.push_front(Event::Resized { width, height }.into());
        Ok(client)
    }

    fn property(&mut self, name: u32, kind: u32, bits: u8, data: &[u8]) -> Result<(), Error> {
        let units = data.len() / (bits as usize / 8);
        self.server.send(Request::new(18, 0).u32(self.window).u32(name).u32(kind).bytes(&[bits, 0, 0, 0]).u32(units as u32).bytes(data))
    }

    fn words(&mut self, name: u32, kind: u32, words: &[u32]) -> Result<(), Error> {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.property(name, kind, 32, &bytes)
    }

    /// Asks for the keyboard when it is another one.
    fn new_keymap(&mut self) -> Result<(), Error> {
        if self.old_keymap && self.keyboards < KEYBOARDS {
            self.old_keymap = false;
            self.keyboards += 1;
            let mark = self.keymap.mark;
            self.keymap = Keymap { mark, ..Keymap::ask(&mut self.server)? };
        }
        Ok(())
    }

    fn look(&mut self, events: &mut Vec<Event>) -> Result<(), Error> {
        self.server.read()?;
        self.keyboards = 0;
        // What comes while the keyboard is asked for is for the next time, so this ends.
        for next in std::mem::take(&mut self.server.events) {
            match next {
                wire::Incoming::Event(event) => push(events, event),
                wire::Incoming::Packet(packet) => self.event(&packet, events)?,
                wire::Incoming::Gap => self.gap(events),
            }
        }
        self.new_keymap()
    }

    /// A window that was not on the screen yet, or was covered, has lost what it showed. A new picture comes only from the program.
    fn again(&mut self) -> Result<(), Error> {
        if std::mem::take(&mut self.show_again) && !self.out.is_empty() {
            (0..self.parts).for_each(|_| self.server.count());
            self.server.write(&self.out)?;
        }
        Ok(())
    }

    fn focus(&mut self, focused: bool, events: &mut Vec<Event>) {
        self.focused = focused;
        if !focused {
            self.keymap.forget();
            self.held = [0; 32];
        }
        push(events, Event::Focused(focused));
    }

    /// Too much came, and a part of it is lost. No key may hang, so all are up.
    fn gap(&mut self, events: &mut Vec<Event>) {
        let focused = self.focused;
        self.focus(false, events);
        if focused {
            self.focus(true, events);
        }
    }

    fn event(&mut self, packet: &[u8], events: &mut Vec<Event>) -> Result<(), Error> {
        let detail = packet.u8(1)?;
        match packet.u8(0)? & 0x7F {
            2 => {
                self.new_keymap()?;
                self.held[usize::from(detail / 8)] |= 1 << (detail % 8);
                if let Some(key) = Key::from_linux(u32::from(detail).wrapping_sub(8)) {
                    push(events, Event::KeyDown(key));
                }
                for c in self.keymap.typed(detail, packet.u16(28)?).into_iter().flatten() {
                    push(events, Event::Typed(c));
                }
            }
            3 => {
                self.held[usize::from(detail / 8)] &= !(1 << (detail % 8));
                if let Some(key) = Key::from_linux(u32::from(detail).wrapping_sub(8)) {
                    push(events, Event::KeyUp(key));
                }
            }
            kind @ (4 | 5) => {
                let down = kind == 4;
                let button = match detail {
                    1 => Button::Left,
                    2 => Button::Middle,
                    3 => Button::Right,
                    // The wheel is four buttons, each step a click.
                    4..=7 if down => {
                        let (x, y) = [(0.0, 1.0), (0.0, -1.0), (-1.0, 0.0), (1.0, 0.0)][usize::from(detail - 4)];
                        push(events, Event::Wheel { x, y });
                        return Ok(());
                    }
                    _ => return Ok(()),
                };
                push(events, moved(packet)?);
                push(events, if down { Event::ButtonDown(button) } else { Event::ButtonUp(button) });
            }
            6 => push(events, moved(packet)?),
            // Not when the focus went to a part of the window, or only follows the mouse, and not when another program takes the keyboard
            // for a moment (1) and gives it back (2)
            kind @ (9 | 10) if !matches!(detail, 2 | 5..) && !matches!(packet.u8(8)?, 1 | 2) => self.focus(kind == 9, events),
            // The keys that are down now, but for the first eight codes, which no key has. It comes after each change of the focus. Of a
            // key that went up while another program had the keyboard nobody tells more than this.
            11 => {
                for (at, now) in packet.part(1, 31)?.iter().enumerate() {
                    let up = self.held[at + 1] & !now;
                    self.held[at + 1] &= now;
                    for code in (0..8).filter(|bit| up >> bit & 1 == 1).map(|bit| (at as u32 + 1) * 8 + bit) {
                        if let Some(key) = Key::from_linux(code - 8) {
                            push(events, Event::KeyUp(key));
                        }
                    }
                }
            }
            // The number counts those that still come.
            12 if packet.u32(4)? == self.window && packet.u16(16)? == 0 => self.show_again = true,
            17 if packet.u32(8)? == self.window => push(events, Event::Closed),
            22 if packet.u32(8)? == self.window => {
                push(events, Event::Resized { width: packet.u16(20)?.into(), height: packet.u16(22)?.into() });
            }
            33 if packet.u32(8)? == self.protocols && packet.u32(12)? == self.delete => push(events, Event::Closed),
            // Another keyboard, or another layout
            34 => self.old_keymap = true,
            _ => {}
        }
        Ok(())
    }
}

fn moved(packet: &[u8]) -> Result<Event, Error> {
    let at = |offset: usize| packet.u16(offset).map(|v| f64::from(v as i16) + 0.5);
    Ok(Event::MouseMoved { x: at(24)?, y: at(26)? })
}

/// Desktops write the density into the resources of the server, as `Xft.dpi`.
fn density(server: &mut Connection) -> Result<f64, Error> {
    let root = server.screen.root;
    let answer = server.ask(Request::new(20, 0).u32(root).u32(RESOURCE_MANAGER).u32(STRING).u32(0).u32(1 << 16))?;
    Ok(scale_from(&String::from_utf8_lossy(answer.get(32..).unwrap_or_default())))
}

pub(crate) fn scale_from(resources: &str) -> f64 {
    let dpi = resources.lines().find_map(|line| line.strip_prefix("Xft.dpi:")?.trim_matches(['\0', ' ', '\t']).parse::<f64>().ok());
    // Something else is a mistake and not a screen.
    dpi.filter(|d| (48.0..=960.0).contains(d)).map_or(1.0, |d| d / 96.0)
}

#[cfg(test)]
impl Client {
    /// As if all this came while the client waits for an answer
    pub(crate) fn flood(&mut self, packets: impl Iterator<Item = Vec<u8>>, first: Vec<u8>) {
        self.server.keep(first).unwrap();
        packets.for_each(|p| self.server.keep(p).unwrap());
    }

    pub(crate) fn patience(&mut self, patience: Duration) {
        self.server.patience = patience;
    }

    pub(crate) fn waiting(&self) -> usize {
        self.server.events.len()
    }
}

impl System for Client {
    fn events(&mut self, events: &mut Vec<Event>) -> Result<(), Error> {
        // All questions of one look together have this time.
        self.server.end = Some(self.server.now() + self.server.patience);
        let result = self.look(events);
        self.server.end = None;
        // A picture has a time of its own, as in `show`.
        result.and_then(|()| self.again())
    }

    fn show(&mut self, pixels: &[u32], width: u32, height: u32) -> Result<(), Error> {
        // As many rows at once as fit into one message, or a part of a row
        let room = (self.server.longest - 24) / 4;
        let (width, height) = (width as usize, height as usize);
        let (across, down) = (width.min(room), (room / width).max(1));
        let (depth, big) = (self.server.screen.depth, self.server.screen.big_endian);
        // Each byte is written below. So the memory of the last picture stays as it is, and only a bigger one is filled with zeros first.
        let parts = height.div_ceil(down) * width.div_ceil(across);
        self.out.resize(parts * 24 + width * height * 4, 0);
        self.parts = parts as u32;
        let mut rest = &mut self.out[..];
        for top in (0..height).step_by(down) {
            let high = down.min(height - top);
            for left in (0..width).step_by(across) {
                let wide = across.min(width - left);
                let (head, after) = rest.split_at_mut(24);
                head[..2].copy_from_slice(&[72, 2]);
                head[2..4].copy_from_slice(&((6 + wide * high) as u16).to_le_bytes());
                head[4..8].copy_from_slice(&self.window.to_le_bytes());
                head[8..12].copy_from_slice(&self.brush.to_le_bytes());
                for (to, v) in head[12..20].as_chunks_mut::<2>().0.iter_mut().zip([wide, high, left, top]) {
                    *to = (v as u16).to_le_bytes();
                }
                head[20..].copy_from_slice(&[0, depth, 0, 0]);
                rest = after;
                for y in top..top + high {
                    let row = &pixels[y * width + left..][..wide];
                    let (line, after) = rest.split_at_mut(wide * 4);
                    for (to, pixel) in line.as_chunks_mut::<4>().0.iter_mut().zip(row) {
                        *to = if big { pixel.to_be_bytes() } else { pixel.to_le_bytes() };
                    }
                    rest = after;
                }
                self.server.count();
            }
        }
        self.show_again = false;
        self.server.write(&self.out)
    }

    fn title(&mut self, title: &str) -> Result<(), Error> {
        let title: String = title.chars().filter(|c| !c.is_control()).take(1000).collect();
        // The old property knows only Latin-1.
        let old: Vec<u8> = title.chars().map(|c| u8::try_from(c).unwrap_or(b'?')).collect();
        self.property(WM_NAME, STRING, 8, &old)?;
        self.property(self.net_name, self.utf8, 8, title.as_bytes())
    }

    fn handle(&self) -> Option<usize> {
        Some(self.window as usize)
    }
}
