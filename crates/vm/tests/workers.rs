//! `Limits::workers`: who sends the answer of a request that ran beside others. The network is made up, so that a test can see which
//! thread writes, and can let a connection take only a little at a time.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};
use tanda_core::open::Kind;
use tanda_core::{Change, Error, Host, Need, Type, Value};
use tanda_vm::{run, Limits};

const REQUEST: &[u8] = b"GET /a HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";

/// One visitor who asks once. The server ends when the whole answer is here.
struct OneVisitor {
    /// So many bytes are taken at once
    takes: usize,
    accepted: AtomicBool,
    read: AtomicBool,
    closed: AtomicBool,
    got: Mutex<Vec<(ThreadId, Vec<u8>)>>,
    began: Instant,
}

impl OneVisitor {
    fn taking(takes: usize) -> OneVisitor {
        OneVisitor {
            takes,
            accepted: AtomicBool::new(false),
            read: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            got: Mutex::default(),
            began: Instant::now(),
        }
    }

    fn answer(&self) -> String {
        let got = self.got.lock().unwrap();
        String::from_utf8(got.iter().flat_map(|(_, bytes)| bytes.clone()).collect()).unwrap()
    }
}

impl Host for OneVisitor {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        let open = |kind: &str, id| Value::Open(Kind::of(kind).unwrap(), id);
        Ok(match name {
            "listen" => open("Listener", 1),
            "listener.port" => Value::Int(1),
            "listener.wait" => Value::Bool(!self.accepted.load(Ordering::SeqCst)),
            "listener.accept" => {
                self.accepted.store(true, Ordering::SeqCst);
                open("Tcp", 2)
            }
            "tcp.wait" => Value::Bool(!self.read.load(Ordering::SeqCst)),
            "tcp.read" => {
                self.read.store(true, Ordering::SeqCst);
                Value::Bytes(REQUEST.to_vec().into())
            }
            "open.close" => {
                if matches!(args.first(), Some(Value::Open(_, 2))) {
                    self.closed.store(true, Ordering::SeqCst);
                }
                Value::Unit
            }
            _ => return Err(Error::new("R011", format!("{name} is not there"))),
        })
    }
    fn write_now(&self, _: &Value, bytes: &[u8]) -> Option<Result<usize, Error>> {
        let taken = bytes.len().min(self.takes);
        self.got.lock().unwrap().push((thread::current().id(), bytes[..taken].to_vec()));
        Some(Ok(taken))
    }
    fn going(&self) -> Result<(), Error> {
        match self.closed.load(Ordering::SeqCst) || self.began.elapsed() > Duration::from_secs(20) {
            true => Err(Error::new("R009", "stopped")),
            false => Ok(()),
        }
    }
    fn declare(&self, _: &[Need]) -> Result<(), Error> {
        Ok(())
    }
    fn savepoint(&self) -> usize {
        0
    }
    fn rollback(&self, _: usize) -> Result<(), Error> {
        Ok(())
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        Ok(vec![])
    }
    fn print(&self, _: &str) {}
}

/// Serves the one visitor with so many workers.
fn serve(visitor: &OneVisitor, workers: usize) {
    let source = "needs listen(\"0\")\n@get(\"/a\") fn a() -> Str { \"the whole answer\" }\nweb_serve(\"0\")";
    let tree = tanda_syntax::parse(source).unwrap_or_else(|errors| panic!("{errors:?}"));
    let program = tanda_check::check(&tree, source).unwrap_or_else(|errors| panic!("{errors:?}"));
    run(&program, visitor, &Limits { workers, ..Limits::default() }).unwrap();
}

/// Writing to a connection is most of what a small request costs, so the thread of the server must not do all of it.
#[test]
fn a_thread_that_ran_the_handler_sends_the_answer() {
    let visitor = OneVisitor::taking(usize::MAX);
    serve(&visitor, 2);
    let got = visitor.got.lock().unwrap();
    assert_eq!(got.len(), 1);
    assert_ne!(got[0].0, thread::current().id(), "the thread of the server wrote it");
}

#[test]
fn what_a_connection_does_not_take_at_once_arrives_in_order() {
    for workers in [1, 2] {
        let visitor = OneVisitor::taking(7);
        serve(&visitor, workers);
        let answer = visitor.answer();
        assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{workers}: {answer}");
        assert!(answer.ends_with("\r\n\r\n\"the whole answer\""), "{workers}: {answer}");
        assert!(answer.contains("Connection: close\r\n"), "{workers}: {answer}");
    }
}
