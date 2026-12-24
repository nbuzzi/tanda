//! The standard input line by line, while the program goes on.
//!
//! A read of a console or a pipe cannot be ended from outside on every system, and Windows cannot say before if it would wait. So one thread
//! of the process reads and nobody waits for it: a program waits for what the thread has put down here, and the end of the process ends it.
use crate::socket::{bare, Input as Buffer, LINE};
use crate::{lock, store, text, wrong, LocalHost};
use std::io::{self, ErrorKind, IsTerminal, Read};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tanda_core::open::{Kind, Thing};
use tanda_core::{Error, Value};

/// Most that is read at once. The thread reads on when less than this waits here, so twice as much is the most.
const CHUNK: usize = 64 << 10;
/// What some programs of Windows write before UTF-8
const MARK: &[u8] = &[0xef, 0xbb, 0xbf];
const NO_THREAD: &str = "cannot start a thread to read the standard input";

/// Who has the standard input of a run
#[derive(Default)]
pub enum Taken {
    #[default]
    Nobody,
    /// `stdin()`
    Whole(Arc<Whole>),
    /// `input()`, and the value that it gives each time
    Lines(Value),
}

/// All of an input, as soon as a thread has read it. Whoever writes the input may never end it, so nobody waits for the thread.
#[derive(Default)]
pub struct Whole {
    text: Mutex<Option<Result<Value, Error>>>,
    news: Condvar,
}

/// The thread reads until the end of the process, so a later run goes on where this one stopped.
static STANDARD: Mutex<Option<Arc<Source>>> = Mutex::new(None);

/// What `input()` gives
pub struct Input {
    source: Arc<Source>,
    closed: AtomicBool,
}

impl Input {
    pub fn new(source: Arc<Source>) -> Input {
        Input { source, closed: AtomicBool::new(false) }
    }
}

impl Thing for Input {
    fn close(&self) {
        self.closed.store(true, SeqCst);
        self.source.news.notify_all();
    }
}

/// Something that a thread reads
#[derive(Default)]
pub struct Source {
    state: Mutex<State>,
    /// Something came.
    news: Condvar,
    /// Something was taken.
    room: Condvar,
}

#[derive(Default)]
struct State {
    came: Came,
    lines: Buffer,
    /// The number of the last line that was given or refused
    number: u64,
    /// The start was looked at for a `MARK`.
    begun: bool,
    /// What comes belongs to a line that was too long, up to its end.
    skips: bool,
}

/// What the thread has read and nobody has looked at
#[derive(Default)]
struct Came {
    bytes: Vec<u8>,
    error: Option<io::Error>,
    over: bool,
}

/// Never waits. First what came, then the error, once, and then the end.
impl Read for Came {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = buffer.len().min(self.bytes.len());
        if n > 0 {
            buffer[..n].copy_from_slice(&self.bytes[..n]);
            self.bytes.drain(..n);
            return Ok(n);
        }
        match (self.error.take(), self.over) {
            (Some(e), _) => Err(e),
            (None, true) => Ok(0),
            (None, false) => Err(ErrorKind::WouldBlock.into()),
        }
    }
}

impl Source {
    pub fn new(from: impl Read + Send + 'static) -> io::Result<Arc<Source>> {
        let source = Arc::new(Source::default());
        let mine = source.clone();
        std::thread::Builder::new().spawn(move || mine.fill(from))?;
        Ok(source)
    }

    /// Of the thread. It holds no lock while it reads.
    fn fill(&self, mut from: impl Read) {
        let mut buffer = vec![0; CHUNK];
        loop {
            let read = from.read(&mut buffer);
            match read.as_ref().map_err(|e| e.kind()) {
                Err(ErrorKind::Interrupted) => continue,
                // Another program that has the same input may have asked for this.
                Err(ErrorKind::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                _ => {}
            }
            let mut state = lock(&self.state);
            match read {
                Ok(n) => {
                    state.came.bytes.extend_from_slice(&buffer[..n]);
                    state.came.over = n == 0;
                }
                Err(e) => (state.came.error, state.came.over) = (Some(e), true),
            }
            self.news.notify_all();
            if state.came.over {
                return;
            }
            drop(self.room.wait_while(state, |state| state.came.bytes.len() >= CHUNK));
        }
    }

    /// Most of what is kept, in bytes
    #[cfg(test)]
    pub fn size(&self) -> usize {
        let state = lock(&self.state);
        state.came.bytes.capacity() + state.lines.capacity()
    }
}

/// A line with its number, or None at the end. An error is the number of a line that is too long.
type Line = Result<Option<(u64, Vec<u8>)>, u64>;

impl State {
    /// How long the next line is, with its end. 0 is the end of the input, and None a line that is too long.
    fn look(&mut self) -> io::Result<Option<usize>> {
        let came = &mut self.came;
        if !self.begun {
            if came.bytes.starts_with(MARK) {
                came.bytes.drain(..MARK.len());
            } else if MARK.starts_with(&came.bytes) && !came.over {
                return Err(ErrorKind::WouldBlock.into());
            }
            self.begun = true;
        }
        if self.skips {
            match came.bytes.iter().position(|b| *b == b'\n') {
                Some(end) => drop(came.bytes.drain(..=end)),
                None => {
                    came.bytes.clear();
                    if !came.over {
                        return Err(ErrorKind::WouldBlock.into());
                    }
                }
            }
            self.skips = false;
        }
        let found = self.lines.line(&mut self.came);
        if matches!(&found, Err(e) if e.kind() != ErrorKind::WouldBlock) {
            // What is left may be the beginning of another command.
            self.lines.take(self.lines.left().len());
        }
        found
    }

    fn next(&mut self) -> io::Result<Line> {
        let length = self.look()?;
        if length == Some(0) {
            return Ok(Ok(None));
        }
        self.number += 1;
        if let Some(length) = length {
            return Ok(Ok(Some((self.number, self.lines.take(length)))));
        }
        // It is an error once, and the next line is a good one again.
        let there = self.lines.left();
        let end = there.iter().position(|b| *b == b'\n');
        let length = end.map_or(there.len(), |end| end + 1);
        self.lines.take(length);
        self.skips = end.is_none();
        Ok(Err(self.number))
    }
}

fn cannot(msg: String) -> Error {
    Error::new("R010", msg)
}

fn unreadable(e: &io::Error) -> Error {
    let known = matches!(e.kind(), ErrorKind::IsADirectory | ErrorKind::PermissionDenied);
    let why = match e.raw_os_error() {
        Some(code) if !known => format!("the system says error {code}"),
        _ => store::reason(e),
    };
    cannot(format!("cannot read the standard input: {why}"))
}

impl LocalHost {
    fn has_input(&self) -> Result<(), Error> {
        match self.options.stdin {
            true => Ok(()),
            false => Err(cannot("this program has no standard input: only one that is run with tanda FILE or tanda -e has".into())),
        }
    }

    pub fn stdin(&self) -> Result<Value, Error> {
        self.has_input()?;
        let mut taken = lock(&self.input);
        let whole = match &*taken {
            Taken::Whole(whole) => whole.clone(),
            Taken::Lines(_) => {
                return Err(cannot("input() reads the standard input line by line, so stdin() cannot give all of it".into()))
            }
            // Not when the thread of `input()` reads: on Windows even this question can wait for it.
            Taken::Nobody if io::stdin().is_terminal() => {
                return Err(cannot(
                    "nothing is given to the standard input: use a pipe, or < FILE. input() reads lines from a console".into(),
                ));
            }
            Taken::Nobody => {
                let whole = self.read_whole(io::stdin())?;
                *taken = Taken::Whole(whole.clone());
                whole
            }
        };
        // Others may ask meanwhile.
        drop(taken);
        self.wait_whole(&whole)
    }

    pub fn read_whole(&self, from: impl Read + Send + 'static) -> Result<Arc<Whole>, Error> {
        let whole = Arc::new(Whole::default());
        let (mine, max) = (whole.clone(), self.options.file_bytes);
        let read = move || {
            let mut bytes = vec![];
            let read = from.take(max.saturating_add(1)).read_to_end(&mut bytes);
            *lock(&mine.text) = Some(match read {
                Err(e) => Err(unreadable(&e)),
                Ok(_) if bytes.len() as u64 > max => Err(Error::new("R009", format!("the standard input has more than {} MB", max >> 20))),
                Ok(_) => match text::decode(&bytes) {
                    Some((text, _)) => Ok(Value::str(text)),
                    None => Err(Error::new("R004", "the standard input is not text in UTF-8 or UTF-16")),
                },
            });
            mine.news.notify_all();
        };
        std::thread::Builder::new().spawn(read).map_err(|_| cannot(NO_THREAD.into()))?;
        Ok(whole)
    }

    pub fn wait_whole(&self, whole: &Whole) -> Result<Value, Error> {
        let mut text = lock(&whole.text);
        loop {
            if let Some(text) = &*text {
                return text.clone();
            }
            text = whole.news.wait_timeout(text, self.piece()?).map_or_else(|e| e.into_inner().0, |(text, _)| text);
        }
    }

    pub fn lines(&self) -> Result<Value, Error> {
        self.has_input()?;
        let mut taken = lock(&self.input);
        match &*taken {
            Taken::Lines(value) => return Ok(value.clone()),
            Taken::Whole(_) => return Err(cannot("stdin() has read all of the standard input, so input() has no lines to give".into())),
            Taken::Nobody => {}
        }
        let mut standard = lock(&STANDARD);
        let source = match &*standard {
            Some(source) => source.clone(),
            None => {
                let new = Source::new(io::stdin());
                let new = new.map_err(|_| cannot(NO_THREAD.into()))?;
                standard.insert(new).clone()
            }
        };
        let value = self.keep("Input", Input::new(source))?;
        *taken = Taken::Lines(value.clone());
        Ok(value)
    }

    pub fn input(&self, name: &str, args: &[Value]) -> Result<Value, Error> {
        let input = self.thing::<Input>(args)?;
        if name == "input.wait_line" {
            let end = crate::until(args, 1)?;
            let there = self.input_until(&input, end, |state| {
                // An error is for the next read.
                if state.lines.error.is_none() {
                    match state.look() {
                        Err(e) if e.kind() == ErrorKind::WouldBlock => return Err(e),
                        other => state.lines.error = other.err(),
                    }
                }
                Ok(())
            })?;
            return Ok(Value::Bool(there.is_some()));
        }
        let line = self.input_until(&input, None, State::next)?.ok_or_else(wrong)?;
        let line = line.map_err(|e| unreadable(&e))?;
        let line = line.map_err(|number| Error::new("R004", format!("line {number} of the input has more than {} MB", LINE >> 20)))?;
        let Some((number, mut line)) = line else { return Ok(Value::None) };
        if line.last() == Some(&b'\n') {
            line.truncate(bare(&line).len());
        }
        let text = String::from_utf8(line).map_err(|e| {
            let wide = number == 1 && [[0xff, 0xfe], [0xfe, 0xff]].iter().any(|mark| e.as_bytes().starts_with(mark));
            let hint = if wide { ". It looks like UTF-16, which stdin() reads" } else { "" };
            let at = e.utf8_error().valid_up_to() + 1;
            Error::new("R004", format!("line {number} of the input is not text in UTF-8, from its byte {at}{hint}"))
        })?;
        Ok(Value::some(Value::str(text)))
    }

    /// Tries until there is an answer. None when `end` came first.
    fn input_until<T>(
        &self,
        input: &Input,
        end: Option<Instant>,
        mut step: impl FnMut(&mut State) -> io::Result<T>,
    ) -> Result<Option<io::Result<T>>, Error> {
        let source = &*input.source;
        let mut state = lock(&source.state);
        loop {
            if input.closed.load(SeqCst) {
                return Err(Kind::of("Input").map_or_else(wrong, Kind::closed));
            }
            let result = step(&mut state);
            source.room.notify_one();
            if !matches!(&result, Err(e) if e.kind() == ErrorKind::WouldBlock) {
                return Ok(Some(result));
            }
            let mut time = self.piece()?;
            if let Some(end) = end {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Ok(None);
                }
                time = time.min(left);
            }
            // Others may ask meanwhile: the lock is free as long as this waits.
            state = source.news.wait_timeout(state, time).map_or_else(|e| e.into_inner().0, |(state, _)| state);
        }
    }
}
