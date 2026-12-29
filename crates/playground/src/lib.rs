//! Tanda in a browser: a request in JSON goes in, an answer in JSON comes out, and the files of the project are part of both.
//!
//! `answer` is all of it. `outside` is the door for WebAssembly: plain functions that take and give addresses, called by
//! `site/src/playground/engine.mjs`. There are no threads, no disk and no network, and `files.rs` says so to the program.
//!
//! What a reader sees is written by the same code as in the command, and texts are changed by the same code as on the disk: those
//! modules are files of `crates/cli` and `crates/host` that depend on nothing else there.
mod files;
#[allow(dead_code)]
#[path = "../../cli/src/fix.rs"]
mod fix;
#[allow(dead_code)]
#[path = "../../cli/src/output.rs"]
mod output;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
mod outside;
#[path = "../../host/src/patch.rs"]
mod patch;
#[allow(dead_code)]
#[path = "../../cli/src/report.rs"]
mod report;
#[allow(dead_code)]
#[path = "../../host/src/text.rs"]
mod text;

/// The name that `output.rs` knows.
mod run {
    pub use crate::report::*;
}

use base64::prelude::{Engine, BASE64_STANDARD};
use files::{Files, Given, Memory, Used};
use output::{Cut, Shown};
use report::{Failure, Problem, Report, Stays, Tested};
use serde_json::{json, Value as Json};
use std::sync::Arc;
use tanda_core::{hir, Diag, Error, Host, Sources, Span};
use tanda_vm::Limits;

/// Enough for a page, and little enough that a phone has it.
const ITEMS: usize = 5_000_000;
const BYTES: usize = 64 << 20;
const SECONDS: u64 = 10;

/// Answers one request. It never fails: what is wrong with the request is in the answer.
///
/// ```json
/// {"do": "run", "source": "...", "files": [{"path": "a.csv", "text": "..."}, {"path": "b.png", "base64": "..."}]}
/// ```
///
/// `do` is `check`, `fix`, `run`, `plan` or `test`. `seconds` and `steps` are limits. With `cut`, long output is shortened as in the command.
/// `args` is a list of texts and `stdin` a text: what the program gets from `args()` and `stdin()`.
///
/// Every answer has `ok`, `out` and `error`, the two texts that the command writes, and `problems` with their places in units of UTF-16,
/// as JavaScript counts. A mistake in a file that the program uses has its name in `file`, and `from` and `to` are those of the `use`. Then `steps`, `said`, which is `out` without the changes, `changes` with their diffs, `files` with all files after a run that changed or saved some, `tests`,
/// `source` after `fix`, `refused` with the kinds of things that a browser does not allow, and `dropped`, the lines that were too many.
pub fn answer(request: &str) -> String {
    let request: Json = match serde_json::from_str(request) {
        Ok(request) => request,
        Err(e) => return wrong(&format!("the request is not JSON: {e}")),
    };
    let Some(source) = request["source"].as_str() else { return wrong("the request has no source") };
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let files = match read_files(&request["files"]) {
        Ok(files) => files,
        Err(msg) => return wrong(&msg),
    };
    let limits = Limits {
        // As in the command, 0 is no limit: the page ends a worker that does not answer.
        seconds: Some(request["seconds"].as_u64().unwrap_or(SECONDS)).filter(|seconds| *seconds > 0),
        steps: request["steps"].as_u64().unwrap_or(u64::MAX),
        items: ITEMS,
        bytes: BYTES,
        ..Limits::default()
    };
    let given = Given {
        args: request["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)).collect(),
        stdin: request["stdin"].as_str().map(String::from),
        seconds: limits.seconds,
    };
    let cut = if request["cut"] == true { Cut::Command } else { Cut::No };
    let mut sources = Sources::new(source);
    let out = match request["do"].as_str() {
        Some("check") => match check(&mut sources, &files) {
            Ok(_) => json!({"ok": true, "out": "ok", "error": "", "problems": []}),
            Err(diags) => refused(diags, &sources),
        },
        Some("fix") => {
            // Only the program itself is changed.
            let own = |text: &str| {
                let mut sources = Sources::new(text.to_string());
                let mut diags = check(&mut sources, &files).err().unwrap_or_default();
                diags.retain(|d| d.fix.as_ref().is_some_and(|fix| sources.other(fix.span).is_none()));
                diags
            };
            let fixed = fix::repair(source, own);
            json!({"ok": true, "out": "", "error": "", "problems": [], "source": fixed})
        }
        Some("run") => run(sources, files, given, &limits, false, cut),
        Some("plan") => run(sources, files, given, &limits, true, cut),
        Some("test") => test(sources, files, &limits),
        other => return wrong(&format!("there is nothing to do with the name {}", other.unwrap_or("(none)"))),
    };
    out.to_string()
}

fn wrong(msg: &str) -> String {
    json!({"ok": false, "out": "", "error": msg, "problems": []}).to_string()
}

fn check(sources: &mut Sources, files: &Files) -> Result<hir::Program, Vec<Diag>> {
    let tree = tanda_syntax::load(sources, &mut Used(files))?;
    tanda_check::check_all(&tree, sources)
}

fn run(mut sources: Sources, files: Files, given: Given, limits: &Limits, plan: bool, cut: Cut) -> Json {
    let program = match check(&mut sources, &files) {
        Ok(program) => program,
        Err(diags) => return refused(diags, &sources),
    };
    let host = Memory::new(files, given);
    let mut steps = 0;
    let end = host.declare(&program.needs).and_then(|()| {
        let (value, used) = tanda_vm::run_counted(&program, &host, limits);
        steps = used;
        Ok((Shown::new(&value?), host.commit()?))
    });
    let problems: Vec<Json> = end.as_ref().err().map(|e| mark_error(e, &sources)).into_iter().collect();
    let end = end.map_err(|e| Failure::from(Problem::error(e, &sources)));
    let kept = end.is_err() && host.give_up();
    let saved = if kept { host.commit().unwrap_or_default() } else { vec![] };
    let report = Report { printed: host.printed(), live: false, stays: Stays { ran: vec![], saved }, trace: None, end };
    let (out, error) = output::text(&report, plan, cut);
    let mut answer = json!({"ok": report.end.is_ok(), "out": out, "error": error, "problems": problems, "steps": steps});
    if let Ok((_, changes)) = &report.end {
        answer["changes"] = changes.iter().map(|c| output::change_json(c, true)).collect();
        if !plan && !changes.is_empty() {
            answer["files"] = write_files(&host.files());
        }
        let (all, _) = output::text(&report, false, Cut::No);
        let list: Vec<String> = changes.iter().map(output::change).collect();
        let said = all.strip_suffix(&list.join("\n")).unwrap_or(&all);
        answer["said"] = said.strip_suffix('\n').filter(|_| !list.is_empty()).unwrap_or(said).into();
    }
    if kept {
        answer["files"] = write_files(&host.files());
    }
    notes(&mut answer, &host);
    answer
}

/// Each test starts with the files as they are, and what it changes is thrown away.
fn test(mut sources: Sources, files: Files, limits: &Limits) -> Json {
    let program = match check(&mut sources, &files) {
        Ok(program) => program,
        Err(diags) => return refused(diags, &sources),
    };
    let (mut all, mut problems, mut steps) = (vec![], vec![], 0);
    let mut answer = json!({});
    for (index, (name, _)) in program.tests.iter().enumerate() {
        let host = Memory::new(files.clone(), Given { seconds: limits.seconds, ..Given::default() });
        let end = host.declare(&program.needs).and_then(|()| {
            let (end, used) = tanda_vm::run_test_counted(&program, index, &host, limits);
            steps += used;
            end
        });
        problems.extend(end.as_ref().err().map(|e| mark_error(e, &sources)));
        notes(&mut answer, &host);
        all.push(Tested {
            file: None,
            name: name.clone(),
            printed: host.printed(),
            problem: end.err().map(|e| Problem::error(e, &sources)),
        });
    }
    answer["ok"] = all.iter().all(|t| t.problem.is_none()).into();
    answer["out"] = output::tested(&all, 0).into();
    answer["error"] = "".into();
    answer["problems"] = problems.into();
    answer["steps"] = steps.into();
    answer["tests"] = output::tested_json(&all, &[])["tests"].take();
    answer
}

/// What the page explains in the language of its reader.
fn notes(answer: &mut Json, host: &Memory) {
    let (refused, dropped) = host.notes();
    if !refused.is_empty() {
        answer["refused"] = refused.into();
    }
    if dropped > 0 {
        answer["dropped"] = dropped.into();
    }
}

fn refused(diags: Vec<Diag>, sources: &Sources) -> Json {
    let place = Places(sources.main());
    let problems: Vec<Json> = diags
        .iter()
        .map(|d| {
            let mut out = mark(d.code, &d.msg, Some(d.span), sources);
            // The page only repairs the program itself.
            if let Some(fix) = d.fix.as_ref().filter(|fix| sources.other(fix.span).is_none()) {
                let (from, to) = place.of(fix.span);
                out["fix"] = json!({"from": from, "to": to, "text": fix.text});
            }
            out
        })
        .collect();
    let failure = Failure::Refused(diags.into_iter().map(|d| Problem::diag(d, sources)).collect());
    json!({"ok": false, "out": "", "error": output::failed(&failure), "problems": problems})
}

fn mark_error(error: &Error, sources: &Sources) -> Json {
    mark(error.code, &error.msg, error.span, sources)
}

fn mark(code: &str, msg: &str, span: Option<Span>, sources: &Sources) -> Json {
    let mut out = json!({"code": code, "msg": msg});
    if let Some(span) = span {
        let (line, column) = sources.place(span);
        let (from, to) = Places(sources.main()).of(sources.entry(span));
        out["line"] = line.into();
        out["column"] = column.into();
        out["from"] = from.into();
        out["to"] = to.into();
        if let Some(file) = sources.other(span) {
            out["file"] = file.into();
        }
    }
    out
}

struct Places<'a>(&'a str);

impl Places<'_> {
    fn at(&self, byte: u32) -> usize {
        let mut at = (byte as usize).min(self.0.len());
        while !self.0.is_char_boundary(at) {
            at -= 1;
        }
        self.0[..at].encode_utf16().count()
    }
    fn of(&self, span: Span) -> (usize, usize) {
        let from = self.at(span.start);
        (from, self.at(span.end).max(from))
    }
}

fn read_files(list: &Json) -> Result<Files, String> {
    let mut out = Files::new();
    for file in list.as_array().into_iter().flatten() {
        let path = file["path"].as_str().unwrap_or("");
        let name = files::plain(path).ok_or_else(|| format!("{path:?} is not a path inside of the project"))?;
        let bytes = match (file["text"].as_str(), file["base64"].as_str()) {
            (Some(text), _) => text.as_bytes().to_vec(),
            (_, Some(data)) => BASE64_STANDARD.decode(data).map_err(|e| format!("{path}: {e}"))?,
            _ => return Err(format!("the file {path} has no text")),
        };
        out.insert(name, Arc::new(bytes));
    }
    match files::clash(&out) {
        Some(path) => Err(format!("{path} is a file and a folder")),
        None => Ok(out),
    }
}

fn write_files(files: &Files) -> Json {
    let file = |(path, bytes): (&String, &Arc<Vec<u8>>)| match std::str::from_utf8(bytes) {
        Ok(text) => json!({"path": path, "text": text}),
        Err(_) => json!({"path": path, "base64": BASE64_STANDARD.encode(&**bytes)}),
    };
    files.iter().map(file).collect()
}
