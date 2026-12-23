use serde_json::{json, Value};
use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Read, Write};
use std::thread::JoinHandle;

pub const URI: &str = "file:///a.tanda";
/// Where the cursor is in the programs of the tests
pub const CURSOR: char = '¦';

pub struct Client {
    pub to: Option<PipeWriter>,
    from: BufReader<PipeReader>,
    server: Option<JoinHandle<std::io::Result<i32>>>,
    next: i64,
    version: i64,
    /// Notifications that came while waiting for an answer
    pub notices: Vec<Value>,
}

impl Client {
    /// Connected, and nothing was said yet
    pub fn silent() -> Client {
        let (theirs, to) = std::io::pipe().unwrap();
        let (from, out) = std::io::pipe().unwrap();
        let server = std::thread::spawn(move || tanda_lsp::serve(theirs, out));
        Client { to: Some(to), from: BufReader::new(from), server: Some(server), next: 0, version: 0, notices: vec![] }
    }

    pub fn new() -> Client {
        let mut c = Client::silent();
        let item = json!({"snippetSupport": true});
        let can = json!({"textDocument": {"completion": {"completionItem": item}}});
        c.ask("initialize", json!({"processId": null, "rootUri": null, "capabilities": can, "initializationOptions": {"lenses": true}}));
        c.tell("initialized", json!({}));
        c
    }

    pub fn raw(&mut self, text: &str) {
        let to = self.to.as_mut().unwrap();
        write!(to, "Content-Length: {}\r\n\r\n{text}", text.len()).unwrap();
        to.flush().unwrap();
    }

    pub fn tell(&mut self, method: &str, params: Value) {
        self.raw(&json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string());
    }

    pub fn receive(&mut self) -> Value {
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert!(self.from.read_line(&mut line).unwrap() > 0, "the server went away");
            match line.trim_end().strip_prefix("Content-Length: ") {
                Some(n) => length = n.parse().unwrap(),
                None => break,
            }
        }
        let mut bytes = vec![0; length];
        self.from.read_exact(&mut bytes).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    /// The whole answer, with `result` or `error`
    pub fn answer(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.raw(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string());
        loop {
            let message = self.receive();
            if message["id"] == id {
                return message;
            }
            self.notices.push(message);
        }
    }

    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        let answer = self.answer(method, params);
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    pub fn open(&mut self, text: &str) {
        self.version += 1;
        self.tell(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": URI, "languageId": "tanda", "version": self.version, "text": text}}),
        );
    }

    pub fn change(&mut self, changes: Value) {
        self.version += 1;
        self.tell("textDocument/didChange", json!({"textDocument": {"uri": URI, "version": self.version}, "contentChanges": changes}));
    }

    /// The messages for the newest version
    pub fn messages(&mut self) -> Vec<Value> {
        loop {
            let at = self.notices.iter().position(|n| n["params"]["version"] == self.version);
            let message = match at {
                Some(i) => self.notices.remove(i),
                None => {
                    let m = self.receive();
                    self.notices.push(m);
                    continue;
                }
            };
            assert_eq!(message["method"], "textDocument/publishDiagnostics");
            return message["params"]["diagnostics"].as_array().unwrap().clone();
        }
    }

    /// Opens a program with a cursor in it, and asks about that place.
    pub fn at(&mut self, method: &str, program: &str) -> Value {
        let (text, position) = cursor(program);
        self.open(&text);
        self.ask(method, json!({"textDocument": {"uri": URI}, "position": position}))
    }

    /// Closes the input and gives the exit code.
    pub fn end(mut self) -> i32 {
        self.to = None;
        self.server.take().unwrap().join().unwrap().unwrap()
    }
}

/// The program without its cursor, and where that was
pub fn cursor(program: &str) -> (String, Value) {
    let at = program.find(CURSOR).expect("a cursor");
    let before = &program[..at];
    let column: usize = before.rsplit('\n').next().unwrap().encode_utf16().count();
    let text = [before, &program[at + CURSOR.len_utf8()..]].concat();
    (text, json!({"line": before.matches('\n').count(), "character": column}))
}

/// Applies text edits, from the last to the first.
pub fn edited(text: &str, edits: &[Value]) -> String {
    let offset = |p: &Value| {
        let mut lines = text.split_inclusive('\n');
        let start: usize = lines.by_ref().take(p["line"].as_u64().unwrap() as usize).map(str::len).sum();
        let mut left = p["character"].as_u64().unwrap() as usize;
        let mut at = start;
        for c in text[start..].chars() {
            if left == 0 {
                break;
            }
            left -= c.len_utf16();
            at += c.len_utf8();
        }
        at
    };
    let mut all: Vec<(usize, usize, &str)> =
        edits.iter().map(|e| (offset(&e["range"]["start"]), offset(&e["range"]["end"]), e["newText"].as_str().unwrap())).collect();
    all.sort();
    let mut out = text.to_string();
    for (from, to, new) in all.into_iter().rev() {
        out.replace_range(from..to, new);
    }
    out
}
