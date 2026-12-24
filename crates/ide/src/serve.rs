//! A session over an input and an output, one message per line. It lives as long as the program that started it: when that one dies,
//! however it dies, the system closes the pipe, and the end of the input ends everything here.
use crate::protocol;
use crate::session::{Engine, Events, Session};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

enum Next {
    Line(Vec<u8>),
    TooLong,
    End,
}

/// Serves until the window says `shutdown`, the input ends, or nobody reads the output any more. `give_up` is called from another thread when
/// the input ended and the rest did not follow in time: the process has to end then.
pub fn serve<E: Engine>(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    make: impl FnOnce(Events) -> E,
    give_up: impl FnOnce() + Send + 'static,
) {
    let (send, receive) = sync_channel(1);
    let closed = send.clone();
    let output = Mutex::new(output);
    let unread = Arc::new(AtomicBool::new(false));
    let nobody = unread.clone();
    let session = Session::new(make, move |mut line| {
        line.push('\n');
        let mut output = output.lock().unwrap_or_else(|broken| broken.into_inner());
        if output.write_all(line.as_bytes()).and_then(|()| output.flush()).is_err() {
            nobody.store(true, SeqCst);
            // Wakes the loop below. When there is no room, a message is waiting that wakes it too.
            let _ = closed.try_send(Next::End);
        }
    });
    std::thread::spawn(move || {
        let mut input = BufReader::new(input);
        loop {
            let next = read(&mut input, protocol::limit("lineBytes")).unwrap_or(Next::End);
            let last = matches!(next, Next::End);
            if last {
                // Before the message: the other side may be stuck with an output that nobody reads.
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(protocol::limit("endSeconds") as u64 + 1));
                    give_up();
                });
                let _ = send.send(next);
                return;
            }
            if send.send(next).is_err() {
                return;
            }
        }
    });
    loop {
        let next = receive.recv().unwrap_or(Next::End);
        if unread.load(SeqCst) {
            return session.end();
        }
        match next {
            Next::Line(line) if line.trim_ascii().is_empty() => {}
            Next::Line(line) => {
                if !session.take(&line) {
                    return;
                }
            }
            Next::TooLong => session.too_long(),
            Next::End => return session.end(),
        }
    }
}

/// A line that is too long is read to its end and not kept. What has no end of line was cut off, and is no message.
fn read(input: &mut impl BufRead, most: usize) -> io::Result<Next> {
    let mut line = vec![];
    input.by_ref().take(most as u64 + 1).read_until(b'\n', &mut line)?;
    if line.last() == Some(&b'\n') {
        line.pop();
        return Ok(Next::Line(line));
    }
    if line.len() <= most {
        return Ok(Next::End);
    }
    drop(line);
    loop {
        let part = input.fill_buf()?;
        if part.is_empty() {
            return Ok(Next::End);
        }
        let end = part.iter().position(|b| *b == b'\n');
        let used = end.map_or(part.len(), |at| at + 1);
        input.consume(used);
        if end.is_some() {
            return Ok(Next::TooLong);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_dropped_and_the_next_one_is_read() {
        let mut input = BufReader::with_capacity(3, &b"12345\n123456\n1\n12"[..]);
        let mut seen = vec![];
        loop {
            match read(&mut input, 5).unwrap() {
                Next::Line(line) => seen.push(String::from_utf8(line).unwrap()),
                Next::TooLong => seen.push("too long".into()),
                Next::End => break,
            }
        }
        assert_eq!(seen, ["12345", "too long", "1"]);
    }
}
