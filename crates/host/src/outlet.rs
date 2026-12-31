//! Standard output and standard error of this process, for a server that must not wait for who reads them. Until `begin` a line is
//! written at once and in full, as a command needs it. From then on it waits in a buffer that a thread of its own writes, one for each
//! of the two. When a buffer is full, lines are dropped and counted, and the count is said when there is room again.
//! docs/decisions/065-logging.md has the reasons.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

/// So many bytes wait for one of the two. A line that comes when nothing waits is taken however long it is.
const ROOM: usize = 1 << 20;
/// A write that takes longer than this hangs, and the other output no longer waits for it to keep the order.
const PATIENCE: Duration = Duration::from_millis(100);
/// So long the lines that wait have when the process ends
const LAST: Duration = Duration::from_secs(1);

#[derive(Clone, Copy)]
pub enum Stream {
    Out,
    Err,
}

struct Side {
    /// Each with its place among the lines of both
    lines: VecDeque<(u64, Vec<u8>)>,
    /// Of the lines that wait and the one that is being written
    bytes: usize,
    /// The place of the line that is being written, and since when
    writing: Option<(u64, Instant)>,
    /// So many lines were dropped and not yet said
    gone: u64,
}

impl Side {
    const EMPTY: Side = Side { lines: VecDeque::new(), bytes: 0, writing: None, gone: 0 };
}

struct State {
    sides: [Side; 2],
    next: u64,
}

impl State {
    fn push(&mut self, to: usize, line: Vec<u8>) {
        self.next += 1;
        self.sides[to].bytes += line.len();
        self.sides[to].lines.push_back((self.next, line));
    }

    /// Says on standard error how many lines of this one are gone.
    fn count(&mut self, of: usize) {
        let gone = std::mem::take(&mut self.sides[of].gone);
        if gone > 0 {
            let (lines, were) = if gone == 1 { ("line", "was") } else { ("lines", "were") };
            let to = ["output", "error"][of];
            let note = format!("note: {gone} {lines} for standard {to} {were} left out, because nobody read it in time\n");
            self.push(Stream::Err as usize, note.into_bytes());
        }
    }
}

static BUFFERED: AtomicBool = AtomicBool::new(false);
static STATE: Mutex<State> = Mutex::new(State { sides: [Side::EMPTY, Side::EMPTY], next: 0 });
/// A line came, or one was written.
static NEWS: Condvar = Condvar::new();

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// From here on, and until the process ends, nothing that comes through here waits for a reader.
pub fn begin() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let start = |me: Stream| std::thread::Builder::new().spawn(move || run(me)).is_ok();
        // Without threads, such as at a limit of the system, lines are written as before.
        BUFFERED.store(start(Stream::Out) && start(Stream::Err), SeqCst);
    });
}

fn now(to: Stream, bytes: &[u8]) -> bool {
    fn all(mut to: impl std::io::Write, bytes: &[u8]) -> bool {
        to.write_all(bytes).and_then(|()| to.flush()).is_ok()
    }
    match to {
        Stream::Out => all(std::io::stdout().lock(), bytes),
        Stream::Err => all(std::io::stderr().lock(), bytes),
    }
}

/// A line of the program or of a server, with its end. It may be dropped after `begin`.
pub fn line(to: Stream, line: Vec<u8>) {
    if !BUFFERED.load(SeqCst) {
        now(to, &line);
        return;
    }
    let at = to as usize;
    let mut state = state();
    let side = &state.sides[at];
    // After the first one that did not fit, half of the room has to be free, so that not every other line is a note.
    let room = if side.gone > 0 { ROOM / 2 } else { ROOM };
    if side.bytes > 0 && side.bytes + line.len() > room {
        state.sides[at].gone += 1;
        return;
    }
    state.count(at);
    state.push(at, line);
    NEWS.notify_all();
}

/// What Tanda itself says, such as how a run ended: there is little of it, and it is never dropped. False when it could not be written,
/// which is only known before `begin`.
pub fn say(to: Stream, text: Vec<u8>) -> bool {
    if !BUFFERED.load(SeqCst) {
        return now(to, &text);
    }
    state().push(to as usize, text);
    NEWS.notify_all();
    true
}

/// Waits for the lines to be written, but not long: the process is about to end.
pub fn drain() {
    if !BUFFERED.load(SeqCst) {
        return;
    }
    let end = Instant::now() + LAST;
    let mut state = state();
    state.count(Stream::Out as usize);
    state.count(Stream::Err as usize);
    NEWS.notify_all();
    while state.sides.iter().any(|side| side.bytes > 0) {
        let Some(left) = end.checked_duration_since(Instant::now()) else { return };
        state = NEWS.wait_timeout(state, left).unwrap_or_else(|broken| broken.into_inner()).0;
    }
}

/// The thread that writes one of the two
fn run(me: Stream) {
    let (mine, other) = (me as usize, 1 - me as usize);
    let mut state = state();
    loop {
        let Some(&(place, _)) = state.sides[mine].lines.front() else {
            state = NEWS.wait(state).unwrap_or_else(|broken| broken.into_inner());
            continue;
        };
        // The lines of both go out in the order in which they came, as long as both are read: they may end in the same place.
        let theirs = &state.sides[other];
        let earlier = theirs.writing.map(|(at, _)| at).or_else(|| theirs.lines.front().map(|(at, _)| *at));
        let hangs = theirs.writing.is_some_and(|(_, since)| since.elapsed() >= PATIENCE);
        if earlier.is_some_and(|at| at < place) && !hangs {
            state = NEWS.wait_timeout(state, PATIENCE).unwrap_or_else(|broken| broken.into_inner()).0;
            continue;
        }
        let Some((_, line)) = state.sides[mine].lines.pop_front() else { continue };
        state.sides[mine].writing = Some((place, Instant::now()));
        drop(state);
        now(me, &line);
        state = self::state();
        state.sides[mine].writing = None;
        state.sides[mine].bytes -= line.len();
        if state.sides[mine].lines.is_empty() {
            state.count(mine);
        }
        NEWS.notify_all();
    }
}
