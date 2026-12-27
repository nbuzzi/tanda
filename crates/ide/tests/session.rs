//! The rules that hold for every engine, tried with one that is made for it.
use serde_json::{json, Value as Json};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tanda_ide::{protocol, serve, Basic, Call, Engine, Fault, Session};

#[derive(Default, Clone)]
struct Marks {
    folder: Arc<AtomicBool>,
    trust: Arc<AtomicBool>,
    ran: Arc<AtomicUsize>,
    ended: Arc<AtomicUsize>,
}

impl Engine for Marks {
    fn methods(&self) -> Vec<&'static str> {
        protocol::methods().filter(|m| *m != "search.run").collect()
    }
    fn folder_open(&self) -> bool {
        self.folder.load(SeqCst)
    }
    fn trusted(&self) -> bool {
        self.trust.load(SeqCst)
    }
    fn call(&self, method: &str, input: &Json, call: &Call) -> Result<Json, Fault> {
        self.ran.fetch_add(1, SeqCst);
        match method {
            // Until somebody cancels it
            "program.run" => {
                call.events.send("program.printed", json!({"tag": input["tag"], "lines": ["one"]}));
                while !call.cancelled() {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(Fault::new("E_CANCELLED", "stopped"))
            }
            "files.read" => panic!("on purpose"),
            "files.list" => Ok("x".repeat(protocol::limit("lineBytes")).into()),
            _ => Ok(json!({"method": method})),
        }
    }
    fn end(&self) {
        self.ended.fetch_add(1, SeqCst);
    }
}

struct Window {
    session: Session<Marks>,
    lines: Receiver<Json>,
}

impl Window {
    fn new(marks: &Marks) -> Window {
        let (send, lines) = channel();
        let marks = marks.clone();
        let out = move |line: String| {
            assert!(!line.contains('\n'));
            let _ = send.send(serde_json::from_str(&line).unwrap());
        };
        Window { session: Session::new(|_| marks, out), lines }
    }
    fn greeted(marks: &Marks) -> Window {
        let window = Window::new(marks);
        assert_eq!(window.ask(json!({"id": 0, "method": "hello", "params": {"protocols": [1]}}))["result"]["protocol"], 1);
        window
    }
    fn say(&self, message: Json) -> bool {
        self.session.take(message.to_string().as_bytes())
    }
    fn next(&self) -> Json {
        self.lines.recv_timeout(Duration::from_secs(20)).unwrap()
    }
    fn ask(&self, message: Json) -> Json {
        self.say(message);
        self.next()
    }
}

#[test]
fn hello_comes_first_and_once() {
    let marks = Marks::default();
    let window = Window::new(&marks);
    assert_eq!(window.ask(json!({"id": 1, "method": "settings.get"}))["error"]["code"], "E_INPUT");
    let hello = window.ask(json!({"id": 2, "method": "hello", "params": {"protocols": [7, 1], "more": true}}));
    assert_eq!((&hello["id"], &hello["result"]["limits"]["pendingCalls"]), (&json!(2), &json!(64)));
    assert_eq!(window.ask(json!({"id": 3, "method": "hello", "params": {"protocols": [1]}}))["error"]["code"], "E_INPUT");
    assert_eq!(window.ask(json!({"id": 4, "method": "settings.get"}))["result"]["method"], "settings.get");

    let other = Window::new(&marks);
    assert!(!other.say(json!({"id": 1, "method": "hello", "params": {"protocols": [2]}})));
    assert_eq!(
        other.next()["error"],
        json!({"code": "E_PROTOCOL", "message": "this engine speaks version 1 of the protocol", "data": {"protocols": [1]}})
    );
}

#[test]
fn nothing_that_needs_trust_reaches_the_engine_without_it() {
    let marks = Marks::default();
    let window = Window::greeted(&marks);
    let code = |method: &str| window.ask(json!({"id": 1, "method": method}))["error"]["code"].clone();
    assert_eq!(code("rm"), "E_METHOD");
    assert_eq!(code("search.run"), "E_NOT_BUILT");
    assert_eq!(code("program.run"), "E_NO_FOLDER");
    marks.folder.store(true, SeqCst);
    for method in protocol::methods().filter(|m| protocol::method(m).unwrap().trust) {
        assert_eq!(code(method), "E_TRUST", "{method}");
    }
    assert_eq!(marks.ran.load(SeqCst), 0);
    for method in ["program.plan", "program.run", "program.test", "program.undo", "terminal.open", "terminal.write"] {
        assert!(protocol::method(method).unwrap().trust, "{method}");
    }
}

#[test]
fn a_call_has_one_answer_also_when_it_is_cancelled() {
    let marks = Marks::default();
    marks.folder.store(true, SeqCst);
    marks.trust.store(true, SeqCst);
    let window = Window::greeted(&marks);
    assert_eq!(window.ask(json!({"id": 5, "method": "program.run", "params": {"tag": "r"}}))["data"]["tag"], "r");
    // Others are answered meanwhile, and the id is taken.
    assert_eq!(window.ask(json!({"id": 6, "method": "settings.get"}))["id"], 6);
    assert_eq!(window.ask(json!({"id": 5, "method": "settings.get"}))["error"]["code"], "E_INPUT");
    window.say(json!({"method": "cancel", "params": {"id": 99}}));
    assert_eq!(
        window.ask(json!({"method": "cancel", "params": {"id": 5}})),
        json!({"id": 5, "error": {"code": "E_CANCELLED", "message": "stopped"}})
    );
    assert!(window.lines.recv_timeout(Duration::from_millis(50)).is_err());
}

#[test]
fn broken_messages_get_an_answer_and_the_next_one_works() {
    let marks = Marks::default();
    marks.folder.store(true, SeqCst);
    let window = Window::greeted(&marks);
    for bad in [
        "{",
        "[]",
        "3",
        r#"{"id":1}"#,
        r#"{"id":-1,"method":"settings.get"}"#,
        r#"{"id":"a","method":"settings.get"}"#,
        r#"{"id":1,"method":"settings.get","params":[]}"#,
    ] {
        assert!(window.session.take(bad.as_bytes()));
        assert_eq!(window.next()["error"]["code"], "E_INPUT", "{bad}");
    }
    assert_eq!(window.ask(json!({"id": 1, "method": "files.read"}))["error"]["code"], "E_INTERNAL");
    assert_eq!(window.ask(json!({"id": 2, "method": "files.list"}))["error"]["code"], "E_TOO_LARGE");
    assert_eq!(window.ask(json!({"id": 3, "method": "settings.get"}))["id"], 3);
}

#[test]
fn too_many_calls_are_refused_and_the_end_stops_all() {
    let marks = Marks::default();
    marks.folder.store(true, SeqCst);
    marks.trust.store(true, SeqCst);
    let window = Window::greeted(&marks);
    for id in 0..64 {
        assert_eq!(window.ask(json!({"id": id, "method": "program.run"}))["event"], "program.printed");
    }
    assert_eq!(window.ask(json!({"id": 64, "method": "program.run"}))["error"]["code"], "E_BUSY");
    assert!(!window.say(json!({"id": 70, "method": "shutdown"})));
    let answers: Vec<Json> = window.lines.try_iter().collect();
    assert_eq!(answers.len(), 65);
    assert!(answers[..64].iter().all(|a| a["error"]["code"] == "E_CANCELLED"));
    assert_eq!(answers[64], json!({"id": 70, "result": {}}));
    assert_eq!(marks.ended.load(SeqCst), 1);
}

/// A pipe as the system gives it: it ends when the other side is gone.
struct Pipe(Receiver<Vec<u8>>);
impl Read for Pipe {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let Ok(bytes) = self.0.recv() else { return Ok(0) };
        to[..bytes.len()].copy_from_slice(&bytes);
        Ok(bytes.len())
    }
}
struct Reader(Sender<Vec<u8>>);
impl Write for Reader {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.send(bytes.to_vec()).map(|()| bytes.len()).map_err(|_| io::ErrorKind::BrokenPipe.into())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn it_ends_with_the_window_that_started_it() {
    for output_breaks in [false, true] {
        let marks = Marks::default();
        marks.folder.store(true, SeqCst);
        marks.trust.store(true, SeqCst);
        let ((send, input), (output, lines)) = (channel(), channel());
        let ours = marks.clone();
        let server = std::thread::spawn(move || serve(Pipe(input), Reader(output), |_| ours, || {}));
        send.send(b"{\"id\":0,\"method\":\"hello\",\"params\":{\"protocols\":[1]}}\n\n".to_vec()).unwrap();
        send.send(b"{\"id\":1,\"method\":\"program.run\"}\n".to_vec()).unwrap();
        for _ in 0..2 {
            lines.recv_timeout(Duration::from_secs(20)).unwrap();
        }
        let begin = Instant::now();
        // One of the two is enough. With a broken output it is noticed at the next message.
        let _keep = if output_breaks {
            drop(lines);
            send.send(b"{\"id\":2,\"method\":\"settings.get\"}\n".to_vec()).unwrap();
            Some(send)
        } else {
            drop(send);
            None
        };
        server.join().unwrap();
        assert!(begin.elapsed() < Duration::from_secs(5));
        assert_eq!(marks.ended.load(SeqCst), 1);
    }
}

#[test]
fn the_table_the_texts_and_this_version_agree() {
    let (send, lines) = channel();
    let session = Session::new(|_| Basic, move |line| send.send(serde_json::from_str::<Json>(&line).unwrap()).unwrap());
    let ask = |message: Json| {
        session.take(message.to_string().as_bytes());
        lines.recv_timeout(Duration::from_secs(20)).unwrap()
    };
    assert_eq!(ask(json!({"id": 1, "method": "hello", "params": {"protocols": [1]}}))["result"]["methods"], json!(["texts.get"]));
    for language in ["en", "es"] {
        let texts = ask(json!({"id": 2, "method": "texts.get", "params": {"language": language}}))["result"]["texts"].clone();
        for code in protocol::errors() {
            assert!(texts[format!("error.{code}")].is_string(), "{language} {code}");
        }
        assert_eq!(texts.as_object().unwrap().len(), protocol::errors().count());
    }
    assert_eq!(ask(json!({"id": 3, "method": "texts.get", "params": {"language": "fr"}}))["error"]["code"], "E_INPUT");
    assert_eq!(ask(json!({"id": 4, "method": "program.run"}))["error"]["code"], "E_NOT_BUILT");
}
