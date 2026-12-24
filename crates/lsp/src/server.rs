//! The conversation with the editor. One thread reads, one works. Messages about mistakes wait for a short pause in the typing, so a
//! fast writer is never behind.
use crate::doc::Doc;
use crate::{complete, help, rpc, view};
use rpc::Message;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, BufReader, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use tanda_core::Span;

/// So long nothing may come before the mistakes are looked for. The first ones after opening a file come at once.
const PAUSE: Duration = Duration::from_millis(150);
/// The trees are walked with calls, and a program may be nested deep.
const STACK: usize = 256 << 20;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;
const NOT_INITIALIZED: i64 = -32002;
const REQUEST_FAILED: i64 = -32803;
const CANCELLED: i64 = -32800;

/// Serves one editor until it says `exit` or closes the input. Gives the exit code of the process: 0 when it said `shutdown` before.
/// It opens no file, starts nothing and writes only to `output`.
pub fn serve(input: impl Read + Send, output: impl Write + Send) -> io::Result<i32> {
    let (send, receive) = channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mut input = BufReader::new(input);
            loop {
                let message = rpc::read(&mut input);
                let last = match &message {
                    Ok(Some(Message::Json(m))) => m["method"] == "exit",
                    Ok(Some(Message::Broken(_))) => false,
                    Ok(None) | Err(_) => true,
                };
                if send.send(message).is_err() || last {
                    return;
                }
            }
        });
        let work = move || {
            Server { out: output, docs: HashMap::new(), begun: false, ended: false, snippets: false, lenses: false, spanish: false }
                .run(receive)
        };
        match std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, work) {
            Ok(thread) => thread.join().unwrap_or(Ok(1)),
            Err(e) => Err(e),
        }
    })
}

struct Open {
    doc: Doc,
    /// When its messages are due
    due: Option<Instant>,
}

struct Server<W> {
    out: W,
    docs: HashMap<String, Open>,
    begun: bool,
    ended: bool,
    snippets: bool,
    lenses: bool,
    /// The language of the buttons. Messages about programs are in English.
    spanish: bool,
}

type Answer = Result<Value, (i64, String)>;
type Incoming = io::Result<Option<Message>>;

fn invalid(what: &str) -> (i64, String) {
    (INVALID_PARAMS, format!("{what} is missing or wrong"))
}

impl<W: Write> Server<W> {
    fn run(mut self, receive: Receiver<Incoming>) -> io::Result<i32> {
        let mut waiting: VecDeque<Incoming> = VecDeque::new();
        loop {
            waiting.extend(receive.try_iter());
            let next = match waiting.pop_front() {
                Some(next) => next,
                None => match self.docs.values().filter_map(|d| d.due).min() {
                    None => receive.recv().unwrap_or(Ok(None)),
                    Some(due) => match receive.recv_timeout(due.saturating_duration_since(Instant::now())) {
                        Ok(next) => next,
                        Err(RecvTimeoutError::Disconnected) => Ok(None),
                        Err(RecvTimeoutError::Timeout) => {
                            self.publish()?;
                            continue;
                        }
                    },
                },
            };
            let message = match next? {
                None => return Ok(1),
                Some(Message::Broken(why)) => {
                    self.reply(Value::Null, Err((PARSE_ERROR, why)))?;
                    continue;
                }
                Some(Message::Json(m)) => m,
            };
            let id = message.get("id").filter(|id| id.is_string() || id.is_number()).cloned();
            let Some(method) = message["method"].as_str() else {
                // An answer to something we asked: we ask nothing.
                if message.get("result").is_none() && message.get("error").is_none() {
                    self.reply(id.unwrap_or(Value::Null), Err((INVALID_REQUEST, "a message without a method".into())))?;
                }
                continue;
            };
            if method == "exit" {
                return Ok(i32::from(!self.ended));
            }
            let params = &message["params"];
            let Some(id) = id else {
                // What a broken notification leaves behind is the text as it was.
                let _ = catch_unwind(AssertUnwindSafe(|| self.notice(method, params)));
                continue;
            };
            let cancelled =
                |m: &Incoming| matches!(m, Ok(Some(Message::Json(m))) if m["method"] == "$/cancelRequest" && m["params"]["id"] == id);
            waiting.extend(receive.try_iter());
            let answer = if waiting.iter().any(cancelled) {
                Err((CANCELLED, "cancelled".into()))
            } else {
                catch_unwind(AssertUnwindSafe(|| self.request(method, params)))
                    .unwrap_or_else(|_| Err((INTERNAL_ERROR, format!("error inside of tanda while answering {method}"))))
            };
            self.reply(id, answer)?;
        }
    }

    fn reply(&mut self, id: Value, answer: Answer) -> io::Result<()> {
        let message = match answer {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, text)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}}),
        };
        rpc::write(&mut self.out, &message)
    }

    fn publish(&mut self) -> io::Result<()> {
        let now = Instant::now();
        let due: HashSet<String> =
            self.docs.iter().filter(|(_, d)| d.due.is_some_and(|due| due <= now)).map(|(uri, _)| uri.clone()).collect();
        for uri in due {
            let Some(open) = self.docs.get_mut(&uri) else { continue };
            open.due = None;
            let list = catch_unwind(AssertUnwindSafe(|| open.doc.diagnostics())).unwrap_or_else(|_| json!([]));
            let mut params = json!({"uri": uri, "diagnostics": list});
            if open.doc.version.is_number() {
                params["version"] = open.doc.version.clone();
            }
            rpc::write(&mut self.out, &json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params}))?;
        }
        Ok(())
    }

    // ---- notifications ----

    fn notice(&mut self, method: &str, params: &Value) {
        let of = &params["textDocument"];
        let Some(uri) = of["uri"].as_str() else { return };
        match method {
            "textDocument/didOpen" => {
                let text = of["text"].as_str().unwrap_or("").to_string();
                self.docs.insert(uri.into(), Open { doc: Doc::new(text, of["version"].clone()), due: Some(Instant::now()) });
            }
            "textDocument/didChange" => {
                let Some(open) = self.docs.get_mut(uri) else { return };
                for change in params["contentChanges"].as_array().into_iter().flatten() {
                    let new = change["text"].as_str().unwrap_or("");
                    let text = match change.get("range").filter(|r| !r.is_null()) {
                        None => new.to_string(),
                        Some(range) => {
                            let (Some(from), Some(to)) = (offset(&open.doc, &range["start"]), offset(&open.doc, &range["end"])) else {
                                continue;
                            };
                            let (from, to) = (from.min(to), from.max(to));
                            let old = &open.doc.text;
                            [&old[..from], new, &old[to..]].concat()
                        }
                    };
                    open.doc = Doc::new(text, of["version"].clone());
                }
                open.due = Some(Instant::now() + PAUSE);
            }
            "textDocument/didClose" => {
                self.docs.remove(uri);
                let params = json!({"uri": uri, "diagnostics": []});
                let _ =
                    rpc::write(&mut self.out, &json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params}));
            }
            _ => {}
        }
    }

    // ---- requests ----

    fn request(&mut self, method: &str, params: &Value) -> Answer {
        match method {
            "initialize" => {
                self.begun = true;
                let item = &params["capabilities"]["textDocument"]["completion"]["completionItem"];
                self.snippets = item["snippetSupport"] == true;
                self.lenses = params["initializationOptions"]["lenses"] == true;
                self.spanish = params["locale"].as_str().is_some_and(|l| l.starts_with("es"));
                return Ok(self.abilities());
            }
            _ if !self.begun => return Err((NOT_INITIALIZED, "the first request has to be initialize".into())),
            _ if self.ended => return Err((INVALID_REQUEST, "the server was shut down".into())),
            "shutdown" => {
                self.ended = true;
                return Ok(Value::Null);
            }
            // Not of the protocol: a list of tests also of files that are not open
            "tanda/tests" => {
                let text = params["text"].as_str().ok_or_else(|| invalid("text"))?;
                return Ok(view::tests(&Doc::new(text.into(), Value::Null)));
            }
            _ if !method.starts_with("textDocument/") => return Err((METHOD_NOT_FOUND, format!("there is no {method}"))),
            _ => {}
        }
        let uri = params["textDocument"]["uri"].as_str().ok_or_else(|| invalid("textDocument.uri"))?;
        let Some(Open { doc, .. }) = self.docs.get(uri) else { return Err((INVALID_PARAMS, format!("{uri} is not open"))) };
        let at = || offset(doc, &params["position"]).ok_or_else(|| invalid("position"));
        Ok(match method {
            "textDocument/completion" => complete::complete(doc, at()?, params["context"]["triggerCharacter"].as_str(), self.snippets),
            "textDocument/hover" => help::hover(doc, at()?).unwrap_or(Value::Null),
            "textDocument/signatureHelp" => help::signature(doc, at()?).unwrap_or(Value::Null),
            "textDocument/definition" => doc.definition(uri, at()?),
            "textDocument/references" => doc.references(uri, at()?, params["context"]["includeDeclaration"] == true),
            "textDocument/documentHighlight" => doc.highlights(at()?),
            "textDocument/prepareRename" => doc.prepare_rename(at()?).unwrap_or(Value::Null),
            "textDocument/rename" => {
                let new = params["newName"].as_str().ok_or_else(|| invalid("newName"))?;
                let edits = doc.rename(at()?, new).map_err(|why| (REQUEST_FAILED, why))?;
                let edits: Vec<Value> =
                    edits.iter().map(|(span, new): &(Span, String)| json!({"range": doc.span(*span), "newText": new})).collect();
                json!({"changes": {uri: edits}})
            }
            "textDocument/documentSymbol" => doc.symbols(),
            "textDocument/codeAction" => {
                let range = &params["range"];
                let (from, to) = (offset(doc, &range["start"]), offset(doc, &range["end"]));
                let (Some(from), Some(to)) = (from, to) else { return Err(invalid("range")) };
                doc.actions(uri, from, to, self.spanish)
            }
            "textDocument/codeLens" if self.lenses => doc.lenses(uri, self.spanish),
            "textDocument/formatting" => view::format(doc),
            "textDocument/semanticTokens/full" => view::tokens(doc),
            "textDocument/foldingRange" => view::folds(doc),
            "textDocument/inlayHint" => {
                let range = &params["range"];
                let (from, to) = (offset(doc, &range["start"]), offset(doc, &range["end"]));
                view::hints(doc, from.unwrap_or(0), to.unwrap_or(doc.text.len()))
            }
            _ => return Err((METHOD_NOT_FOUND, format!("there is no {method}"))),
        })
    }

    fn abilities(&self) -> Value {
        let mut can = json!({
            "positionEncoding": "utf-16",
            "textDocumentSync": {"openClose": true, "change": 2},
            "completionProvider": {"triggerCharacters": [".", ":"]},
            "hoverProvider": true,
            "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
            "definitionProvider": true,
            "referencesProvider": true,
            "documentHighlightProvider": true,
            "renameProvider": {"prepareProvider": true},
            "documentSymbolProvider": true,
            "codeActionProvider": {"codeActionKinds": ["quickfix"]},
            "documentFormattingProvider": true,
            "foldingRangeProvider": true,
            "inlayHintProvider": true,
            "semanticTokensProvider": {"legend": {"tokenTypes": view::TOKENS, "tokenModifiers": view::MARKS}, "full": true},
        });
        if self.lenses {
            can["codeLensProvider"] = json!({});
        }
        json!({"capabilities": can, "serverInfo": {"name": "tanda", "version": env!("CARGO_PKG_VERSION")}})
    }
}

fn offset(doc: &Doc, position: &Value) -> Option<usize> {
    Some(doc.lines.offset(&doc.text, position["line"].as_u64()?, position["character"].as_u64()?))
}
