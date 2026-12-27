//! The protocol: JSON-RPC 2.0, one message per line. It knows nothing about the tools.
use crate::run::{Job, Jobs};
use serde_json::{json, Map, Value as Json};
use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

/// The newest first: it is the answer to a version that is not here.
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

pub struct Reply {
    pub text: String,
    pub failed: bool,
}

pub trait Tools: Sync {
    fn list(&self) -> Json;
    /// None when there is no tool with this name. Wrong arguments are a failed reply, so that the model can correct them.
    fn call(&self, name: &str, args: &Map<String, Json>, job: &Job) -> Option<Reply>;
}

struct Server<'a, T, W> {
    tools: &'a T,
    jobs: &'a Jobs,
    out: Mutex<W>,
    /// The two older versions allow several messages in a list.
    lists: AtomicBool,
}

/// Answers until the input ends, and then waits for the calls that still run.
pub fn serve<T: Tools, W: Write + Send>(mut input: impl BufRead, out: W, tools: &T, jobs: &Jobs) -> io::Result<()> {
    let server = Server { tools, jobs, out: Mutex::new(out), lists: AtomicBool::new(true) };
    std::thread::scope(|scope| {
        let mut line = vec![];
        loop {
            line.clear();
            if input.read_until(b'\n', &mut line)? == 0 {
                return Ok(());
            }
            if line.trim_ascii().is_empty() {
                continue;
            }
            let Ok(message) = serde_json::from_slice::<Json>(&line) else {
                server.send(&error(Json::Null, -32700, "this line is not JSON"));
                continue;
            };
            if method(&message) == "notifications/cancelled" {
                if let Some(job) = message["params"].get("requestId").and_then(|id| jobs.get(&id.to_string())) {
                    // It may have to wait for the run.
                    scope.spawn(move || job.stop());
                }
                continue;
            }
            let server = &server;
            match message {
                Json::Array(list) => {
                    if list.is_empty() || !server.lists.load(SeqCst) {
                        server.send(&error(Json::Null, -32600, "expected one message, an object"));
                        continue;
                    }
                    let jobs: Vec<_> = list.iter().map(|m| server.job(m)).collect();
                    scope.spawn(move || {
                        let these: Vec<Running> = jobs.clone();
                        let answers: Vec<Json> = list.iter().zip(jobs).filter_map(|(m, job)| server.answer(m, job)).collect();
                        if !answers.is_empty() && server.send(&answers.into()) {
                            these.iter().flatten().flatten().for_each(|job| job.shown());
                        }
                    });
                }
                message if method(&message) == "tools/call" => {
                    let job = server.job(&message);
                    scope.spawn(move || {
                        let this = job.clone();
                        if server.answer(&message, job).is_some_and(|answer| server.send(&answer)) {
                            this.iter().flatten().for_each(|job| job.shown());
                        }
                    });
                }
                message => {
                    if let Some(answer) = server.answer(&message, Ok(None)) {
                        server.send(&answer);
                    }
                }
            }
        }
    })
}

fn method(message: &Json) -> &str {
    message["method"].as_str().unwrap_or("")
}

fn error(id: Json, code: i64, msg: &str) -> Json {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": msg}})
}

type Running = Result<Option<Arc<Job>>, ()>;

impl<T: Tools, W: Write> Server<'_, T, W> {
    /// Gives false when nobody reads any more. Then the input ends as well.
    fn send(&self, message: &Json) -> bool {
        let mut line = message.to_string();
        line.push('\n');
        let mut out = self.out.lock().unwrap_or_else(|broken| broken.into_inner());
        out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_ok()
    }

    /// Notes a call as running, before the next message is read, which may cancel it. `Err` when its id is in use.
    fn job(&self, message: &Json) -> Running {
        match message.get("id") {
            Some(id) if method(message) == "tools/call" => self.jobs.add(&id.to_string()).map(Some).ok_or(()),
            _ => Ok(None),
        }
    }

    /// None for what gets no answer: notifications, answers to us and calls that were cancelled.
    fn answer(&self, message: &Json, job: Running) -> Option<Json> {
        let id = message.get("id").cloned();
        if let (Some(id), Ok(Some(job))) = (&id, &job) {
            let result = catch_unwind(AssertUnwindSafe(|| self.respond(message, id, job)));
            self.jobs.remove(&id.to_string());
            if job.stopped() {
                return None;
            }
            return result.unwrap_or_else(|_| Some(error(id.clone(), -32603, "error inside of tanda; the server goes on")));
        }
        match id {
            Some(id) if job.is_err() => Some(error(id, -32600, "another call with this id is still running")),
            Some(id) => self.respond(message, &id, &Job::default()),
            None => self.respond(message, &Json::Null, &Job::default()).filter(|_| method(message).is_empty()),
        }
    }

    fn respond(&self, message: &Json, id: &Json, job: &Job) -> Option<Json> {
        let answers_us = message.get("result").is_some() || message.get("error").is_some();
        if message.is_object() && message.get("method").is_none() && answers_us {
            return None;
        }
        let good_id = id.is_string() || id.is_number();
        if message["jsonrpc"] != "2.0" || !message["method"].is_string() || (message.get("id").is_some() && !good_id) {
            return Some(error(if good_id { id.clone() } else { Json::Null }, -32600, "not a JSON-RPC 2.0 request"));
        }
        if !good_id {
            return None;
        }
        let result = match method(message) {
            "initialize" => self.initialize(&message["params"]),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": self.tools.list()})),
            "tools/call" => self.call(&message["params"], job),
            other => Err((-32601, format!("unknown method {other}"))),
        };
        Some(match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, msg)) => error(id.clone(), code, &msg),
        })
    }

    fn initialize(&self, params: &Json) -> Result<Json, (i64, String)> {
        let asked = params["protocolVersion"].as_str().ok_or((-32602, "protocolVersion is missing".to_string()))?;
        let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
        self.lists.store(*version < "2025-06-18", SeqCst);
        let info = json!({"name": "tanda", "version": env!("CARGO_PKG_VERSION")});
        Ok(json!({"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": info}))
    }

    fn call(&self, params: &Json, job: &Job) -> Result<Json, (i64, String)> {
        let name = params["name"].as_str().ok_or((-32602, "the name of the tool is missing".to_string()))?;
        let none = Map::new();
        let args = match params.get("arguments") {
            None | Some(Json::Null) => &none,
            Some(Json::Object(args)) => args,
            Some(_) => return Err((-32602, "arguments has to be an object".into())),
        };
        let reply = self.tools.call(name, args, job).ok_or_else(|| (-32602, format!("unknown tool {name}")))?;
        let mut result = json!({"content": [{"type": "text", "text": reply.text}]});
        if reply.failed {
            result["isError"] = true.into();
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufReader, Read};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::Duration;

    /// `echo` gives back its argument, `panic` panics, `wait` waits until it is stopped, `fail` fails.
    struct Fake;
    impl Tools for Fake {
        fn list(&self) -> Json {
            json!([{"name": "echo"}])
        }
        fn call(&self, name: &str, args: &Map<String, Json>, job: &Job) -> Option<Reply> {
            let text = args.get("text").and_then(Json::as_str).unwrap_or("").to_string();
            match name {
                "echo" => Some(Reply { text, failed: false }),
                "fail" => Some(Reply { text, failed: true }),
                "panic" => panic!("on purpose"),
                "wait" => {
                    while !job.stopped() {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Some(Reply { text: "never seen".into(), failed: true })
                }
                _ => None,
            }
        }
    }

    /// Bytes that come and go one message at a time, like a pipe.
    struct Input(Receiver<Vec<u8>>, Vec<u8>);
    impl Read for Input {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.1.is_empty() {
                self.1 = self.0.recv().unwrap_or_default();
            }
            let n = buf.len().min(self.1.len());
            buf[..n].copy_from_slice(&self.1[..n]);
            self.1.drain(..n);
            Ok(n)
        }
    }
    struct Output(Sender<Json>);
    impl Write for Output {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            assert_eq!(buf.iter().filter(|b| **b == b'\n').count(), 1);
            assert_eq!(buf.last(), Some(&b'\n'));
            self.0.send(serde_json::from_slice(buf).unwrap()).unwrap();
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Sends the lines and collects the answers.
    fn talk(lines: &[&str]) -> Vec<Json> {
        let (sender, answers) = channel();
        serve(lines.join("\n").as_bytes(), Output(sender), &Fake, &Jobs::default()).unwrap();
        answers.iter().collect()
    }
    fn one(line: &str) -> Json {
        let mut all = talk(&[line]);
        assert_eq!(all.len(), 1, "{line}: {all:?}");
        all.remove(0)
    }
    fn call(id: i64, name: &str) -> String {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": {"text": "a\nb"}}}).to_string()
    }

    #[test]
    fn agrees_on_a_version() {
        for (asked, given) in VERSIONS.iter().map(|v| (*v, *v)).chain([("1999-01-01", "2025-11-25"), ("2030-01-01", "2025-11-25")]) {
            let line = json!({"jsonrpc": "2.0", "id": "x", "method": "initialize", "params": {"protocolVersion": asked}}).to_string();
            let answer = one(&line);
            assert_eq!(answer["id"], "x");
            assert_eq!(answer["result"]["protocolVersion"], given);
            assert_eq!(answer["result"]["serverInfo"]["name"], "tanda");
            assert!(answer["result"]["capabilities"]["tools"].is_object());
        }
        assert_eq!(one(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)["error"]["code"], -32602);
    }

    #[test]
    fn calls() {
        let answer = one(&call(1, "echo"));
        assert_eq!(answer, json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "text", "text": "a\nb"}]}}));
        assert_eq!(one(&call(1, "fail"))["result"]["isError"], true);
        assert_eq!(one(&call(1, "other"))["error"]["code"], -32602);
        assert_eq!(one(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call"}"#)["error"]["code"], -32602);
        assert_eq!(
            one(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"echo","arguments":[1]}}"#)["error"]["code"],
            -32602
        );
        assert_eq!(one(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)["result"]["tools"][0]["name"], "echo");
        assert_eq!(one(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)["result"], json!({}));
    }

    #[test]
    fn bad_input() {
        for (line, code) in [
            ("{", -32700),
            ("[]", -32600),
            ("1", -32600),
            ("null", -32600),
            (r#"{"id":1,"method":"ping"}"#, -32600),
            (r#"{"jsonrpc":"2.0","id":1}"#, -32600),
            (r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#, -32600),
            (r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#, -32600),
            (r#"{"jsonrpc":"2.0","id":1,"method":3}"#, -32600),
            (r#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#, -32601),
        ] {
            assert_eq!(one(line)["error"]["code"], code, "{line}");
        }
        let (sender, answers) = channel();
        serve(&b"\xff\xfe\n\r\n"[..], Output(sender), &Fake, &Jobs::default()).unwrap();
        assert_eq!(answers.iter().map(|a| a["error"]["code"].clone()).collect::<Vec<_>>(), [-32700]);
    }

    #[test]
    fn notifications_and_answers_get_nothing() {
        let quiet = [
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"echo"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#,
            r#"{"jsonrpc":"2.0","id":5,"result":{}}"#,
        ];
        assert_eq!(talk(&quiet), [] as [Json; 0]);
    }

    #[test]
    fn a_panic_is_an_error_and_the_server_goes_on() {
        let answers = talk(&[&call(1, "panic"), &call(2, "echo")]);
        let by_id = |id: i64| answers.iter().find(|a| a["id"] == id).unwrap();
        assert_eq!(by_id(1)["error"]["code"], -32603);
        assert_eq!(by_id(2)["result"]["content"][0]["text"], "a\nb");
    }

    #[test]
    fn a_long_call_blocks_nobody_and_can_be_cancelled() {
        let (send, input) = channel::<Vec<u8>>();
        let (sender, answers) = channel();
        let server = std::thread::spawn(move || serve(BufReader::new(Input(input, vec![])), Output(sender), &Fake, &Jobs::default()));
        let line = |text: &str| send.send(format!("{text}\n").into_bytes()).unwrap();
        let next = || answers.recv_timeout(Duration::from_secs(10)).unwrap();
        line(&call(1, "wait"));
        line(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#);
        assert_eq!(next()["id"], 2);
        line(&call(3, "echo"));
        assert_eq!(next()["id"], 3);
        line(&call(1, "echo"));
        assert_eq!(next()["error"]["message"], "another call with this id is still running");
        line(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#);
        drop(send);
        server.join().unwrap().unwrap();
        assert!(answers.recv().is_err(), "a cancelled call gets no answer");
    }

    #[test]
    fn lists_of_messages_only_in_the_old_versions() {
        let start =
            |version: &str| json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": version}}).to_string();
        let list = format!(r#"[{},{{"jsonrpc":"2.0","method":"x"}},{},7]"#, call(1, "echo"), r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#);
        let answers = talk(&[&start("2025-03-26"), &list]);
        assert_eq!(answers[1].as_array().unwrap().len(), 3);
        assert_eq!(answers[1][0]["id"], 1);
        assert_eq!(answers[1][1]["id"], 2);
        assert_eq!(answers[1][2]["error"]["code"], -32600);
        assert_eq!(talk(&[&start("2025-11-25"), &list])[1]["error"]["code"], -32600);
        let quiet = r#"[{"jsonrpc":"2.0","method":"x"}]"#;
        assert_eq!(talk(&[quiet]), [] as [Json; 0]);
    }
}
