//! TCP and UDP, only on this computer and with ports that the system chooses.
use super::*;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

fn call(p: &Project, name: &str, args: &[Value]) -> Result<Value, Error> {
    p.host.call(name, args, &[])
}
#[track_caller]
fn ok(p: &Project, name: &str, args: &[Value]) -> Value {
    call(p, name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
}
#[track_caller]
fn fails(p: &Project, wants: &str, name: &str, args: &[Value]) {
    let e = call(p, name, args).err().unwrap_or_else(|| panic!("{name} {args:?} should fail"));
    assert!(e.to_string().contains(wants) && !e.msg.contains('\n'), "{name} {args:?}: {e}");
}
fn int(value: Value) -> i64 {
    let Value::Int(n) = value else { panic!("{value:?}") };
    n
}
fn data(value: Value) -> Vec<u8> {
    let Value::Bytes(bytes) = value else { panic!("{value:?}") };
    bytes.to_vec()
}
fn one(value: &Value) -> &[Value] {
    std::slice::from_ref(value)
}
fn at(value: &Value, i: usize) -> Value {
    let Value::Tuple(items) = value else { panic!("{value:?}") };
    items[i].clone()
}
fn s(text: &str) -> Value {
    Value::str(text)
}
fn n(x: i64) -> Value {
    Value::Int(x)
}
fn secs(x: f64) -> Value {
    Value::Float(x)
}
fn these(names: &[&str]) -> Allow {
    Allow::These(names.iter().map(|n| n.to_string()).collect())
}
fn port_of(p: &Project, listener: &Value) -> i64 {
    int(ok(p, "listener.port", one(listener)))
}

/// Both ends of one connection, made by the program itself
fn pair(p: &Project) -> (Value, Value) {
    let l = ok(p, "listen", &[s("0")]);
    let a = ok(p, "connect", &[s(&format!("127.0.0.1:{}", port_of(p, &l)))]);
    let b = ok(p, "listener.accept", one(&l));
    ok(p, "open.close", &[l]);
    (a, b)
}

/// A connection of the program to an end that the test has in its hand
fn outside(p: &Project) -> (Value, TcpStream) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let a = ok(p, "connect", &[s(&l.local_addr().unwrap().to_string())]);
    (a, l.accept().unwrap().0)
}

/// Gives other threads time to begin to wait. The tests are right as well when they did not.
fn soon() {
    std::thread::sleep(Duration::from_millis(100));
}

#[test]
fn both_ends_talk() {
    let p = Project::new(&[]);
    let (a, b) = pair(&p);
    ok(&p, "tcp.write", &[a.clone(), s("uno\r\nñandú\n\nlast")]);
    ok(&p, "tcp.write", &[a.clone(), Value::Bytes(Arc::new(vec![b'!', b'\n', 0xff, 0]))]);
    let line = || ok(&p, "tcp.read_line", one(&b));
    for text in ["uno", "ñandú", "", "last!"] {
        assert_eq!(line(), Value::some(s(text)));
    }
    let mut seen = vec![];
    while seen.len() < 2 {
        let some = data(ok(&p, "tcp.read", &[b.clone(), n(1)]));
        assert_eq!(some.len(), 1);
        seen.extend(some);
    }
    assert_eq!(seen, [0xff, 0]);
    ok(&p, "tcp.write", &[b.clone(), s("")]);
    ok(&p, "tcp.write", &[b.clone(), s("back")]);
    ok(&p, "open.close", one(&b));
    let mut all = vec![];
    loop {
        let some = data(ok(&p, "tcp.read", &[a.clone(), n(i64::MAX)]));
        if some.is_empty() {
            break;
        }
        all.extend(some);
    }
    assert_eq!(all, b"back");
    // The end stays the end.
    assert!(data(ok(&p, "tcp.read", &[a.clone(), n(5)])).is_empty());
    assert_eq!(ok(&p, "tcp.read_line", one(&a)), Value::None);
    assert_eq!(ok(&p, "tcp.wait", &[a.clone(), secs(0.0)]), Value::Bool(true), "the end does not have to be waited for");
    for name in ["tcp.read_line", "tcp.read", "tcp.write", "tcp.wait"] {
        let more = match name {
            "tcp.read" => vec![b.clone(), n(1)],
            "tcp.write" => vec![b.clone(), s("x")],
            "tcp.wait" => vec![b.clone(), secs(0.0)],
            _ => vec![b.clone()],
        };
        fails(&p, "R010 this Tcp is closed", name, &more);
    }
    for bad in [0, -1, i64::MIN] {
        fails(&p, "R001 read takes", "tcp.read", &[a.clone(), n(bad)]);
    }
    // The same rule and the same words as in `wait(seconds)`
    for (bad, shown) in [(-0.1, "-0.1"), (f64::NAN, "NaN"), (f64::NEG_INFINITY, "-inf"), (f64::INFINITY, "inf"), (1e300, "1e300")] {
        let e = format!("R001 wait takes seconds from 0 to 1e19, and not {shown}");
        fails(&p, &e, "tcp.wait", &[a.clone(), secs(bad)]);
        fails(&p, &e, "wait", &[secs(bad)]);
    }
}

#[test]
fn an_outside_that_does_what_it_wants() {
    let p = Project::new(&[]);
    // The last line has no end, and it is one.
    let (a, mut out) = outside(&p);
    out.write_all(b"a\nb").unwrap();
    drop(out);
    let line = |a: &Value| call(&p, "tcp.read_line", one(a));
    assert_eq!((line(&a).unwrap(), line(&a).unwrap(), line(&a).unwrap()), (Value::some(s("a")), Value::some(s("b")), Value::None));

    // A line that is too long is an error that the program can catch.
    let (a, mut out) = outside(&p);
    std::thread::scope(|scope| {
        scope.spawn(move || {
            // The program closes it when it had enough.
            let _ = out.write_all(&vec![b'x'; (1 << 20) + (64 << 10)]);
            let _ = out.read(&mut [0]);
        });
        let e = line(&a).unwrap_err();
        assert_eq!(e.to_string(), "R013 the other side sent more than 1 MB without the end of a line");
        ok(&p, "open.close", one(&a));
    });

    // A line that is not text is an error, and the next one is fine.
    let (a, mut out) = outside(&p);
    out.write_all(b"\xff\xfe\nfine\n").unwrap();
    assert!(line(&a).unwrap_err().to_string().starts_with("R004 the line is not text"));
    assert_eq!(line(&a).unwrap(), Value::some(s("fine")));

    // Writing to who is gone ends in an error.
    drop(out);
    let e = (0..).find_map(|_| call(&p, "tcp.write", &[a.clone(), s("x")]).err()).unwrap();
    assert!(e.code == "R013" && e.msg.contains("closed the connection"), "{e}");
}

/// The system tells about it only once, and `wait` must not be the only one who hears it: the connection did not end well.
#[test]
fn what_broke_during_a_wait_is_an_error_of_the_next_read() {
    for name in ["tcp.read", "tcp.read_line"] {
        let p = Project::new(&[]);
        let (a, out) = outside(&p);
        ok(&p, "tcp.write", &[a.clone(), s("nobody reads this")]);
        out.peek(&mut [0]).unwrap();
        // Something was left unread, so this is no good end.
        drop(out);
        for _ in 0..2 {
            assert_eq!(ok(&p, "tcp.wait", &[a.clone(), secs(50.0)]), Value::Bool(true));
        }
        let args = if name == "tcp.read" { vec![a, n(1)] } else { vec![a] };
        fails(&p, "R013 the other side has closed the connection", name, &args);
        // Once, and then it is the end, so a loop over all lines ends.
        for _ in 0..2 {
            assert_eq!(ok(&p, "tcp.wait", &[args[0].clone(), secs(0.0)]), Value::Bool(true));
            assert_eq!(ok(&p, "tcp.wait_line", &[args[0].clone(), secs(0.0)]), Value::Bool(true));
            let end = ok(&p, name, &args);
            assert!(end == Value::None || end == Value::Bytes(Arc::default()), "{end:?}");
        }
    }
}

#[test]
fn half_a_line_before_a_break_is_no_line() {
    for waits in [false, true] {
        let p = Project::new(&[]);
        let (a, mut out) = outside(&p);
        out.write_all(b"one\nhal").unwrap();
        assert_eq!(ok(&p, "tcp.read_line", one(&a)), Value::some(s("one")));
        ok(&p, "tcp.write", &[a.clone(), s("nobody reads this")]);
        out.peek(&mut [0]).unwrap();
        drop(out);
        if waits {
            assert_eq!(ok(&p, "tcp.wait_line", &[a.clone(), secs(50.0)]), Value::Bool(true));
        }
        fails(&p, "R013 the other side has closed the connection", "tcp.read_line", one(&a));
        assert_eq!(ok(&p, "tcp.read_line", one(&a)), Value::None);
        assert_eq!(ok(&p, "tcp.read", &[a, n(9)]), Value::Bytes(Arc::default()));
    }
}

#[test]
fn after_a_line_that_is_too_long_the_next_one_comes() {
    const LONG: &str = "R013 the other side sent more than 1 MB";
    let p = Project::new(&[]);
    let (a, out) = outside(&p);
    let wait = |time: f64| ok(&p, "tcp.wait_line", &[a.clone(), secs(time)]);
    let line = || ok(&p, "tcp.read_line", one(&a));
    std::thread::scope(|scope| {
        let send = |bytes: Vec<u8>| {
            let mut out = &out;
            scope.spawn(move || out.write_all(&bytes).unwrap());
        };
        // Much longer, two of them, and lines before, between and after
        let long = |n: usize| "x".repeat(n);
        send(format!("a\n{}\nb\r\n{}\r\n\nc\n", long(5 << 20), long((1 << 20) + 1)).into());
        assert_eq!(line(), Value::some(s("a")));
        // To wait takes nothing away.
        assert_eq!((wait(50.0), wait(0.0)), (Value::Bool(true), Value::Bool(true)));
        fails(&p, LONG, "tcp.read_line", one(&a));
        assert_eq!((wait(50.0), line()), (Value::Bool(true), Value::some(s("b"))));
        fails(&p, LONG, "tcp.read_line", one(&a));
        assert_eq!((line(), line()), (Value::some(s("")), Value::some(s("c"))));
        assert_eq!(wait(0.0), Value::Bool(false));

        // The rest is for `read`, when the program asks for it.
        send(format!("{}yz\n", long((1 << 20) + (64 << 10))).into());
        fails(&p, LONG, "tcp.read_line", one(&a));
        let rest = data(ok(&p, "tcp.read", &[a.clone(), n(1 << 16)]));
        assert!(!rest.is_empty() && rest.iter().all(|b| b"xyz\n".contains(b)));
        while !rest.ends_with(b"\n") && !data(ok(&p, "tcp.read", &[a.clone(), n(1 << 16)])).ends_with(b"\n") {}
    });
    // The end while the rest is dropped is an end like any other.
    std::thread::scope(|scope| {
        let mut out = &out;
        scope.spawn(move || {
            out.write_all(&vec![b'x'; 3 << 20]).unwrap();
            out.shutdown(std::net::Shutdown::Write).unwrap();
        });
        fails(&p, LONG, "tcp.read_line", one(&a));
        assert_eq!((wait(50.0), line(), line()), (Value::Bool(true), Value::None, Value::None));
    });
}

/// What is dropped takes the time of whoever sends it, and no memory.
#[test]
fn a_line_without_end_has_a_time_and_a_size() {
    let p = Project::new(&[]);
    let (a, mut out) = outside(&p);
    std::thread::scope(|scope| {
        scope.spawn(move || while out.write(&[b'x'; 64 << 10]).is_ok() {});
        fails(&p, "R013 the other side sent more than 1 MB", "tcp.read_line", one(&a));
        assert_eq!(ok(&p, "tcp.wait_line", &[a.clone(), secs(0.5)]), Value::Bool(false));
        ok(&p, "open.close", one(&a));
    });
}

#[test]
fn a_large_write_waits_for_the_reader() {
    let p = Project::new(&[]);
    let (a, mut out) = outside(&p);
    let size = 20 << 20;
    std::thread::scope(|scope| {
        let (p, a) = (&p, &a);
        // Two threads write at once, and what each one writes stays together.
        for letter in ["a", "b"] {
            scope.spawn(move || ok(p, "tcp.write", &[a.clone(), Value::str(letter.repeat(size))]));
        }
        let mut all = vec![0; size * 2];
        out.read_exact(&mut all).unwrap();
        assert!(all[..size].iter().all(|b| *b == all[0]) && all[size..].iter().all(|b| *b == all[size]) && all[0] != all[size]);
    });
}

#[test]
fn waiting_with_a_time_of_its_own_is_no_error() {
    let p = Project::new(&[]);
    let l = ok(&p, "listen", &[s("0")]);
    let wait = |name: &str, of: &Value, time: f64| ok(&p, name, &[of.clone(), secs(time)]);
    assert_eq!(wait("listener.wait", &l, 0.0), Value::Bool(false));
    assert_eq!(wait("listener.wait", &l, 0.12), Value::Bool(false));
    let a = ok(&p, "connect", &[s(&format!("localhost:{}", port_of(&p, &l)))]);
    // Far more than a clock can count, and it comes at once.
    assert_eq!(wait("listener.wait", &l, 1.8e19), Value::Bool(true));
    assert_eq!(wait("listener.wait", &l, 1e18), Value::Bool(true), "it is still there");
    let b = ok(&p, "listener.accept", one(&l));
    assert_eq!(wait("tcp.wait", &a, 0.01), Value::Bool(false));
    ok(&p, "tcp.write", &[b, s("x\ny")]);
    assert_eq!(wait("tcp.wait", &a, 50.0), Value::Bool(true));
    ok(&p, "tcp.read_line", one(&a));
    assert_eq!(wait("tcp.wait", &a, 50.0), Value::Bool(true), "what was read ahead counts");
    assert_eq!(data(ok(&p, "tcp.read", &[a.clone(), n(9)])), b"y");
    assert_eq!(wait("tcp.wait", &a, 0.0), Value::Bool(false));
}

#[test]
fn many_are_waited_for_together() {
    let p = Project::new(&[]);
    let l = ok(&p, "listen", &[s("0")]);
    let (a, b) = pair(&p);
    let all = [l.clone(), a.clone(), n(1)];
    let time = |open: &[Value], longest: u64| {
        let start = Instant::now();
        p.host.wait_any(open, Duration::from_millis(longest));
        start.elapsed()
    };
    assert!(time(&all, 60) >= Duration::from_millis(50), "nothing comes");
    ok(&p, "tcp.write", &[b, s("x")]);
    assert!(time(&all, 20_000) < Duration::from_secs(10), "something to read");
    assert_eq!(data(ok(&p, "tcp.read", &[a.clone(), n(9)])), b"x");
    let other = TcpStream::connect(("127.0.0.1", port_of(&p, &l) as u16)).unwrap();
    assert!(time(&all, 20_000) < Duration::from_secs(10), "somebody who connects");
    ok(&p, "listener.accept", one(&l));
    drop(other);
    ok(&p, "open.close", &[a]);
    ok(&p, "open.close", &[l]);
    assert!(time(&all, 20_000) < Duration::from_secs(10), "nothing is open any more");
}

#[test]
fn closing_ends_every_wait() {
    let p = Project::new(&[]);
    let (a, b) = pair(&p);
    let l = ok(&p, "listen", &[s("0")]);
    let u = ok(&p, "listen_udp", &[s("0")]);
    std::thread::scope(|scope| {
        let mut waits = vec![];
        for (name, args) in [
            ("tcp.read", vec![a.clone(), n(1)]),
            ("tcp.read_line", vec![a.clone()]),
            ("tcp.wait", vec![a.clone(), secs(1e9)]),
            ("listener.accept", vec![l.clone()]),
            ("listener.wait", vec![l.clone(), secs(1e9)]),
            ("udp.receive", vec![u.clone()]),
        ] {
            let p = &p;
            waits.push(scope.spawn(move || call(p, name, &args).unwrap_err().to_string()));
        }
        soon();
        // Another thread uses the same connection meanwhile.
        ok(&p, "tcp.write", &[a.clone(), s("still works")]);
        assert_eq!(data(ok(&p, "tcp.read", &[b.clone(), n(5)])), b"still");
        for open in [&a, &l, &u] {
            ok(&p, "open.close", one(open));
        }
        for wait in waits {
            let said = wait.join().unwrap();
            assert!(said.starts_with("R010 this ") && said.ends_with(" is closed"), "{said}");
        }
    });
}

#[test]
fn the_time_of_the_run_ends_every_wait() {
    let p = Project::with(&[], |o| o.seconds = Some(1));
    let l = ok(&p, "listen", &[s("0")]);
    let (a, _out) = outside(&p);
    std::thread::scope(|scope| {
        for (name, args) in [
            ("listener.accept", vec![l.clone()]),
            ("tcp.read", vec![a.clone(), n(1)]),
            ("tcp.wait", vec![a.clone(), secs(1.8e19)]),
            // Nobody reads it, so it does not fit into what the system keeps.
            ("tcp.write", vec![a.clone(), Value::str("x".repeat(100 << 20))]),
        ] {
            let p = &p;
            scope.spawn(move || fails(p, "R009 the program took more than 1 s", name, &args));
        }
    });
}

/// Somebody who does not answer: the room for connections that nobody accepted is full, so the system leaves the next ones waiting.
#[cfg(target_os = "linux")]
fn silent() -> (TcpListener, Vec<TcpStream>) {
    use std::os::fd::AsRawFd;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    // SAFETY: the socket is open and listens already. This only makes its room smaller.
    assert_eq!(unsafe { libc::listen(l.as_raw_fd(), 0) }, 0);
    let to = l.local_addr().unwrap();
    let mut full = vec![];
    while let Ok(stream) = TcpStream::connect_timeout(&to, Duration::from_millis(500)) {
        full.push(stream);
        assert!(full.len() < 100, "it always answers");
    }
    (l, full)
}

#[test]
fn stopping_the_run_ends_every_wait_also_without_a_limit_of_time() {
    let p = Project::with(&[("a", "0")], |o| o.seconds = None);
    let l = ok(&p, "listen", &[s("0")]);
    let u = ok(&p, "listen_udp", &[s("0")]);
    let (a, mut out) = outside(&p);
    let (full, _nobody_reads) = outside(&p);
    p.ok("write", &["a", "1"]);
    let mut waits = vec![
        ("listener.accept", vec![l.clone()]),
        ("listener.wait", vec![l, secs(1e18)]),
        ("tcp.read", vec![a.clone(), n(1)]),
        ("tcp.read_line", vec![a.clone()]),
        ("tcp.wait", vec![a, secs(1e18)]),
        ("tcp.write", vec![full.clone(), Value::str("x".repeat(100 << 20))]),
        // One of the two waits for the other.
        ("tcp.write", vec![full, Value::str("y".repeat(100 << 20))]),
        ("udp.receive", vec![u.clone()]),
        ("udp.wait", vec![u, secs(1e18)]),
    ];
    #[cfg(target_os = "linux")]
    let nobody = silent();
    #[cfg(target_os = "linux")]
    waits.push(("connect", vec![s(&nobody.0.local_addr().unwrap().to_string())]));
    waits.push(("wait", vec![secs(1e18)]));
    std::thread::scope(|scope| {
        let p = &p;
        let waits: Vec<_> = waits.into_iter().map(|(name, args)| (name, scope.spawn(move || call(p, name, &args)))).collect();
        soon();
        let start = Instant::now();
        let early: Vec<_> = waits.iter().map(|(_, wait)| wait.is_finished()).collect();
        p.host.stop().unwrap();
        for ((name, wait), early) in waits.into_iter().zip(early) {
            let end = wait.join().unwrap();
            assert!(!early, "{name} did not wait: {end:?}");
            let e = end.unwrap_err();
            assert_eq!(e.to_string(), "R009 stopped", "{name}");
        }
        // To reach an address may take 30 seconds, and nobody waits for that.
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    });
    assert_eq!((out.read(&mut [0]).unwrap(), p.disk("a")), (0, "0".into()));
    fails(&p, "R009 stopped", "listen", &[s("0")]);
    fails(&p, "R009 stopped", "connect", &[s("127.0.0.1:1")]);
}

#[test]
fn a_save_leaves_connections_open_and_an_error_closes_them() {
    let p = Project::with(&[], |o| o.seconds = None);
    let (a, mut out) = outside(&p);
    for turn in ["1", "2"] {
        p.ok("write", &["a", turn]);
        p.ok("save", &[]);
        ok(&p, "tcp.write", &[a.clone(), s("x")]);
        out.read_exact(&mut [0]).unwrap();
        out.write_all(b"y\n").unwrap();
        assert_eq!(ok(&p, "tcp.read_line", one(&a)), Value::some(s("y")));
    }
    p.ok("write", &["a", "3"]);
    p.host.take_back().unwrap();
    assert_eq!((out.read(&mut [0]).unwrap(), p.disk("a")), (0, "2".into()));
}

#[test]
fn packets() {
    let p = Project::new(&[]);
    let (server, client) = (ok(&p, "listen_udp", &[s("0")]), ok(&p, "udp", &[]));
    fails(&p, "R013 nothing was sent from this Udp yet", "udp.receive", one(&client));
    fails(&p, "R013 nothing was sent", "udp.port", one(&client));
    let to = s(&format!("localhost:{}", int(ok(&p, "udp.port", one(&server)))));
    assert_eq!(ok(&p, "udp.wait", &[server.clone(), secs(0.0)]), Value::Bool(false));
    ok(&p, "udp.send_to", &[client.clone(), to.clone(), s("ñ")]);
    assert_eq!(ok(&p, "udp.wait", &[server.clone(), secs(50.0)]), Value::Bool(true));
    let got = ok(&p, "udp.receive", one(&server));
    assert_eq!(data(at(&got, 1)), "ñ".as_bytes());
    let from = at(&got, 0);
    assert_eq!(string(&from), format!("127.0.0.1:{}", int(ok(&p, "udp.port", one(&client)))));
    // An empty packet is one too, and so is the largest.
    ok(&p, "udp.reply", &[server.clone(), from.clone(), s("")]);
    assert!(data(at(&ok(&p, "udp.receive", one(&client)), 1)).is_empty());
    ok(&p, "udp.reply", &[server.clone(), from.clone(), Value::Bytes(Arc::new(vec![7; 65_507]))]);
    assert_eq!(data(at(&ok(&p, "udp.receive", one(&client)), 1)).len(), 65_507);
    let e = "R013 a packet of UDP has at most 65507 bytes, and this one 65508";
    fails(&p, e, "udp.reply", &[server.clone(), from, Value::Bytes(Arc::new(vec![7; 65_508]))]);
    for stranger in ["127.0.0.1:1", "", "localhost:80", "ñ"] {
        fails(&p, "R011 cannot reply to", "udp.reply", &[server.clone(), s(stranger), s("x")]);
    }

    // Who was never asked does not get in.
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = int(ok(&p, "udp.port", one(&client)));
    stranger.send_to(b"evil", format!("127.0.0.1:{port}")).unwrap();
    assert_eq!(ok(&p, "udp.wait", &[client.clone(), secs(0.2)]), Value::Bool(false));
    let from = at(&got, 0);
    ok(&p, "udp.reply", &[server.clone(), from, s("good")]);
    assert_eq!(data(at(&ok(&p, "udp.receive", one(&client)), 1)), b"good");
    fails(&p, "that address is IPv6", "udp.send_to", &[client, s("[::1]:9"), s("x")]);
}

#[test]
fn what_began_on_this_computer_stays_there() {
    let p = Project::new(&[]);
    let to = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = to.local_addr().unwrap().port();
    // 192.0.2.1 is an address for documentation, and nothing goes there.
    let e = "R013 cannot send to 192.0.2.1:9: this Udp only reaches this computer";
    let u = ok(&p, "udp", &[]);
    ok(&p, "udp.send_to", &[u.clone(), s(&format!("localhost:{port}")), s("x")]);
    fails(&p, e, "udp.send_to", &[u.clone(), s("192.0.2.1:9"), s("x")]);
    ok(&p, "udp.send_to", &[u, s(&format!("127.0.0.1:{port}")), s("still works")]);
    let l = ok(&p, "listen_udp", &[s("0")]);
    fails(&p, e, "udp.send_to", &[l, s("192.0.2.1:9"), s("x")]);
}

#[test]
fn reaching_takes_net_with_host_and_port() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let to = |host: &str| [s(&format!("{host}:{port}"))];
    let p = Project::with(&[], |o| o.net = these(&[&format!("127.0.0.1:{port}")]));
    p.host.declare(&[need(Effect::Net, &[&format!("127.0.0.1:{port}")])]).unwrap();
    // Every way to write the same address is the same address.
    for host in ["127.0.0.1", "127.1", "0x7f.0.0.1", "2130706433"] {
        ok(&p, "connect", &to(host));
    }
    for host in ["localhost", "0.0.0.0", "[::ffff:127.0.0.1]", "127.0.0.2", "127.0.0.1.example.com"] {
        let shown = if host.starts_with('[') { "[::ffff:7f00:1]" } else { host };
        fails(&p, &format!("R011 cannot reach {shown}:{port}: "), "connect", &to(host));
        let e = call(&p, "connect", &to(host)).unwrap_err();
        assert!(e.msg.ends_with(&format!("; the option --allow-net={shown}:{port} allows it")), "{e}");
    }
    let u = ok(&p, "udp", &[]);
    fails(&p, "R011 cannot reach localhost:9: ", "udp.send_to", &[u, s("localhost:9"), s("x")]);
    p.host.declare(&[need(Effect::Listen, &[])]).unwrap();
    fails(&p, &format!("R011 127.0.0.1:{port} is not declared"), "connect", &to("127.0.0.1"));

    let p = Project::new(&[]);
    // The port of one end of a connection: nobody listens there, and no other test can get it meanwhile.
    let busy = TcpStream::connect(("127.0.0.1", port)).unwrap();
    fails(&p, "nothing answers there", "connect", &[s(&busy.local_addr().unwrap().to_string())]);
    fails(&p, "R013", "connect", &[s("no-such-name.invalid:80")]);
    fails(&p, "has no port", "connect", &[s("localhost")]);
}

#[test]
fn listening_takes_a_word_of_its_own() {
    let p = Project::with(&[], |o| (o.listen, o.net) = (these(&["0"]), Allow::All));
    let l = ok(&p, "listen", &[s("localhost:0")]);
    // Without an address only this computer can come.
    assert!(ok(&p, "connect", &[s(&format!("127.0.0.1:{}", port_of(&p, &l)))]) != l);
    for (place, shown) in [("0.0.0.0:0", "0.0.0.0:0"), ("[::]:0", "[::]:0"), ("127.0.0.1:81", "81"), ("[::ffff:0.0.0.0]:0", "0.0.0.0:0")] {
        for name in ["listen", "listen_udp"] {
            let e = call(&p, name, &[s(place)]).unwrap_err();
            assert_eq!(
                e.to_string(),
                format!("R011 cannot listen on {shown}: the user has not allowed it; the option --allow-listen={shown} allows it")
            );
        }
    }
    let e = p.host.declare(&[need(Effect::Listen, &["0.0.0.0:0"])]).unwrap_err();
    assert!(e.msg.ends_with("; the option --allow-listen=0.0.0.0:0 allows it"), "{e}");
    assert_eq!(p.host.declare(&[need(Effect::Listen, &["*"])]).unwrap_err().code, "R011");
    p.host.declare(&[need(Effect::Net, &[])]).unwrap();
    fails(&p, "R011 0 is not declared: the program has to begin with needs listen(\"0\")", "listen", &[s("0")]);

    let p = Project::with(&[], |o| o.listen = these(&["0.0.0.0:0"]));
    ok(&p, "listen", &[s("0")]);
    // No test listens to others: that would open a port of this computer, and its firewall may ask.
    assert_eq!(p.host.spot("0.0.0.0:0").unwrap().to_string(), "0.0.0.0:0");
    for bad in ["", "localhost", "*:80", "example.com:80", "-1", "65536"] {
        fails(&p, "R013 cannot listen on", "listen", &[s(bad)]);
    }
    let p = Project::new(&[]);
    let l = ok(&p, "listen", &[s("0")]);
    fails(&p, "has this port", "listen", &[s(&port_of(&p, &l).to_string())]);
    let port = s(&port_of(&p, &l).to_string());
    ok(&p, "open.close", &[l]);
    ok(&p, "listen", &[port]);

    let dir = tempfile::tempdir().unwrap();
    let options = Options { root: dir.path().into(), listen: these(&["everywhere"]), ..Default::default() };
    assert_eq!(LocalHost::new(options).err().unwrap().code, "R011");
}

#[test]
fn a_plan_opens_nothing() {
    let p = Project::with(&[], |o| o.plan = true);
    for (name, args) in [("connect", &["127.0.0.1:1"][..]), ("listen", &["0"]), ("listen_udp", &["0"]), ("udp", &[])] {
        p.fails("R011", "only a plan", name, args);
    }
}

#[test]
fn the_end_of_the_run_closes_connections() {
    let p = Project::new(&[]);
    let (_a, mut out) = outside(&p);
    p.commit();
    assert_eq!(out.read(&mut [0]).unwrap(), 0);
}

/// What the program fills its table with
struct Other;
impl Thing for Other {}

#[test]
fn accept_waits_for_room_and_then_fails_so_that_a_program_can_go_on() {
    let p = Project::with(&[], |o| o.seconds = None);
    let l = ok(&p, "listen", &[s("0")]);
    let to = format!("127.0.0.1:{}", port_of(&p, &l));
    let mut all: Vec<Value> = (1..MAX_OPEN).map(|_| p.host.keep("Udp", Other).unwrap()).collect();
    let mut out = TcpStream::connect(&to).unwrap();
    out.write_all(b"still here\n").unwrap();
    let start = Instant::now();
    fails(&p, "R013 cannot accept a connection: 1000 things are open at once, and close() ends one", "listener.accept", one(&l));
    assert!(start.elapsed() >= Duration::from_millis(900), "a loop that tries again must not spin");
    // The same after `wait`, which takes it from the queue
    assert_eq!(ok(&p, "listener.wait", &[l.clone(), secs(50.0)]), Value::Bool(true));
    fails(&p, "R013 cannot accept a connection: 1000 things", "listener.accept", one(&l));
    // What the program does itself stays an error that ends it.
    for (name, args) in [("connect", vec![s(&to)]), ("listen", vec![s("0")]), ("listen_udp", vec![s("0")]), ("udp", vec![])] {
        fails(&p, "R009", name, &args);
    }
    let came = std::thread::scope(|scope| {
        let wait = scope.spawn(|| (0..50).find_map(|_| call(&p, "listener.accept", one(&l)).ok()));
        soon();
        ok(&p, "open.close", &[all.pop().unwrap()]);
        wait.join().unwrap().expect("there was room")
    });
    assert_eq!(ok(&p, "tcp.read_line", &[came]), Value::some(s("still here")));
}

#[test]
fn what_was_written_arrives_although_not_all_was_read() {
    let p = Project::new(&[]);
    for round in 0..20 {
        let (a, mut out) = outside(&p);
        out.write_all(&vec![b'x'; 200 << 10]).unwrap();
        ok(&p, "tcp.write", &[a.clone(), s("answer")]);
        ok(&p, "open.close", &[a]);
        if round % 2 == 0 {
            // It does not know yet that nobody listens any more.
            out.write_all(&vec![b'y'; 200 << 10]).unwrap();
        }
        std::thread::sleep(Duration::from_millis(5));
        let mut all = String::new();
        out.read_to_string(&mut all).unwrap();
        assert_eq!(all, "answer");
    }
    // The same at the end of the run
    let (a, mut out) = outside(&p);
    out.write_all(&vec![b'x'; 200 << 10]).unwrap();
    ok(&p, "tcp.write", &[a, s("answer")]);
    p.commit();
    let mut all = String::new();
    out.read_to_string(&mut all).unwrap();
    assert_eq!(all, "answer");
}

/// Sends until nobody takes it any more.
fn sends_forever(mut out: TcpStream) {
    while out.write(&[b'x'; 1000]).is_ok() {
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn nobody_outside_holds_up_the_end() {
    // Many that say nothing and do not close: they are waited for at the same time.
    let p = Project::new(&[]);
    let all: Vec<_> = (0..100).map(|_| outside(&p)).collect();
    let start = Instant::now();
    p.commit();
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
    drop(all);

    // One that never stops
    for stops in [false, true] {
        let p = Project::new(&[]);
        let (a, out) = outside(&p);
        let sends = std::thread::spawn(move || sends_forever(out));
        soon();
        ok(&p, "open.close", &[a]);
        let start = Instant::now();
        match stops {
            true => p.host.stop().unwrap(),
            false => p.host.take_back().unwrap(),
        }
        let most = if stops { 1500 } else { 20_000 };
        assert!(start.elapsed() < Duration::from_millis(most), "{:?}", start.elapsed());
        sends.join().unwrap();
    }
}

#[test]
fn a_small_piece_takes_little_memory() {
    let p = Project::new(&[]);
    let (a, mut out) = outside(&p);
    out.write_all(b"x").unwrap();
    let Value::Bytes(bytes) = ok(&p, "tcp.read", &[a, n(1 << 16)]) else { panic!() };
    assert!(bytes.len() == 1 && bytes.capacity() < 100, "{}", bytes.capacity());
}

#[test]
fn a_port_is_free_when_close_comes_back() {
    let p = Project::new(&[]);
    for name in ["listen", "listen_udp"] {
        let mut free = 0;
        for _ in 0..40 {
            let l = ok(&p, name, &[s("0")]);
            let (waits, port) = if name == "listen" { ("listener.accept", "listener.port") } else { ("udp.receive", "udp.port") };
            let place = s(&int(ok(&p, port, one(&l))).to_string());
            std::thread::scope(|scope| {
                scope.spawn(|| call(&p, waits, one(&l)).unwrap_err());
                std::thread::sleep(Duration::from_millis(20));
                ok(&p, "open.close", one(&l));
                free += call(&p, name, &[place]).is_ok() as usize;
            });
        }
        // Another test may start a program at that moment, and until it runs it has all that is open here. When `close` does not wait, it
        // is never free: whoever waits looks up only 20 times a second.
        assert!(free > 5, "{name}: {free} of 40");
    }
}

#[test]
fn a_good_packet_behind_those_of_strangers() {
    let p = Project::new(&[]);
    let (server, client) = (ok(&p, "listen_udp", &[s("0")]), ok(&p, "udp", &[]));
    ok(&p, "udp.send_to", &[client.clone(), s(&format!("127.0.0.1:{}", int(ok(&p, "udp.port", one(&server))))), s("x")]);
    let from = at(&ok(&p, "udp.receive", one(&server)), 0);
    let stranger = UdpSocket::bind("127.0.0.1:0").unwrap();
    for _ in 0..20 {
        stranger.send_to(b"evil", string(&from)).unwrap();
    }
    ok(&p, "udp.reply", &[server, from, s("good")]);
    soon();
    assert_eq!(ok(&p, "udp.wait", &[client.clone(), secs(0.0)]), Value::Bool(true));
    assert_eq!(data(at(&ok(&p, "udp.receive", one(&client)), 1)), b"good");
}

#[test]
fn a_line_has_one_exact_limit() {
    const LINE: usize = 1 << 20;
    let p = Project::new(&[]);
    for (more, end) in [(0, "\n"), (0, "\r\n"), (0, ""), (1, "\n"), (1, "\r\n"), (1, "")] {
        let (a, mut out) = outside(&p);
        std::thread::scope(|scope| {
            scope.spawn(move || drop(out.write_all(format!("{}{end}", "x".repeat(LINE + more)).as_bytes())));
            match more {
                0 => assert_eq!(ok(&p, "tcp.read_line", one(&a)), Value::some(s(&"x".repeat(LINE))), "{end:?}"),
                _ => fails(&p, "R013 the other side sent more than 1 MB", "tcp.read_line", one(&a)),
            }
            assert_eq!(ok(&p, "tcp.read_line", one(&a)), Value::None, "{more} {end:?}");
        });
    }
}

#[test]
fn a_whole_line_has_a_time() {
    let p = Project::new(&[]);
    let (a, mut out) = outside(&p);
    let wait = |time: f64| ok(&p, "tcp.wait_line", &[a.clone(), secs(time)]);
    assert_eq!(wait(0.0), Value::Bool(false));
    // Each byte would be enough for `wait`.
    let more = AtomicBool::new(true);
    std::thread::scope(|scope| {
        let (more, mut out) = (&more, &out);
        scope.spawn(move || {
            while more.load(SeqCst) {
                out.write_all(b"x").unwrap();
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        assert_eq!(wait(0.5), Value::Bool(false));
        more.store(false, SeqCst);
    });
    assert_eq!(ok(&p, "tcp.wait", &[a.clone(), secs(0.0)]), Value::Bool(true), "what came is still there");
    out.write_all(b"\nlast").unwrap();
    assert_eq!((wait(50.0), wait(0.0)), (Value::Bool(true), Value::Bool(true)));
    let line = ok(&p, "tcp.read_line", one(&a));
    assert!(matches!(&line, Value::Some(line) if string(line).starts_with("xx")), "{line:?}");
    assert_eq!(wait(0.1), Value::Bool(false), "the last line may still get an end");
    drop(out);
    assert_eq!(wait(50.0), Value::Bool(true));
    assert_eq!(ok(&p, "tcp.read_line", one(&a)), Value::some(s("last")));
    assert_eq!((wait(50.0), ok(&p, "tcp.read_line", one(&a))), (Value::Bool(true), Value::None));

    // An error is for the read.
    let (a, out) = outside(&p);
    ok(&p, "tcp.write", &[a.clone(), s("nobody reads this")]);
    out.peek(&mut [0]).unwrap();
    drop(out);
    assert_eq!(ok(&p, "tcp.wait_line", &[a.clone(), secs(50.0)]), Value::Bool(true));
    fails(&p, "R013 the other side has closed the connection", "tcp.read_line", one(&a));
    fails(&p, "R001 wait takes seconds", "tcp.wait_line", &[a.clone(), secs(-1.0)]);
    ok(&p, "open.close", one(&a));
    fails(&p, "R010 this Tcp is closed", "tcp.wait_line", &[a, secs(0.0)]);
}

#[test]
fn a_stop_is_never_an_error_that_a_program_can_catch() {
    for _ in 0..20 {
        let p = Project::with(&[], |o| o.seconds = None);
        let (a, _out) = outside(&p);
        let l = ok(&p, "listen", &[s("0")]);
        std::thread::scope(|scope| {
            let waits = [("tcp.read_line", a), ("listener.accept", l)].map(|(name, of)| {
                let p = &p;
                scope.spawn(move || call(p, name, &[of]).unwrap_err().to_string())
            });
            std::thread::sleep(Duration::from_millis(10));
            p.host.stop().unwrap();
            for wait in waits {
                assert_eq!(wait.join().unwrap(), "R009 stopped");
            }
        });
    }
}

#[cfg(target_os = "linux")]
#[test]
fn an_address_that_is_silent_does_not_hold_up_the_next() {
    let p = Project::new(&[]);
    let (nobody, _full) = silent();
    let good = TcpListener::bind("127.0.0.1:0").unwrap();
    let start = Instant::now();
    let stream = p.host.dial(vec![nobody.local_addr().unwrap(), good.local_addr().unwrap()]).unwrap().unwrap();
    assert_eq!(stream.peer_addr().unwrap(), good.local_addr().unwrap());
    assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
}

/// Lets all in who wait there, for some seconds, and says how many came.
#[cfg(target_os = "linux")]
fn lets_in(nobody: &TcpListener) -> usize {
    nobody.set_nonblocking(true).unwrap();
    let (start, mut came) = (Instant::now(), vec![]);
    while start.elapsed() < Duration::from_secs(5) {
        came.extend(nobody.accept());
        std::thread::sleep(Duration::from_millis(10));
    }
    came.len()
}

#[cfg(target_os = "linux")]
#[test]
fn the_first_address_is_not_given_up() {
    let p = Project::new(&[]);
    let (nobody, full) = silent();
    // The port of one end of a connection: nobody listens there.
    let refuses = full[0].local_addr().unwrap();
    std::thread::scope(|scope| {
        let all = vec![nobody.local_addr().unwrap(), refuses];
        let dials = scope.spawn(|| p.host.dial(all).unwrap());
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(lets_in(&nobody), full.len() + 1);
        assert_eq!(dials.join().unwrap().unwrap().peer_addr().unwrap(), nobody.local_addr().unwrap());
    });
}

/// The system asks again after a second and after three, as long as somebody still wants the connection.
#[cfg(target_os = "linux")]
#[test]
fn a_connection_that_was_only_begun_ends_with_the_run() {
    let p = Project::with(&[], |o| o.seconds = None);
    let (nobody, full) = silent();
    let to = s(&nobody.local_addr().unwrap().to_string());
    std::thread::scope(|scope| {
        let wait = scope.spawn(|| call(&p, "connect", &[to]).unwrap_err().to_string());
        soon();
        p.host.stop().unwrap();
        assert_eq!(wait.join().unwrap(), "R009 stopped");
    });
    assert_eq!(lets_in(&nobody), full.len());
}

#[cfg(target_os = "linux")]
#[test]
fn who_waits_to_write_does_not_keep_a_processor_busy() {
    let p = Project::with(&[], |o| o.seconds = None);
    let (a, _nobody_reads) = outside(&p);
    std::thread::scope(|scope| {
        let write = || {
            call(&p, "tcp.write", &[a.clone(), Value::str("x".repeat(100 << 20))]).unwrap_err();
            // SAFETY: a `rusage` may be all zeros, and the call only writes into this one.
            unsafe {
                let mut used: libc::rusage = std::mem::zeroed();
                assert_eq!(libc::getrusage(libc::RUSAGE_THREAD, &mut used), 0);
                used.ru_nvcsw
            }
        };
        let waits = [scope.spawn(write), scope.spawn(write)];
        std::thread::sleep(Duration::from_secs(3));
        p.host.stop().unwrap();
        for wait in waits {
            let slept = wait.join().unwrap();
            assert!(slept < 300, "it woke up {slept} times in 3 s");
        }
    });
}

#[test]
fn whoever_is_at_the_other_end_finds_the_files() {
    let p = Project::with(&[("a", "0")], |o| o.seconds = None);
    let (a, mut out) = outside(&p);
    for turn in 1..20 {
        let text = turn.to_string();
        std::thread::scope(|scope| {
            let sees = scope.spawn(|| {
                out.read_exact(&mut [0]).unwrap();
                p.disk("a")
            });
            p.ok("write", &["a", &text]);
            p.ok("save", &[]);
            ok(&p, "tcp.write", &[a.clone(), s("x")]);
            assert_eq!(sees.join().unwrap(), text, "after save()");
        });
    }
    // At the end of the run the files come first, and then the end of the connection.
    for (good, wants) in [(true, "new"), (false, "old")] {
        let p = Project::new(&[("a", "old")]);
        let (_a, mut out) = outside(&p);
        p.ok("write", &["a", "new"]);
        std::thread::scope(|scope| {
            let at = p.root.join("a");
            let sees = scope.spawn(move || {
                assert_eq!(out.read(&mut [0]).unwrap(), 0);
                std::fs::read_to_string(at).unwrap()
            });
            match good {
                true => drop(p.commit()),
                false => p.host.take_back().unwrap(),
            }
            assert_eq!(sees.join().unwrap(), wants);
        });
    }
}

#[test]
fn a_save_that_fails_leaves_connections_open() {
    let p = Project::with(&[("a", "0")], |o| o.seconds = None);
    let (a, mut out) = outside(&p);
    let l = ok(&p, "listen", &[s("0")]);
    p.ok("read", &["a"]);
    p.ok("write", &["a", "mine"]);
    ok(&p, "tcp.write", &[a.clone(), s("before\n")]);
    std::fs::write(p.root.join("a"), "another").unwrap();
    let start = p.host.savepoint();
    p.fails("R010", "a was changed by another program", "save", &[]);
    p.host.rollback(start).unwrap();
    assert_eq!(p.disk("a"), "another");
    out.write_all(b"still\n").unwrap();
    assert_eq!(ok(&p, "tcp.read_line", one(&a)), Value::some(s("still")));
    ok(&p, "tcp.write", &[a, s("here\n")]);
    let mut all = [0; 12];
    out.read_exact(&mut all).unwrap();
    assert_eq!(&all, b"before\nhere\n");
    let _more = TcpStream::connect(("127.0.0.1", port_of(&p, &l) as u16)).unwrap();
    ok(&p, "listener.accept", one(&l));
    p.ok("write", &["a", "again"]);
    p.ok("save", &[]);
    assert_eq!(p.disk("a"), "again");
}

/// The files are written already, and only the other side of a connection holds up the end.
#[test]
fn a_stop_ends_the_wait_at_the_end_and_the_files_stay() {
    let p = Project::with(&[], |o| o.seconds = None);
    let (_a, out) = outside(&p);
    let sends = std::thread::spawn(move || sends_forever(out));
    p.ok("write", &["a", "1"]);
    std::thread::scope(|scope| {
        let end = scope.spawn(|| p.host.commit().map(|changes| changes.len()));
        // The connection is only closed after the last step of writing.
        while !p.host.open.is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let start = Instant::now();
        p.host.interrupt();
        assert_eq!(end.join().unwrap().unwrap(), 1);
        assert!(start.elapsed() < Duration::from_millis(1500), "{:?}", start.elapsed());
    });
    assert_eq!(p.disk("a"), "1");
    sends.join().unwrap();
}
