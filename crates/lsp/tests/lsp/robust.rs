//! Texts that nobody would write, and the moments between two keys. The server may say anything about them, and has to stay.
use crate::client::{Client, URI};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Always the same numbers, so that a failure can be repeated.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides.max(1) as u64) as usize
    }
}

const PROGRAM: &str = r#"needs write("reports"), exec("git")

struct Row { name: Str, size: Int, tags: [Str] }
enum Shape { Circle(Float), Square(Int, Int), Empty }
const LIMIT: Int = 1_000

// The large ones ñ 😀
fn big(rows: [Row], min: Int) -> [Row]
  requires min >= 0
  ensures result.all(|r| r.size >= min)
{
  rows.filter(|r| r.size >= min).sort_by(|r| -r.size)
}

fn area(s: Shape) -> Float {
  match s {
    Shape::Circle(r) => 3.14 * r * r,
    Shape::Square(a, b) if a > 0 => (a * b).float(),
    _ => { return 0.0; }
  }
}

let mut count = {"a": 1, "é": 2};
let rows = read("sizes.json").json::<[Row]>();
for (i, row) in rows.enumerate() {
  if let Some(tag) = row.tags.first() { count[tag] = count.get(tag).or(0) + 1; } else { continue; }
}
let Some(first) = rows.first() else { return "none" };
let {name, size, ..} = first;
println!("{} {name:>8} {:?}", size, first);
write("reports/big.json", big(rows, LIMIT).to_json());
let data = try { r"{}".json().a["b"][0] };
test "areas" { assert area(Shape::Square(2, 3)) == 6.0, "six"; }
f"{rows.len()} rows {count.pairs().map(|(k, v)| f'{k}={v}').join(",")}"
"#;

const PIECES: &[&str] = &[
    ".",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    "\"",
    "'",
    "f\"",
    "\"\"\"",
    "|",
    ",",
    ";",
    ":",
    "::",
    "::<",
    ">",
    "=>",
    "=",
    "\n",
    "/*",
    "*/",
    "//",
    "#",
    "\\",
    "😀",
    "ñ",
    "\r",
    "\u{feff}",
    "let ",
    "fn ",
    "struct ",
    "enum ",
    "match ",
    "if ",
    "for ",
    "in ",
    "rows.",
    "Shape::",
    "|r| r.",
    "needs ",
    "test ",
    "const ",
    "f\"{",
    "r#\"",
    "@",
    "0x",
    "1e999",
    "99999999999999999999",
    "tanda__cursor",
    "unnamed",
    "println!(\"{}\"",
    "loop {}",
    "..",
    "?",
    "!",
    "&",
    "'a",
    "\0",
];

const METHODS: &[&str] = &[
    "completion",
    "hover",
    "signatureHelp",
    "definition",
    "references",
    "documentHighlight",
    "prepareRename",
    "rename",
    "documentSymbol",
    "codeAction",
    "codeLens",
    "formatting",
    "semanticTokens/full",
    "inlayHint",
    "foldingRange",
];

/// Changes a few places and asks something about one of them.
fn storm(seed: u64, start: &str, steps: usize) {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut c = Client::new();
    let mut text = start.to_string();
    for step in 0..steps {
        for _ in 0..=dice.roll(2) {
            let place =
                |dice: &mut Dice, text: &str| (0..=dice.roll(text.len() + 1)).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
            let from = place(&mut dice, &text);
            match dice.roll(5) {
                0 => {
                    let to = (from..=text.len()).filter(|i| text.is_char_boundary(*i)).nth(dice.roll(12)).unwrap_or(text.len());
                    text.replace_range(from..to, "");
                }
                1 => text.truncate(if dice.roll(6) == 0 { from } else { text.len() }),
                2 => {
                    let line = text.lines().nth(dice.roll(text.lines().count())).unwrap_or("").to_string();
                    text.insert_str(from, &line);
                }
                _ => text.insert_str(from, PIECES[dice.roll(PIECES.len())]),
            }
        }
        if text.len() < 20 {
            text = start.to_string();
        }
        c.change_all(&text);
        let line = dice.roll(text.matches('\n').count() + 2);
        let position = json!({"line": line, "character": dice.roll(40)});
        for method in [METHODS[dice.roll(METHODS.len())], METHODS[dice.roll(3)]] {
            let params = json!({
                "textDocument": {"uri": URI}, "position": position, "newName": "other", "context": {"diagnostics": []},
                "range": {"start": position, "end": {"line": line + dice.roll(3), "character": 0}},
            });
            let answer = c.answer(&format!("textDocument/{method}"), params);
            let code = answer["error"]["code"].as_i64();
            assert!(
                code.is_none() || (method == "rename" && code == Some(-32803)),
                "seed {seed} step {step}: {method} at {position}: {answer}\n{text}"
            );
        }
        if step % 10 == 9 {
            c.messages();
        }
    }
    c.ask("shutdown", Value::Null);
}

impl Client {
    fn change_all(&mut self, text: &str) {
        if self.notices.is_empty() && !self.opened() {
            self.open(text);
        }
        self.change(json!([{"text": text}]));
    }
    fn opened(&mut self) -> bool {
        self.answer("textDocument/documentSymbol", json!({"textDocument": {"uri": URI}})).get("error").is_none()
    }
}

/// More with `STORMS=1000 cargo test -p tanda-lsp storms`
#[test]
fn storms() {
    let count = std::env::var("STORMS").ok().and_then(|n| n.parse().ok()).unwrap_or(12);
    let next = std::sync::atomic::AtomicU64::new(1);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed > count {
                    return;
                }
                storm(seed, PROGRAM, 40);
            });
        }
    });
}

#[test]
fn the_program_of_the_storms_is_right() {
    let mut c = Client::new();
    c.open(PROGRAM);
    assert_eq!(c.messages(), Vec::<Value>::new());
}

/// Somebody types the whole program, letter by letter, and asks for a proposal after each.
#[test]
fn typing_a_program() {
    let mut c = Client::new();
    c.open("");
    let (mut line, mut column) = (0, 0);
    for ch in PROGRAM.chars() {
        let at = json!({"line": line, "character": column});
        c.change(json!([{"range": {"start": at, "end": at}, "text": ch.to_string()}]));
        if ch == '\n' {
            (line, column) = (line + 1, 0);
        } else {
            column += ch.len_utf16();
        }
        if matches!(ch, '.' | '(' | ':' | ' ' | '{') {
            for method in ["completion", "signatureHelp"] {
                c.ask(
                    &format!("textDocument/{method}"),
                    json!({"textDocument": {"uri": URI}, "position": {"line": line, "character": column}}),
                );
            }
        }
    }
    assert_eq!(c.messages(), Vec::<Value>::new());
}

#[test]
fn deep_nesting() {
    let mut c = Client::new();
    for text in [
        "(".repeat(100_000),
        "[".repeat(5000) + "1",
        "f(".repeat(3000),
        "{".repeat(20_000),
        "let x = ".to_string() + &"-".repeat(50_000),
        "f\"{".repeat(3000),
        "a.".repeat(20_000),
        "if x { ".repeat(3000),
    ] {
        c.open(&text);
        c.messages();
        c.ask("textDocument/completion", json!({"textDocument": {"uri": URI}, "position": {"line": 0, "character": 5000}}));
        c.ask("textDocument/hover", json!({"textDocument": {"uri": URI}, "position": {"line": 0, "character": 0}}));
    }
}

/// 2,000 lines: functions, and a main program that uses them
pub fn long_program() -> String {
    let mut out = String::from("struct Row { name: Str, size: Int }\n");
    for i in 0..150 {
        out += &format!(
            "\n// Number {i}\nfn work{i}(rows: [Row], min: Int) -> Int {{\n  let large = rows.filter(|r| r.size > min);\n  let mut sum = 0;\n  \
             for r in large {{\n    if r.name.starts_with(\"a{i}\") {{ sum += r.size * {i}; }} else {{ sum += 1; }}\n  }}\n  \
             let names = large.map(|r| r.name.upper()).unique().join(\",\");\n  sum + names.len()\n}}\n"
        );
    }
    out += "\nlet rows = read(\"a.csv\").csv::<Row>();\n";
    for i in 0..345 {
        out += &format!("let n{i} = work{}(rows, {i}) + rows.map(|r| r.size).sum();\n", i % 150);
    }
    out += "n1 + n2\n";
    out
}

/// `cargo test --release -p tanda-lsp -- --ignored --nocapture speed` shows the times.
#[test]
#[ignore]
fn speed() {
    let text = long_program();
    println!("{} lines, {} bytes", text.lines().count(), text.len());
    let mut c = Client::new();
    c.open(&text);
    assert!(c.messages().is_empty());
    let last = text.lines().count() - 1;
    let middle = text.lines().position(|l| l.starts_with("fn work75")).unwrap() + 1;
    let place = |line: usize, column: usize| json!({"textDocument": {"uri": URI}, "position": {"line": line, "character": column}, "newName": "other", "context": {}});
    let mut time = |name: &str, line: usize, column: usize, insert: &str, method: &str| {
        let mut times: Vec<Duration> = vec![];
        for round in 0..15 {
            // Each time a new text, so that nothing is remembered.
            c.change(json!([{"range": {"start": {"line": last, "character": 0}, "end": {"line": last, "character": 0}}, "text": format!("// {round}\n")}]));
            let at = json!({"line": line, "character": 0});
            c.change(json!([{"range": {"start": at, "end": at}, "text": insert}]));
            let begin = Instant::now();
            if method == "messages" {
                c.messages();
                times.push(begin.elapsed().saturating_sub(Duration::from_millis(150)));
            } else {
                let mut params = place(line, column);
                // What a window shows
                params["range"] =
                    json!({"start": {"line": line.saturating_sub(30), "character": 0}, "end": {"line": line + 30, "character": 0}});
                c.ask(&format!("textDocument/{method}"), params);
                times.push(begin.elapsed());
            }
            c.change(json!([{"range": {"start": at, "end": {"line": line, "character": insert.len()}}, "text": ""}]));
        }
        times.sort();
        println!("{name:45} median {:7.1} ms   fastest {:7.1} ms   slowest {:7.1} ms", ms(times[7]), ms(times[0]), ms(times[14]));
    };
    time("completion after a dot, in a function", middle, 7, "  rows. ", "completion");
    time("completion after a dot, in the main program", last - 1, 5, "rows. ;", "completion");
    time("completion of a name, in the main program", last - 1, 2, "ro ;", "completion");
    time("hover, in a function", middle, 16, "", "hover");
    time("hover, in the main program", last - 5, 5, "", "hover");
    time("outline", 0, 0, "", "documentSymbol");
    time("rename of a field", 0, 14, "", "rename");
    time("colours", 0, 0, "", "semanticTokens/full");
    time("colours with a mistake", middle, 0, "  rows.nope(); ", "semanticTokens/full");
    time("types of one window", middle, 0, "", "inlayHint");
    time("types of one window, with a mistake", middle, 0, "  rows.nope(); ", "inlayHint");
    time("folding", 0, 0, "", "foldingRange");
    time("formatting", middle, 0, "", "formatting");
    time("messages of a right program", 1, 0, "", "messages");
    time("messages with an unfinished line", middle, 0, "  rows. ", "messages");
    time("messages with a mistake of types", middle, 0, "  rows.nope(); ", "messages");
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
