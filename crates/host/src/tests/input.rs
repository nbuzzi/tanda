//! Lines of the standard input, with a reader in its place that a test feeds.
use super::*;
use crate::input::{Input, Source};
use std::io::{self, Read};
use std::sync::mpsc::{self, SyncSender};
use std::time::{Duration, Instant};

const MB: usize = 1 << 20;

/// Gives what the test sends, piece by piece. The end is when the test lets go of the other side.
struct Fed {
    from: mpsc::Receiver<io::Result<Vec<u8>>>,
    rest: Vec<u8>,
}

impl Read for Fed {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.rest.is_empty() {
            match self.from.recv() {
                Ok(piece) => self.rest = piece?,
                Err(_) => return Ok(0),
            }
        }
        let n = buffer.len().min(self.rest.len());
        buffer[..n].copy_from_slice(&self.rest[..n]);
        self.rest.drain(..n);
        Ok(n)
    }
}

struct Lines {
    p: Project,
    source: Arc<Source>,
    input: Value,
    feed: Option<SyncSender<io::Result<Vec<u8>>>>,
}

impl Lines {
    fn new() -> Lines {
        Lines::with(|_| {})
    }
    fn with(change: impl FnOnce(&mut Options)) -> Lines {
        // Without room: a piece is taken when `send` comes back.
        let (feed, from) = mpsc::sync_channel(0);
        let source = Source::new(Fed { from, rest: vec![] }).unwrap();
        let p = Project::with(&[], change);
        let input = p.host.keep("Input", Input::new(source.clone())).unwrap();
        Lines { p, source, input, feed: Some(feed) }
    }
    /// All of it, and then the end
    fn of(pieces: &[&[u8]]) -> Lines {
        let mut lines = Lines::new();
        let feed = lines.feed.take().unwrap();
        let pieces: Vec<Vec<u8>> = pieces.iter().map(|p| p.to_vec()).collect();
        std::thread::spawn(move || pieces.into_iter().all(|piece| feed.send(Ok(piece)).is_ok()));
        lines
    }
    fn send(&self, bytes: impl AsRef<[u8]>) {
        self.feed.as_ref().unwrap().send(Ok(bytes.as_ref().to_vec())).unwrap();
    }
    fn waits(&self, seconds: f64) -> Result<Value, Error> {
        self.p.host.call("input.wait_line", &[self.input.clone(), Value::Float(seconds)], &[])
    }
    #[track_caller]
    fn there(&self, seconds: f64) -> bool {
        self.waits(seconds).unwrap() == Value::Bool(true)
    }
    fn read(&self) -> Result<Value, Error> {
        self.p.host.call("input.read_line", std::slice::from_ref(&self.input), &[])
    }
    #[track_caller]
    fn line(&self, wants: &str) {
        assert!(self.there(20.0));
        assert_eq!(self.read().unwrap(), Value::some(Value::str(wants)));
    }
    #[track_caller]
    fn fails(&self, wants: &str) {
        assert!(self.there(20.0));
        assert_eq!(self.read().unwrap_err().to_string(), wants);
    }
    /// The end is there again each time.
    #[track_caller]
    fn end(&self) {
        for _ in 0..3 {
            assert!(self.there(20.0));
            assert_eq!(self.read().unwrap(), Value::None);
        }
        assert!(self.there(0.0));
    }
}

#[test]
fn ends_of_lines() {
    let all = |bytes: &[u8], wants: &[&str]| {
        // Whole, and each byte alone
        for pieces in [vec![bytes], bytes.chunks(1).collect()] {
            let lines = Lines::of(&pieces);
            wants.iter().for_each(|line| lines.line(line));
            lines.end();
        }
    };
    all(b"", &[]);
    all(b"\n", &[""]);
    all(b"a", &["a"]);
    all(b"a\n", &["a"]);
    all(b"a\n\nb", &["a", "", "b"]);
    all(b"a\r\nb\r\n", &["a", "b"]);
    all(b"a\rb\n\r\n\r", &["a\rb", "", "\r"]);
    all("ñandú 🦤\r\n日本".as_bytes(), &["ñandú 🦤", "日本"]);
    all(b"\0\n", &["\0"]);
    // What stands before UTF-8 on Windows goes away, and only at the start.
    all(b"\xef\xbb\xbfa\n\xef\xbb\xbfb\n", &["a", "\u{feff}b"]);
    all(b"\xef\xbb\xbf", &[]);
}

#[test]
fn a_piece_of_a_line_is_not_a_line() {
    let mut lines = Lines::new();
    assert!(!lines.there(0.0));
    let start = Instant::now();
    assert!(!lines.there(0.2) && start.elapsed() >= Duration::from_millis(200));
    for piece in [&b"a\xc3"[..], b"\xb1", b"b\r"] {
        lines.send(piece);
        assert!(!lines.there(0.1));
    }
    lines.send("\nc\nd");
    lines.line("añb");
    lines.line("c");
    assert!(!lines.there(0.1));
    lines.feed = None;
    lines.line("d");
    lines.end();
}

#[test]
fn a_line_has_a_limit() {
    let long = vec![b'x'; MB];
    let text = String::from_utf8(long.clone()).unwrap();
    let lines = Lines::of(&[&long, b"\r\n", &long, b"\n", &long, b"y\nshort\n", &long, b"y"]);
    lines.line(&text);
    lines.line(&text);
    lines.fails("R004 line 3 of the input has more than 1 MB");
    lines.line("short");
    lines.fails("R004 line 5 of the input has more than 1 MB");
    lines.end();
}

/// It is an error as soon as it is too long, and only once. The rest of the line is dropped, and nothing of it is kept.
#[test]
fn a_line_that_does_not_end_is_one_error() {
    let mut lines = Lines::new();
    let piece = vec![b'x'; 64 << 10];
    lines.send("a\n");
    lines.line("a");
    // Not from here: a piece is only taken when the ones before it were looked at.
    let (feed, count) = (lines.feed.clone().unwrap(), 5 * MB / piece.len());
    let feeder = std::thread::spawn(move || (0..count).for_each(|_| feed.send(Ok(piece.clone())).unwrap()));
    let mut errors = 0;
    while !feeder.is_finished() {
        if lines.there(0.001) {
            assert_eq!(lines.read().unwrap_err().to_string(), "R004 line 2 of the input has more than 1 MB");
            errors += 1;
        }
        assert!(lines.source.size() <= 3 * MB, "{}", lines.source.size());
    }
    assert_eq!(errors, 1);
    assert!(!lines.there(0.1));
    lines.send(b"\nb\n\xff");
    lines.line("b");
    lines.feed = None;
    lines.fails("R004 line 4 of the input is not text in UTF-8, from its byte 1");
    lines.end();
}

#[test]
fn whoever_writes_faster_has_to_wait() {
    let lines = Lines::new();
    let feed = lines.feed.clone().unwrap();
    let sent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = sent.clone();
    let line = "y".repeat(999) + "\n";
    let block = line.repeat(64);
    std::thread::spawn(move || {
        while feed.send(Ok(block.clone().into_bytes())).is_ok() {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    });
    for _ in 0..2000 {
        lines.line(&line[..999]);
        assert!(lines.source.size() <= MB, "{}", lines.source.size());
    }
    let start = Instant::now();
    // Nobody reads any more, so it stands still.
    let mut before = usize::MAX;
    while before != sent.load(std::sync::atomic::Ordering::SeqCst) {
        before = sent.load(std::sync::atomic::Ordering::SeqCst);
        assert!(start.elapsed() < Duration::from_secs(20) && before < 100, "{before}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn bytes_that_are_no_text() {
    let lines = Lines::of(&[b"good\nab\xc3\xb1\xffc\r\n\xc3\xb1\n".as_slice(), b"\xc3"]);
    lines.line("good");
    lines.fails("R004 line 2 of the input is not text in UTF-8, from its byte 5");
    lines.line("ñ");
    lines.fails("R004 line 4 of the input is not text in UTF-8, from its byte 1");
    lines.end();
}

#[test]
fn utf_16_has_a_hint() {
    for bytes in [&b"\xff\xfea\0\n\0"[..], b"\xfe\xff\0a\0\n"] {
        let lines = Lines::of(&[bytes]);
        lines.fails("R004 line 1 of the input is not text in UTF-8, from its byte 1. It looks like UTF-16, which stdin() reads");
    }
}

#[test]
fn an_input_that_cannot_be_read_is_one_error() {
    let mut lines = Lines::new();
    lines.send("a\nb");
    let feed = lines.feed.take().unwrap();
    for kind in [io::ErrorKind::Interrupted, io::ErrorKind::WouldBlock] {
        // These two only say that it has to be tried again.
        feed.send(Err(kind.into())).unwrap();
    }
    feed.send(Err(io::ErrorKind::IsADirectory.into())).unwrap();
    lines.line("a");
    // Half a line may be the beginning of another command, so it is not given.
    lines.fails("R010 cannot read the standard input: it is a folder");
    lines.end();
}

#[test]
fn two_values_of_one_input_and_two_threads() {
    let lines = Lines::new();
    let copy = lines.input.clone();
    assert!(copy == lines.input);
    let got = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..2).map(|_| scope.spawn(|| lines.read().unwrap())).collect();
        // Who asks for no time is not held up by those who wait.
        std::thread::sleep(Duration::from_millis(60));
        lines.waits(0.0).unwrap();
        lines.send("a\nb\n");
        threads.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
    });
    let line = |text: &str| Value::some(Value::str(text));
    assert!(got == [line("a"), line("b")] || got == [line("b"), line("a")], "{got:?}");
}

#[test]
fn a_wait_ends() {
    // By close, also with a line that is there
    let lines = Lines::new();
    std::thread::scope(|scope| {
        let waits = scope.spawn(|| lines.read());
        std::thread::sleep(Duration::from_millis(50));
        lines.p.host.call("open.close", std::slice::from_ref(&lines.input), &[]).unwrap();
        assert_eq!(waits.join().unwrap().unwrap_err().to_string(), "R010 this Input is closed");
    });
    lines.send("a\n");
    assert_eq!(lines.waits(0.0).unwrap_err().to_string(), "R010 this Input is closed");
    assert_eq!(lines.read().unwrap_err().to_string(), "R010 this Input is closed");
    // By the time of the run
    let lines = Lines::with(|o| o.seconds = Some(1));
    assert_eq!(lines.read().unwrap_err().to_string(), "R009 the program took more than 1 s");
    // By a stop, which is not an error that the program could catch
    for reads in [true, false] {
        let lines = Lines::with(|o| o.seconds = None);
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| if reads { lines.read() } else { lines.waits(1e19) });
            std::thread::sleep(Duration::from_millis(50));
            lines.p.host.stop().unwrap();
            assert_eq!(waits.join().unwrap().unwrap_err().to_string(), "R009 stopped");
        });
    }
    let lines = Lines::new();
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(lines.waits(bad).unwrap_err().code, "R001");
    }
}
