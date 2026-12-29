//! The machine of Tanda with the smallest host that can run a server: sockets, text files and variables of the environment, all from
//! the standard library. The same source is built for this system and for WASI (wasm32-wasip2), so the difference between the two is
//! the price of WebAssembly and nothing else. It checks no permissions: the runtime of WASI has its own.
//!
//! usage: tanda-wasi FILE [ARGUMENT...]
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tanda_core::open::Kind;
use tanda_core::{Change, Error, Host, Need, Sources, Type, Value};
use tanda_vm::Limits;

enum Open {
    Listener(TcpListener, Option<TcpStream>),
    /// And what was read before the program asked for it: WASI cannot look without taking (`peek`).
    Tcp(TcpStream, Vec<u8>),
}

#[derive(Default)]
struct Small {
    open: Mutex<(u64, HashMap<u64, Open>)>,
    args: Vec<String>,
}

fn network(error: std::io::Error) -> Error {
    Error::new("R013", error.to_string())
}

/// Tries until it does not say "nothing yet", or until the time is over.
fn until<T>(seconds: f64, mut step: impl FnMut() -> std::io::Result<T>) -> Result<Option<T>, Error> {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    loop {
        match step() {
            Ok(value) => return Ok(Some(value)),
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => return Err(network(e)),
        }
        if Instant::now() >= end {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_micros(200));
    }
}

impl Small {
    fn keep(&self, kind: &str, thing: Open) -> Value {
        let mut open = self.open.lock().unwrap();
        open.0 += 1;
        let id = open.0;
        open.1.insert(id, thing);
        Value::Open(Kind::of(kind).unwrap(), id)
    }
}

impl Host for Small {
    fn call(&self, name: &str, args: &[Value], _: &[Type]) -> Result<Value, Error> {
        let text = |i: usize| match args.get(i) {
            Some(Value::Str(text)) => text.to_string(),
            _ => String::new(),
        };
        match name {
            "args" => return Ok(Value::List(self.args.iter().map(|a| Value::str(a.clone())).collect::<Vec<_>>().into())),
            "env" => return Ok(std::env::var(text(0)).map_or(Value::None, |v| Value::some(Value::str(v)))),
            "exists" => return Ok(Value::Bool(std::path::Path::new(&text(0)).exists())),
            "read" => return std::fs::read_to_string(text(0)).map(Value::str).map_err(network),
            "write" => return std::fs::write(text(0), text(1)).map(|()| Value::Unit).map_err(network),
            "save" => return Ok(Value::Unit),
            "listen" => {
                let listener = TcpListener::bind(text(0)).map_err(network)?;
                listener.set_nonblocking(true).map_err(network)?;
                return Ok(self.keep("Listener", Open::Listener(listener, None)));
            }
            _ => {}
        }
        let Some(Value::Open(_, id)) = args.first() else { return Err(Error::new("R011", format!("{name}: not in this experiment"))) };
        let seconds = if let Some(Value::Float(s)) = args.get(1) { *s } else { 30.0 };
        let mut open = self.open.lock().unwrap();
        if name == "open.close" {
            open.1.remove(id);
            return Ok(Value::Unit);
        }
        let (stream, came) = match (open.1.get_mut(id), name) {
            (Some(Open::Listener(listener, _)), "listener.port") => {
                return Ok(Value::Int(listener.local_addr().map_err(network)?.port().into()));
            }
            (Some(Open::Listener(listener, next)), "listener.wait") => {
                if next.is_none() {
                    *next = until(seconds, || listener.accept())?.map(|(stream, _)| stream);
                }
                return Ok(Value::Bool(next.is_some()));
            }
            (Some(Open::Listener(listener, next)), "listener.accept") => {
                let stream = match next.take() {
                    Some(stream) => stream,
                    None => until(seconds, || listener.accept())?.ok_or_else(|| Error::new("R013", "nobody came"))?.0,
                };
                stream.set_nonblocking(true).map_err(network)?;
                let _ = stream.set_nodelay(true);
                drop(open);
                return Ok(self.keep("Tcp", Open::Tcp(stream, vec![])));
            }
            (Some(Open::Tcp(stream, came)), _) => (stream, came),
            _ => return Err(Error::new("R010", "this is closed")),
        };
        match (name, args.get(1)) {
            ("tcp.wait", _) if !came.is_empty() => Ok(Value::Bool(true)),
            // The end of the connection is something too: the next read finds it again.
            ("tcp.wait", _) => {
                let mut buffer = [0; 4096];
                let n = until(seconds, || stream.read(&mut buffer))?;
                came.extend_from_slice(&buffer[..n.unwrap_or(0)]);
                Ok(Value::Bool(n.is_some()))
            }
            ("tcp.read", _) if !came.is_empty() => Ok(Value::Bytes(std::mem::take(came).into())),
            ("tcp.read", Some(Value::Int(max))) => {
                let mut buffer = vec![0; (*max).clamp(1, 64 << 10) as usize];
                let n = until(30.0, || stream.read(&mut buffer))?.unwrap_or(0);
                buffer.truncate(n);
                Ok(Value::Bytes(buffer.into()))
            }
            ("tcp.write", Some(Value::Bytes(data))) => {
                let mut rest = &data[..];
                while !rest.is_empty() {
                    let n = until(30.0, || stream.write(rest))?.ok_or_else(|| Error::new("R013", "the other side does not read"))?;
                    rest = &rest[n..];
                }
                Ok(Value::Unit)
            }
            _ => Err(Error::new("R011", format!("{name}: not in this experiment"))),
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
    fn print(&self, line: &str) {
        println!("{line}");
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let file = args.next().expect("usage: tanda-wasi FILE [ARGUMENT...]");
    let source = std::fs::read_to_string(&file).expect("cannot read the file");
    let refuse = |diags: Vec<tanda_core::Diag>| -> ! {
        let sources = Sources::new(&source);
        for d in diags {
            eprintln!("{} {:?} {}", d.code, sources.place(d.span), d.msg);
        }
        std::process::exit(2)
    };
    let ast = tanda_syntax::parse(&source).unwrap_or_else(|d| refuse(d));
    let program = tanda_check::check(&ast, &source).unwrap_or_else(|d| refuse(d));
    let host = Small { args: args.collect(), ..Small::default() };
    let limits = Limits { seconds: None, ..Limits::default() };
    match tanda_vm::run(&program, &host, &limits) {
        Ok(Value::Unit) => {}
        Ok(value) => println!("{}", tanda_std::text(&value)),
        Err(error) => {
            eprintln!("{} {}", error.code, error.msg);
            std::process::exit(1)
        }
    }
}
