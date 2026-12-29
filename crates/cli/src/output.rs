//! What a reader sees who pays for every word: SPEC, section 6.
use crate::run::{Failure, Problem, Report, Stays, Tested, Trace};
use serde_json::{json, Value as Json};
use tanda_core::{Change, Error, Value};

const LINES: usize = 200;
const BYTES: usize = 16 * 1024;
const ERRORS: usize = 10;
/// So many names stand on one line of a trace.
const NAMES: usize = 50;

/// How much is shown, and what the last line says about seeing more.
#[derive(Clone, Copy)]
pub enum Cut {
    No,
    /// With `--all` as a way out
    Command,
    /// Only the program itself can ask for another part
    Tool,
}

// ---- Values

fn simple(value: &Value) -> bool {
    matches!(value, Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_))
}

/// The result of a program, and what stands for it when nothing else is shown: `ok` must not hide that something was not found.
#[derive(Debug, PartialEq)]
pub struct Shown {
    text: String,
    alone: &'static str,
}

impl Shown {
    pub fn new(value: &Value) -> Shown {
        let alone = match value {
            Value::None => "None",
            Value::Str(_) => "\"\"",
            _ => "ok",
        };
        Shown { text: show(value), alone }
    }
}

/// A value as the result of a program, and "" when there is nothing to show.
fn show(value: &Value) -> String {
    match value {
        Value::Unit | Value::None => String::new(),
        Value::Some(inner) => show(inner),
        Value::List(items) if !items.is_empty() && items.iter().all(simple) => lines(items.iter().map(|item| row(&tanda_std::text(item)))),
        Value::List(items) if matches!(items.first(), Some(Value::Record(_))) => table(items),
        Value::Map(map) if !map.is_empty() && map.iter().all(|(key, value)| simple(&key.0) && simple(value)) => {
            lines(map.iter().map(|(key, value)| format!("{}\t{}", cell(&key.0), cell(value))))
        }
        // Text as it is, and compact JSON for what has parts.
        value => tanda_std::text(value),
    }
}

/// For `--json`: a value that has nothing to show is null.
pub fn data(value: &Value) -> Result<Json, Error> {
    tanda_std::to_json(value)
}

fn lines(all: impl Iterator<Item = String>) -> String {
    all.collect::<Vec<_>>().join("\n")
}

fn table(items: &[Value]) -> String {
    let records = || items.iter().filter_map(|item| if let Value::Record(r) = item { Some(r) } else { None });
    let head = records().next().map(|r| r.names.join("\t"));
    let rows = records().map(|r| r.fields.iter().map(cell).collect::<Vec<_>>().join("\t"));
    lines(head.into_iter().chain(rows))
}

fn cell(value: &Value) -> String {
    match value {
        Value::Unit | Value::None => String::new(),
        value => row(&tanda_std::text(value)).replace('\t', "\\t"),
    }
}

/// Keeps a text on one line.
fn row(text: &str) -> String {
    if !text.contains(['\n', '\r']) {
        return text.to_string();
    }
    text.replace('\n', "\\n").replace('\r', "\\r")
}

// ---- Cutting

fn plural(count: usize, what: &str) -> String {
    format!("{count} more {what}{}", if count == 1 { "" } else { "s" })
}

/// Cuts at 200 lines or 16 KB, whichever comes first, and says how much is left.
fn cut(text: String, hint: &str) -> String {
    let body = text.strip_suffix('\n').unwrap_or(&text);
    // One more than it has line ends, counted in pieces whose count fits into a byte: the processor does many bytes of those at a time.
    let ends = |part: &[u8]| part.iter().fold(0u8, |n, c| n + u8::from(*c == b'\n')) as usize;
    let total = body.as_bytes().chunks(255).map(ends).sum::<usize>() + 1;
    if total <= LINES && body.len() <= BYTES {
        return text;
    }
    let (mut end, mut taken, mut inside) = (0, 0, 0);
    for line in body.split('\n').take(LINES) {
        if end + line.len() > BYTES {
            // A long line is worth showing in part. A short one goes to the rest.
            if line.len() > 1000 && end + 4 < BYTES {
                let mut at = BYTES;
                while !body.is_char_boundary(at) {
                    at -= 1;
                }
                inside = line[at - end..].chars().count();
                end = at;
                taken += 1;
            }
            break;
        }
        end += line.len() + 1;
        taken += 1;
    }
    let mut left = vec![];
    if inside > 0 {
        left.push(format!("{} of this line", plural(inside, "character")));
    }
    if total > taken {
        left.push(plural(total - taken, "line"));
    }
    format!("{}\n... {}{hint}", body[..end.min(body.len())].trim_end_matches('\n'), left.join(" and "))
}

// ---- Runs

/// `~ src/a.rs +3 -1`
pub fn change(change: &Change) -> String {
    let mark = match change.kind {
        "create" => '+',
        "delete" => '-',
        "move" => '>',
        _ => '~',
    };
    let mut out = format!("{mark} {}", change.path);
    for (sign, count) in [('+', change.added), ('-', change.removed)] {
        if count > 0 {
            out.push_str(&format!(" {sign}{count}"));
        }
    }
    out
}

pub fn changes(list: &[Change], diffs: bool, how: Cut) -> String {
    let parts = list.iter().map(|c| if diffs && !c.diff.is_empty() { c.diff.trim_end_matches('\n').to_string() } else { change(c) });
    let text = parts.collect::<Vec<_>>().join("\n");
    match how {
        Cut::No => text,
        Cut::Command => cut(text, " (--all)"),
        Cut::Tool => cut(text, ""),
    }
}

/// Puts one part under another, each on lines of its own.
fn under(out: &mut String, part: &str) {
    if !out.is_empty() && !out.ends_with('\n') && !part.is_empty() {
        out.push('\n');
    }
    out.push_str(part);
}

fn body(printed: &[String], value: &str, how: Cut) -> String {
    let mut out = printed.join("\n");
    if !printed.is_empty() {
        out.push('\n');
    }
    out.push_str(value);
    match how {
        Cut::No => out,
        Cut::Command => cut(out, " (--all, or take/skip)"),
        Cut::Tool => cut(out, " (take/skip)"),
    }
}

/// What the program showed, and its error if it failed. The command writes them to different places.
pub fn text(report: &Report<Shown>, plan: bool, how: Cut) -> (String, String) {
    match &report.end {
        Ok((value, list)) => {
            let mut out = body(&report.printed, &value.text, how);
            under(&mut out, &changes(list, plan, how));
            (if out.is_empty() && !report.live { value.alone.into() } else { out }, String::new())
        }
        Err(failure) => {
            let mut error = failed(failure);
            under(&mut error, &stays(&report.stays, how));
            (body(&report.printed, "", how), error)
        }
    }
}

/// What a run that failed or was stopped leaves behind, and "" when that is nothing.
pub fn stays(stays: &Stays, how: Cut) -> String {
    let mut out = String::new();
    if !stays.ran.is_empty() {
        out = format!("already ran: {}; what it did is not taken back", stays.ran.join(", "));
    }
    if !stays.saved.is_empty() {
        under(&mut out, "already saved, and not taken back:");
        under(&mut out, &changes(&stays.saved, false, how));
    }
    out
}

/// One line for each kind of thing that the run touched, and how long it took.
pub fn trace(trace: &Trace, how: Cut) -> String {
    let kinds = [("read", &trace.read), ("wrote", &trace.wrote), ("ran", &trace.ran), ("reached", &trace.reached), ("env", &trace.env)];
    let most = if matches!(how, Cut::No) { usize::MAX } else { NAMES };
    let mut out = String::new();
    for (word, names) in kinds.into_iter().filter(|(_, names)| !names.is_empty()) {
        let mut line = format!("trace: {word} {}", names.iter().take(most).map(|name| row(name)).collect::<Vec<_>>().join(", "));
        if names.len() > most {
            line.push_str(&format!(" and {} more", names.len() - most));
        }
        under(&mut out, &line);
    }
    under(&mut out, &format!("trace: {} ms", trace.ms));
    out
}

pub fn failed(failure: &Failure) -> String {
    match failure {
        Failure::Failed(one) => problem(one),
        Failure::Refused(all) => {
            let mut out = all.iter().take(ERRORS).map(problem).collect::<Vec<_>>().join("\n");
            if all.len() > ERRORS {
                out.push_str(&format!("\n... {}", plural(all.len() - ERRORS, "error")));
            }
            out
        }
    }
}

/// `C020 3:14 Row has no field "sise" fix: size`, and the line of the program. The name of another file stands before it.
pub fn problem(p: &Problem) -> String {
    let mut out = p.file.as_ref().map(|file| format!("{}: ", row(file))).unwrap_or_default() + p.code;
    if let Some((line, column)) = p.place {
        out.push_str(&format!(" {line}:{column}"));
    }
    out.push_str(&format!(" {}", p.msg.trim_end()));
    if let Some(fix) = &p.fix {
        out.push_str(&format!(" fix: {}", if fix.is_empty() { "(delete)".into() } else { row(fix.trim_end()) }));
    }
    let line = around(&p.line, p.place.map_or(1, |(_, column)| column));
    if !line.is_empty() {
        out.push('\n');
        out.push_str(&line);
    }
    out
}

/// The line without its indentation, and only the part near the column when it is long.
fn around(line: &str, column: usize) -> String {
    const WIDTH: usize = 160;
    let count = line.chars().count();
    if count <= WIDTH {
        return line.trim().to_string();
    }
    let from = column.saturating_sub(WIDTH / 2).min(count - WIDTH);
    let part: String = line.chars().skip(from).take(WIDTH).collect();
    let (before, after) = (if from > 0 { "..." } else { "" }, if from + WIDTH < count { "..." } else { "" });
    format!("{before}{}{after}", part.trim())
}

// ---- JSON

pub fn change_json(change: &Change, diffs: bool) -> Json {
    let mut out = json!({"path": change.path, "kind": change.kind, "added": change.added, "removed": change.removed});
    if diffs && !change.diff.is_empty() {
        out["diff"] = change.diff.as_str().into();
    }
    out
}

fn problem_json(p: &Problem) -> Json {
    let place = |n: Option<usize>| n.map_or(Json::Null, Json::from);
    let mut out =
        json!({"code": p.code, "line": place(p.place.map(|p| p.0)), "column": place(p.place.map(|p| p.1)), "msg": p.msg, "fix": p.fix});
    if let Some(file) = &p.file {
        out["file"] = file.as_str().into();
    }
    out
}

pub fn failed_json(failure: &Failure) -> Json {
    let errors: Vec<Json> = match failure {
        Failure::Failed(one) => vec![problem_json(one)],
        Failure::Refused(all) => all.iter().take(ERRORS).map(problem_json).collect(),
    };
    json!({"ok": false, "errors": errors})
}

pub fn json(report: &Report<Json>, plan: bool) -> Json {
    let mut out = match &report.end {
        Ok((value, list)) => {
            let list: Vec<Json> = list.iter().map(|c| change_json(c, plan)).collect();
            json!({"ok": true, "value": value, "printed": report.printed, "changes": list})
        }
        Err(failure) => {
            let mut out = failed_json(failure);
            // Only there when they say something.
            if !report.printed.is_empty() {
                out["printed"] = report.printed.clone().into();
            }
            if !report.stays.ran.is_empty() {
                out["ran"] = report.stays.ran.clone().into();
            }
            if !report.stays.saved.is_empty() {
                out["saved"] = report.stays.saved.iter().map(|c| change_json(c, false)).collect();
            }
            out
        }
    };
    if let Some(t) = &report.trace {
        out["trace"] = json!({"read": t.read, "wrote": t.wrote, "ran": t.ran, "reached": t.reached, "env": t.env, "ms": t.ms});
    }
    out
}

// ---- Tests of a program

/// `refused` is how many files did not get as far as their tests.
pub fn tested(list: &[Tested], refused: usize) -> String {
    let mut out = String::new();
    let mut bad = 0;
    for test in list {
        if let Some(p) = &test.problem {
            bad += 1;
            let file = test.file.as_ref().map(|file| format!("{}: ", row(file))).unwrap_or_default();
            under(&mut out, &format!("FAILED {file}{}\n{}", row(&test.name), body(&test.printed, &problem(p), Cut::Command)));
        }
    }
    let refused = if refused == 0 { String::new() } else { format!(", {refused} file{} refused", if refused == 1 { "" } else { "s" }) };
    under(&mut out, &format!("{} passed, {bad} failed{refused}", list.len() - bad));
    out
}

pub fn tested_json(list: &[Tested], refused: &[Failure]) -> Json {
    let tests = list.iter().map(|t| {
        let mut out = json!({"name": t.name, "ok": t.problem.is_none()});
        if let Some(file) = &t.file {
            out["file"] = file.as_str().into();
        }
        if let Some(p) = &t.problem {
            out["error"] = problem_json(p);
            out["printed"] = t.printed.clone().into();
        }
        out
    });
    let ok = refused.is_empty() && list.iter().all(|t| t.problem.is_none());
    let mut out = json!({"ok": ok, "tests": tests.collect::<Vec<_>>()});
    if !refused.is_empty() {
        let errors = refused.iter().flat_map(|failure| match failed_json(failure)["errors"].take() {
            Json::Array(errors) => errors,
            _ => vec![],
        });
        out["errors"] = errors.collect::<Vec<_>>().into();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tanda_core::value::{Key, Record};

    fn record(fields: &[(&str, Value)]) -> Value {
        let names: Vec<Arc<str>> = fields.iter().map(|(n, _)| Arc::from(*n)).collect();
        Value::Record(Arc::new(Record { name: None, names: names.into(), fields: fields.iter().map(|(_, v)| v.clone()).collect() }))
    }
    fn map(pairs: &[(Value, Value)]) -> Value {
        Value::Map(Arc::new(pairs.iter().map(|(k, v)| (Key(k.clone()), v.clone())).collect()))
    }
    fn shown(value: Value) -> String {
        show(&value)
    }
    fn good(value: Value, printed: &[&str], list: Vec<Change>) -> Report<Shown> {
        Report {
            printed: printed.iter().map(|s| s.to_string()).collect(),
            live: false,
            stays: Stays::default(),
            trace: None,
            end: Ok((Shown::new(&value), list)),
        }
    }
    fn whole(report: &Report<Shown>, plan: bool) -> String {
        text(report, plan, Cut::Command).0
    }
    fn edit(path: &str, kind: &'static str, added: usize, removed: usize) -> Change {
        Change { path: path.into(), kind, added, removed, diff: String::new() }
    }

    #[test]
    fn simple_values() {
        assert_eq!(shown(Value::str("a\n\tb ")), "a\n\tb ");
        assert_eq!(shown(Value::Int(-3)), "-3");
        assert_eq!(shown(Value::Bool(true)), "true");
        assert_eq!(shown(Value::Float(1.5)), "1.5");
        assert_eq!(shown(Value::some(Value::str("x"))), "x");
        assert_eq!(shown(Value::Unit), "");
        assert_eq!(shown(Value::None), "");
        assert_eq!(shown(Value::Null), "null");
    }

    #[test]
    fn records_are_a_table() {
        let rows = vec![
            record(&[
                ("name", Value::str("a\tb\r\nc")),
                ("size", Value::Int(1)),
                ("tags", Value::list(vec![Value::str("x"), Value::str("y\tz")])),
            ]),
            record(&[("name", Value::None), ("size", Value::some(Value::Int(2))), ("tags", Value::list(vec![]))]),
        ];
        assert_eq!(shown(Value::list(rows)), "name\tsize\ttags\na\\tb\\r\\nc\t1\t[\"x\",\"y\\tz\"]\n\t2\t[]");
    }

    #[test]
    fn lists_and_maps() {
        assert_eq!(shown(Value::list(vec![Value::str("a\nb"), Value::str("\tc")])), "a\\nb\n\tc");
        assert_eq!(shown(Value::list(vec![Value::Int(1), Value::Int(2)])), "1\n2");
        assert_eq!(shown(map(&[(Value::str("k\t"), Value::Int(1)), (Value::Int(2), Value::str("v"))])), "k\\t\t1\n2\tv");
        // Nothing in them, but that is an answer and not the absence of one
        assert_eq!(shown(Value::list(vec![])), "[]");
        assert_eq!(shown(map(&[])), "{}");
    }

    #[test]
    fn the_rest_is_compact_json() {
        assert_eq!(shown(record(&[("a", Value::Int(1)), ("b", Value::None)])), r#"{"a":1,"b":null}"#);
        assert_eq!(shown(Value::list(vec![Value::list(vec![Value::Int(1)]), Value::list(vec![])])), "[[1],[]]");
        assert_eq!(shown(Value::list(vec![Value::Int(1), Value::Null])), "[1,null]");
        assert_eq!(shown(map(&[(Value::str("a"), Value::list(vec![Value::Int(1)]))])), r#"{"a":[1]}"#);
        assert_eq!(shown(Value::Tuple(Arc::new(vec![Value::Int(1), Value::str("x")]))), r#"[1,"x"]"#);
    }

    #[test]
    fn ok_only_when_nothing_else_is_shown() {
        assert_eq!(whole(&good(Value::Unit, &[], vec![]), false), "ok");
        assert_eq!(whole(&good(Value::None, &[], vec![]), false), "None");
        assert_eq!(whole(&good(Value::str(""), &[], vec![]), false), "\"\"");
        assert_eq!(whole(&good(Value::None, &["p"], vec![]), false), "p\n");
        assert_eq!(whole(&good(Value::None, &["hi"], vec![]), false), "hi\n");
        assert_eq!(whole(&good(Value::Unit, &[], vec![edit("a", "create", 1, 0)]), false), "+ a +1");
        assert_eq!(whole(&good(Value::list(vec![]), &[], vec![]), false), "[]");
    }

    #[test]
    fn changes_come_after_the_result() {
        let list = vec![
            edit("src/a.rs", "edit", 3, 1),
            edit("new.txt", "create", 10, 0),
            edit("old.txt", "delete", 0, 4),
            edit("a -> b", "move", 0, 0),
        ];
        let expected = "log\n7\n~ src/a.rs +3 -1\n+ new.txt +10\n- old.txt -4\n> a -> b";
        assert_eq!(whole(&good(Value::Int(7), &["log"], list), false), expected);
        assert_eq!(whole(&good(Value::str("text\n"), &[], vec![edit("a", "edit", 1, 1)]), false), "text\n~ a +1 -1");
    }

    #[test]
    fn a_plan_shows_diffs() {
        let mut one = edit("a", "edit", 1, 1);
        one.diff = "--- a/a\n+++ b/a\n@@ -1 +1 @@\n-x\n+y\n".into();
        let report = good(Value::Unit, &[], vec![one, edit("b.bin", "create", 0, 0)]);
        assert_eq!(whole(&report, true), "--- a/a\n+++ b/a\n@@ -1 +1 @@\n-x\n+y\n+ b.bin");
        assert_eq!(whole(&report, false), "~ a +1 -1\n+ b.bin");
    }

    #[test]
    fn cuts_lines() {
        let lines = |n: usize| (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
        assert_eq!(cut(lines(200), ""), lines(200));
        assert_eq!(cut(lines(200) + "\n", ""), lines(200) + "\n");
        assert_eq!(cut(lines(201), " (h)"), lines(200) + "\n... 1 more line (h)");
        assert_eq!(cut(lines(1012), ""), lines(200) + "\n... 812 more lines");
    }

    #[test]
    fn cuts_bytes() {
        assert_eq!(cut("x".repeat(BYTES), ""), "x".repeat(BYTES));
        assert_eq!(cut("x".repeat(BYTES + 5), ""), "x".repeat(BYTES) + "\n... 5 more characters of this line");
        // Never inside of a character
        let long = cut("ñ".repeat(BYTES), "");
        assert_eq!(long, "ñ".repeat(BYTES / 2) + "\n... 8192 more characters of this line");
        let odd = cut(format!("a{}", "ñ".repeat(BYTES)), "");
        assert!(odd.ends_with("ñ\n... 8193 more characters of this line"), "{}", &odd[odd.len() - 60..]);
        // A short line that does not fit goes whole to the rest
        let rows = vec!["y".repeat(499); 40].join("\n");
        assert_eq!(cut(rows, ""), vec!["y".repeat(499); 32].join("\n") + "\n... 8 more lines");
        // A header does not hide a long second line
        let two = format!("head\n{}\nend", "z".repeat(BYTES));
        assert_eq!(cut(two, ""), format!("head\n{}\n... 5 more characters of this line and 1 more line", "z".repeat(BYTES - 5)));
    }

    #[test]
    fn the_changes_are_never_cut_away_by_the_result() {
        let report = good(Value::str("x\n".repeat(500)), &[], vec![edit("a", "edit", 1, 0)]);
        assert!(whole(&report, false).ends_with("x\n... 300 more lines (--all, or take/skip)\n~ a +1"));
        assert!(text(&report, false, Cut::No).0.ends_with("x\n~ a +1"));
        assert!(text(&report, false, Cut::Tool).0.contains("300 more lines (take/skip)\n"));
    }

    fn a_problem() -> Problem {
        Problem {
            code: "R003",
            msg: "no field \"sise\" in {name, size}".into(),
            file: None,
            place: Some((7, 12)),
            line: "    let x = j.sise;".into(),
            fix: None,
        }
    }

    #[test]
    fn errors() {
        let one = a_problem();
        assert_eq!(problem(&one), "R003 7:12 no field \"sise\" in {name, size}\nlet x = j.sise;");
        let fix = Problem { code: "C060", fix: Some("needs write(\"a\")\n".into()), ..one.clone() };
        assert_eq!(problem(&fix), "C060 7:12 no field \"sise\" in {name, size} fix: needs write(\"a\")\nlet x = j.sise;");
        let nowhere = Problem { place: None, line: String::new(), ..one.clone() };
        assert_eq!(problem(&nowhere), "R003 no field \"sise\" in {name, size}");
        let other = Problem { file: Some("lib/a.tanda".into()), ..one.clone() };
        assert_eq!(problem(&other), "lib/a.tanda: R003 7:12 no field \"sise\" in {name, size}\nlet x = j.sise;");
        assert_eq!((problem_json(&other)["file"].as_str(), problem_json(&one).get("file")), (Some("lib/a.tanda"), None));
        let all = Failure::Refused(vec![one; 12]);
        assert_eq!(failed(&all).lines().count(), 21);
        assert!(failed(&all).ends_with("\n... 2 more errors"));
        assert_eq!(failed_json(&all)["errors"].as_array().unwrap().len(), 10);
    }

    fn some_stays() -> Stays {
        Stays { ran: vec!["git".into()], saved: vec![edit("a", "edit", 1, 2)] }
    }

    #[test]
    fn a_long_line_is_shown_near_the_error() {
        let line = format!("{}HERE{}", "a".repeat(1000), "b".repeat(1000));
        let near = around(&line, 1001);
        assert!(near.starts_with("...a") && near.ends_with("b...") && near.contains("aHEREb") && near.len() < 170, "{near}");
        assert!(around(&line, 1).starts_with("aaa"));
        assert!(around(&line, 5000).ends_with("bbb"));
    }

    #[test]
    fn a_failed_run_says_what_it_printed_and_started() {
        let report =
            Report::<Shown> { printed: vec!["one".into()], live: false, stays: some_stays(), trace: None, end: Err(a_problem().into()) };
        let (out, error) = text(&report, false, Cut::Command);
        assert_eq!(out, "one\n");
        let ran = "already ran: git; what it did is not taken back";
        assert!(error.ends_with(&format!("let x = j.sise;\n{ran}\nalready saved, and not taken back:\n~ a +1 -2")), "{error}");
        let only = Stays { ran: vec!["git".into()], saved: vec![] };
        assert_eq!((stays(&only, Cut::No), stays(&Stays::default(), Cut::No)), (ran.into(), String::new()));
    }

    #[test]
    fn json_form() {
        let report = Report {
            printed: vec!["p".into()],
            live: false,
            stays: Stays::default(),
            trace: None,
            end: Ok((json!([1]), vec![edit("a", "edit", 1, 2)])),
        };
        let expected = r#"{"ok":true,"value":[1],"printed":["p"],"changes":[{"path":"a","kind":"edit","added":1,"removed":2}]}"#;
        assert_eq!(json(&report, false).to_string(), expected);
        let report = Report { printed: vec![], live: false, stays: Stays::default(), trace: None, end: Err(a_problem().into()) };
        let expected =
            r#"{"ok":false,"errors":[{"code":"R003","line":7,"column":12,"msg":"no field \"sise\" in {name, size}","fix":null}]}"#;
        assert_eq!(json(&report, false).to_string(), expected);
    }

    #[test]
    fn results_of_tests() {
        let test = |name: &str, problem| Tested { file: None, name: name.into(), printed: vec!["seen".into()], problem };
        let list = [test("good", None), test("bad", Some(a_problem()))];
        assert_eq!(tested(&list, 0), "FAILED bad\nseen\nR003 7:12 no field \"sise\" in {name, size}\nlet x = j.sise;\n1 passed, 1 failed");
        assert_eq!(tested(&[], 0), "0 passed, 0 failed");
        assert_eq!(tested_json(&list, &[])["ok"], false);
    }
}
