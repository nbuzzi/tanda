//! revfuzz data DIR SEED FROM TO [show]   random inputs for each program of DIR; prints one hash per 250 cases
//! revfuzz host SEED FROM TO [show]       random programs on random files
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use tanda_core::{hir, Change, Error, Host, Need, Type, Value};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn n(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.n(of.len())]
    }
    fn p(&mut self, percent: usize) -> bool {
        self.n(100) < percent
    }
}

struct Args(String);
impl Host for Args {
    fn call(&self, name: &str, _: &[Value], _: &[Type]) -> Result<Value, Error> {
        match name {
            "args" => Ok(Value::list(vec![Value::str(self.0.as_str())])),
            _ => Err(Error::new("R010", format!("{name} is not there"))),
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

fn compile(text: &str) -> Result<hir::Program, String> {
    let tree = tanda_syntax::parse(text).map_err(|e| format!("{e:?}"))?;
    tanda_check::check(&tree, text).map_err(|e| format!("{e:?}"))
}

const NUMS: &[&str] = &[
    "0", "-0", "-0.0", "0.0", "1", "-1", "9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775809",
    "999999999999999999", "-999999999999999999", "1000000000000000000", "0.1", "0.30000000000000004", "1e3", "1E-3", "1e400", "1e-400",
    "123456789012345.6", "12345678901234.5", "1234567890.12345", "123456789.0123456", "9007199254740993", "9007199254740993.0", "1.",
    ".5", "+1", "01", "-01", "00", "1.50", "0.000000000000001", "5e-324", "1.7976931348623157e308", "NaN", "inf", "-inf", "0x1", "1_0",
    "999999999999999.9", "99999999999999.99", "-", "", "0.1e1", "-0.5", "100000000000000000000000", "1.0000000000000000000001",
];
fn number(r: &mut Rng) -> String {
    match r.n(10) {
        0 | 1 => r.one(NUMS).to_string(),
        2..=5 => format!("{}{}", if r.p(20) { "-" } else { "" }, r.next() >> (r.n(63) as u32)),
        6 | 7 => {
            let (a, b) = (r.n(17), 1 + r.n(6));
            let mut s: String = if r.p(20) { "-".into() } else { String::new() };
            s.push(char::from(b'1' + r.n(9) as u8));
            (0..a).for_each(|_| s.push(char::from(b'0' + r.n(10) as u8)));
            s.push('.');
            (0..b).for_each(|_| s.push(char::from(b'0' + r.n(10) as u8)));
            s
        }
        8 => format!("{}", f64::from_bits(r.next())),
        _ => format!("{}", (r.n(2_000_000) as f64 - 1e6) / 1000.0),
    }
}
const BITS: &[&str] = &[
    "a", "b", "ab", "x", " ", "é", "ñ", "日本", "😀", "\u{feff}", "\u{a0}", "\u{2003}", "\u{85}", "\u{7f}", "0", "Z", "ß", "İ", "ǆ", "-", ",", ";", "ff",
    "\u{ef00}", "\u{ffff}", "\u{1680}", "lorem", "ERROR",
];
fn raw(r: &mut Rng, most: usize) -> String {
    let n = if r.p(80) { r.n(most / 4 + 1) } else { r.n(most + 1) };
    if r.p(60) {
        return (0..n).map(|_| char::from(b'a' + r.n(26) as u8)).collect();
    }
    (0..n).map(|_| r.one(BITS)).collect()
}
/// A text of JSON with its quotes
fn quoted(r: &mut Rng) -> String {
    if r.p(40) {
        return format!("\"{}\"", r.one(&["x", "AR", "north", "south", "a@b.example", "", "the same text again and again and again, longer than 32"]));
    }
    let mut s = String::from("\"");
    let text = raw(r, 40);
    for c in text.chars() {
        if r.p(4) {
            s.push_str(r.one(&["\\n", "\\\"", "\\\\", "\\/", "\\u00e9", "\\ud83d\\ude00", "\\t", "\\b\\f\\r", "\\u0000"]));
        }
        if r.n(400) == 0 {
            s.push_str(r.one(&["\\x", "\\ud83d", "\\ude00", "\n", "\t", "\\u12", "\\", "\u{1}", "\u{1f}", "\\ud83d\\u0041"]));
        }
        s.push(c);
    }
    s.push('"');
    s
}
const KEYS: &[&str] = &[
    "a", "b", "id", "name", "score", "inner", "tags", "any", "m", "k", "", "with space", "ñ", "thirteen_char", "fourteen_chars", "twelve_chars",
    "exactly_thirty_two_bytes_long_ab", "a_key_that_has_more_than_thirty_two_bytes", "A", "B", "C", "日本語", "\\u0061", "i\\u0064", "q\\\"", "x\\\\", "1", "-5", "a:", "sum",
];
fn space(r: &mut Rng) -> &'static str {
    if r.p(85) {
        return "";
    }
    [" ", "\n", "  ", "\t", "\r\n", " \n "][r.n(6)]
}
fn key(r: &mut Rng) -> String {
    if r.p(5) {
        return format!("k{}", r.n(1000));
    }
    r.one(KEYS).to_string()
}
fn value(r: &mut Rng, depth: usize) -> String {
    match r.n(if depth > 4 { 7 } else { 12 }) {
        0 | 1 => number(r),
        2 | 3 => quoted(r),
        4 => r.one(&["true", "false", "null", "null"]).into(),
        5 => (r.n(100)).to_string(),
        6 => r.one(&["[]", "{}", "[ ]", "{ }", "nul", "True"]).into(),
        7 | 8 => {
            let n = r.n(6);
            let same = r.p(50).then(|| r.n(4));
            let items: Vec<String> = (0..n)
                .map(|_| match same {
                    Some(0) => r.n(1000).to_string(),
                    Some(1) => quoted(r),
                    Some(2) => number(r),
                    _ => value(r, depth + 1),
                })
                .collect();
            format!("[{}{}]", space(r), items.join(","))
        }
        _ => objects(r, depth + 1, 1),
    }
}
/// Objects whose keys are nearly the same
fn objects(r: &mut Rng, depth: usize, n: usize) -> String {
    let mut keys: Vec<String> = vec![];
    for _ in 0..if r.p(4) { 20 + r.n(60) } else { r.n(7) } {
        let k = if keys.len() > 8 { format!("key{}", keys.len()) } else { key(r) };
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let change = [0, 3, 20, 70][r.n(4)];
    let fresh = r.p(5);
    let mut out = vec![];
    for i in 0..n {
        let mut mine = keys.clone();
        if fresh {
            mine.iter_mut().for_each(|k| *k = format!("{k}{i}"));
        }
        while r.p(change) {
            match r.n(6) {
                0 if !mine.is_empty() => drop(mine.remove(r.n(mine.len()))),
                1 => mine.insert(r.n(mine.len() + 1), key(r)),
                2 if mine.len() > 1 => {
                    let (a, b) = (r.n(mine.len()), r.n(mine.len()));
                    mine.swap(a, b)
                }
                3 => mine.truncate(r.n(mine.len() + 1)),
                4 if r.p(30) => keys = mine.clone(),
                _ => {
                    if !mine.is_empty() {
                        let at = r.n(mine.len());
                        mine[at] = key(r)
                    }
                }
            }
        }
        if !r.p(2) {
            let mut seen = vec![];
            mine.retain(|k| !seen.contains(k) && { seen.push(k.clone()); true });
        }
        let mut s = String::from("{");
        s.push_str(space(r));
        for (i, k) in mine.iter().enumerate() {
            if i > 0 {
                s.push(',');
                s.push_str(space(r));
            }
            let v = field(r, k, depth);
            let _ = write!(s, "\"{k}\"{}:{}{v}{}", space(r), if r.p(20) { " " } else { "" }, space(r));
        }
        s.push('}');
        out.push(s);
    }
    out.join(if r.p(80) { "," } else { ",\n " })
}
/// Mostly what the typed programs want
fn field(r: &mut Rng, key: &str, depth: usize) -> String {
    if r.p(6) {
        return value(r, depth);
    }
    match key {
        "a" | "id" => r.n(100_000).to_string(),
        "b" | "name" => quoted(r),
        "score" => number(r),
        "inner" if depth < 5 => objects(r, depth + 1, 1),
        "tags" => format!("[{}]", (0..r.n(4)).map(|_| quoted(r)).collect::<Vec<_>>().join(",")),
        "k" => r.one(&["\"A\"", "{\"B\":3}", "{\"C\":[1,\"x\"]}", "\"B\"", "{\"C\":[1]}", "null", "{\"B\":1,\"A\":2}"]).into(),
        "m" => format!("{{\"x\":{},\"y\":2}}", r.n(9)),
        _ => value(r, depth),
    }
}
fn spoil(r: &mut Rng, text: String, percent: usize) -> String {
    if !r.p(percent) {
        return text;
    }
    let mut c: Vec<char> = text.chars().collect();
    for _ in 0..1 + r.n(3) {
        let at = r.n(c.len() + 1);
        let new = ['"', '\\', ',', ':', '{', '}', '[', ']', '\n', '\r', ' ', '0', '1', '-', '.', 'e', 'x', 'é', '\t', '\u{1}', '\u{feff}', 'n'][r.n(22)];
        match r.n(5) {
            0 if at < c.len() => drop(c.remove(at)),
            1 if at < c.len() => c[at] = new,
            2 => c.truncate(at),
            _ => c.insert(at, new),
        }
    }
    c.into_iter().collect()
}
fn json(r: &mut Rng) -> String {
    let n = match r.n(10) { 0 => 0, 1..=6 => 1 + r.n(6), 7 | 8 => r.n(40), _ => r.n(300) };
    let text = match r.n(8) {
        0 => value(r, 0),
        1 => objects(r, 0, 1),
        2 => format!("[{}]", (0..n).map(|_| number(r)).collect::<Vec<_>>().join(",")),
        3 => format!("[{}]", (0..n).map(|_| quoted(r)).collect::<Vec<_>>().join(",")),
        _ => format!("[{}{}]", objects(r, 1, n), space(r)),
    };
    let text = if r.p(2) { format!("\u{feff}{text}") } else { text };
    spoil(r, text, 20)
}
fn lines(r: &mut Rng) -> String {
    let n = r.n(12);
    let all = objects(r, 1, n);
    let end = r.one(&["\n", "\r\n", "\n\n"]);
    let text = all.replace(",\n ", "\n").replace("},{", &format!("}}{end}{{"));
    spoil(r, text, 20)
}
fn csv(r: &mut Rng) -> String {
    let mut names: Vec<&str> = vec!["id", "name", "price"];
    for more in ["ok", "c", "note", "n", "other", "a b", "ñ", "\"q,\"\"\"", "\"\"", ""] {
        if r.p(25) {
            names.push(more);
        }
    }
    if r.p(8) { names = vec!["id"]; }
    if r.p(3) { names.push("id"); }
    if r.p(3) { names.remove(0); }
    for _ in 0..r.n(4) {
        let (a, b) = (r.n(names.len()), r.n(names.len()));
        names.swap(a, b);
    }
    let end = r.one(&["\n", "\n", "\r\n", "\r"]);
    let bad = [0, 0, 1, 8][r.n(4)];
    let mut s = names.join(",") + end;
    for _ in 0..if r.p(80) { r.n(8) } else { r.n(700) } {
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let cell = if r.p(bad) { raw(r, 12) } else {
                match *name {
                    "id" | "n" => if r.p(90) { r.n(1_000_000).to_string() } else { number(r) },
                    "price" => if r.p(80) { format!("{:.2}", r.n(100_000) as f64 / 100.0) } else { number(r) },
                    "ok" => r.one(&["true", "false", "", "True", "TRUE", " true"]).into(),
                    "c" => r.one(&["Red", "Green", "Blue", ""]).into(),
                    "name" => if r.p(50) { r.one(&["north", "south", "x", ""]).into() } else { raw(r, 40).replace(',', "") },
                    _ => raw(r, 30).replace(',', ";"),
                }
            };
            if r.p(8) || cell.contains([',', '"', '\n', '\r']) {
                let _ = write!(s, "\"{}\"", cell.replace('"', "\"\""));
            } else {
                s.push_str(&cell);
            }
        }
        s.push_str(if r.p(3) { r.one(&["\n\n", "\r\n", "\n", "\r"]) } else { end });
    }
    if r.p(30) { s.truncate(s.trim_end().len()); }
    if r.p(3) { s.insert(0, '\u{feff}'); }
    spoil(r, s, 20)
}
fn words(r: &mut Rng) -> String {
    let n = if r.p(85) { r.n(40) } else { r.n(1500) };
    let (rich, plain) = (r.p(40), r.p(50));
    let pool = 1 + r.n(300);
    let mut s = String::new();
    for _ in 0..n {
        match r.n(8) {
            0 if rich => s.push_str(&raw(r, 30)),
            1 => s.push_str(&number(r)),
            2 => s.push_str(r.one(&["a", "ab", "abab", "b", "ERROR", "Ab"])),
            _ => {
                let w = r.n(pool);
                let _ = write!(s, "{}{w}", ["w", "word_that_is_quite_long_", "é", "W"][if rich { w % 4 } else { w % 2 }]);
            }
        }
        s.push_str(match r.n(if plain { 6 } else { 24 }) {
            6 => "\n", 7 => "\r\n", 8 => "\t", 9 => "\u{b}", 10 => "\u{c}", 11 => "\r", 12 => "  ", 13 => "\n\n", 14 => ",", 15 => "\u{1c}",
            16 if rich => "\u{a0}", 17 if rich => "\u{2003}", 18 if rich => "\u{85}", 19 if rich => "\u{2028}", 20 => "\u{0}", 21 => "\u{8}", 22 => "\u{e}",
            _ => " ",
        });
    }
    if r.p(50) { s.pop(); }
    s
}
fn sorts(r: &mut Rng) -> String {
    let n = if r.p(70) { r.n(200) } else { 16_000 + r.n(3000) };
    let m = 1 + (r.next() >> (1 + r.n(62))) as i64;
    let mul = [1, 1, 1, -1, 1 << 30, i64::MAX][r.n(6)];
    let add = [0, 5, i64::MIN, i64::MAX - 100, -(m / 2)][r.n(5)];
    format!("{n} {} {} {m} {mul} {add}", [0, 1, 7919, 1_000_003, r.next() as i64][r.n(5)], r.n(1000))
}

fn fnv(h: &mut u64, text: &str) {
    for b in text.bytes() {
        *h = (*h ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
}
fn told(out: &(Result<Value, Error>, u64)) -> String {
    match &out.0 {
        Ok(v) => format!("ok {} steps {}", tanda_std::text(v), out.1),
        Err(e) => format!("error {} {} {:?} steps {}", e.code, e.msg, e.span, out.1),
    }
}

fn data(dir: &str, seed: u64, from: u64, to: u64, show: bool) {
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "tanda")).collect();
    files.sort();
    let programs: Vec<(String, hir::Program)> = files
        .iter()
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(p).unwrap();
            let program = compile(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, program)
        })
        .collect();
    let limits = tanda_vm::Limits::default();
    let (mut h, mut good, mut all) = (0xcbf29ce484222325u64, 0u64, 0u64);
    for case in from..to {
        let mut r = Rng(seed.wrapping_mul(1_000_003) ^ case.wrapping_mul(0x5851f42d4c957f2d));
        let kind = ["json", "json", "json", "csv", "csv", "text", "text", "sort"][(case % 8) as usize];
        let input = match kind {
            "json" => json(&mut r),
            "csv" => csv(&mut r),
            "text" => words(&mut r),
            _ => sorts(&mut r),
        };
        let line = lines(&mut r);
        for (name, program) in programs.iter().filter(|p| p.0.starts_with(kind)) {
            let input = if name == "json_lines" { line.clone() } else { input.clone() };
            if show {
                println!("--- {case} {name}\n{input:?}");
            }
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tanda_vm::run_counted(program, &Args(input), &limits)));
            let text = out.map_or("PANIC".to_string(), |out| told(&out));
            all += 1;
            good += u64::from(text.starts_with("ok"));
            if show {
                println!("{text}");
            }
            fnv(&mut h, &text);
        }
        if (case + 1) % 250 == 0 || case + 1 == to {
            println!("{} {h:016x} runs {all} good {good}", case + 1);
        }
    }
}

// ---- Files

struct Door<'a> {
    host: &'a tanda_host::LocalHost,
    root: &'a Path,
    acts: Vec<(String, u8, String)>,
    at: AtomicUsize,
    printed: std::sync::Mutex<Vec<String>>,
}
fn outside(root: &Path, (path, what, text): &(String, u8, String)) {
    let p = root.join(path);
    let time = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    match what {
        0 => drop(std::fs::write(&p, text)),
        // The same length and the same time
        1 | 2 => {
            if let Ok(mut old) = std::fs::read(&p) {
                if let Some(b) = old.first_mut() {
                    *b = if *b == b'Q' { b'R' } else { b'Q' };
                }
                let _ = std::fs::write(&p, old);
                if let (1, Some(time), Ok(file)) = (what, time, std::fs::File::options().write(true).open(&p)) {
                    let _ = file.set_modified(time);
                }
            }
        }
        3 => drop(std::fs::remove_file(&p)),
        4 => drop(std::fs::remove_dir_all(&p)),
        5 => drop(std::fs::create_dir_all(&p)),
        // The folder becomes a link to another folder with the same files
        _ => {
            let other = root.join("moved_away");
            if p.is_dir() && !other.exists() && std::fs::rename(&p, &other).is_ok() {
                let _ = std::os::unix::fs::symlink(&other, &p);
            }
        }
    }
}
impl Host for Door<'_> {
    fn call(&self, name: &str, args: &[Value], types: &[Type]) -> Result<Value, Error> {
        if name == "args" {
            if let Some(act) = self.acts.get(self.at.fetch_add(1, Ordering::SeqCst)) {
                outside(self.root, act);
            }
            return Ok(Value::list(vec![]));
        }
        self.host.call(name, args, types)
    }
    fn declare(&self, needs: &[Need]) -> Result<(), Error> {
        self.host.declare(needs)
    }
    fn savepoint(&self) -> usize {
        self.host.savepoint()
    }
    fn rollback(&self, savepoint: usize) -> Result<(), Error> {
        self.host.rollback(savepoint)
    }
    fn commit(&self) -> Result<Vec<Change>, Error> {
        self.host.commit()
    }
    fn print(&self, line: &str) {
        self.printed.lock().unwrap().push(line.into());
    }
}

const PATHS: &[&str] = &[
    "a.txt", "b.txt", "d/a.txt", "d/b.txt", "d/e/c.txt", "d/e", "d", "n.txt", "n/x.txt", "n/y/z.txt", "l.txt", "ld/a.txt", "ld", "bin", "ro.txt", "D/a.txt", "./a.txt",
    "d/../b.txt", "missing/../a.txt", "crlf.txt",
];
fn body(r: &mut Rng) -> String {
    let end = r.one(&["\n", "\n", "\r\n", "\r"]);
    let few = r.p(60);
    let n = if r.p(10) { r.n(300) } else { r.n(12) };
    let mut s = String::new();
    for _ in 0..n {
        let _ = write!(s, "{}{}{}", r.one(&["", "x", "line ", "ñ", "foo("]), r.n(if few { 4 } else { 200 }), if r.p(3) { r.one(&["\n", "\r\n", "\r", ""]) } else { end });
    }
    if r.p(25) { s.pop(); }
    s
}
fn lit(text: &str) -> String {
    let mut s = String::from("\"");
    for c in text.chars() {
        match c {
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            c => s.push(c),
        }
    }
    s + "\""
}
fn operation(r: &mut Rng, depth: usize) -> String {
    let p = lit(r.one(PATHS));
    let q = lit(r.one(PATHS));
    match r.n(if depth > 0 { 18 } else { 21 }) {
        0 | 1 => format!("read({p})"),
        2 | 3 => format!("write({p}, {})", lit(&body(r))),
        4 => format!("append({p}, {})", lit(&body(r))),
        5 | 6 => format!("edit_all({p}, {}, {})", lit(r.one(&["1", "x", "line ", "foo(", "\n", "2\n"])), lit(r.one(&["1", "", "yy", "z\nz", "foo("]))),
        7 => format!("edit({p}, {}, {})", lit(r.one(&["1", "x", "ñ", "17"])), lit(r.one(&["Q", "", "a\nb"]))),
        8 => format!("remove({p})"),
        9 => format!("remove_all({p})"),
        10 | 11 => format!("rename({p}, {q})"),
        12 => format!("copy({p}, {q})"),
        13 => format!("(exists({p}), exists({q}))"),
        14 => format!("{{ let s = stat({p}); (s.size, s.dir) }}"),
        15 => "files(\"**/*\").map(|f| (f.path, f.size, f.dir))".into(),
        16 => format!("write_bytes({p}, read_bytes({q}))"),
        17 => "{ args(); 0 }".into(),
        _ => {
            let inner: String = (0..1 + r.n(4)).map(|_| format!("{};\n", operation(r, depth + 1))).collect();
            format!("{{ {inner} {} }}", if r.p(50) { "if args().len() == 0 { fail(\"back\") }; 1" } else { "2" })
        }
    }
}
fn disk(root: &Path, at: &Path, out: &mut String) {
    let mut items: Vec<_> = std::fs::read_dir(at).unwrap().map(|f| f.unwrap()).collect();
    items.sort_by_key(|f| f.file_name());
    for f in items {
        let p = f.path();
        let shown = p.strip_prefix(root).unwrap().display().to_string();
        if shown == ".tanda" {
            continue;
        }
        let meta = std::fs::symlink_metadata(&p).unwrap();
        if meta.is_symlink() {
            let to = std::fs::read_link(&p).unwrap();
            let _ = writeln!(out, "{shown} -> {}", to.strip_prefix(root).unwrap_or(&to).display());
        } else if meta.is_dir() {
            let _ = writeln!(out, "{shown}/");
            disk(root, &p, out);
        } else {
            use std::os::unix::fs::MetadataExt;
            let _ = writeln!(out, "{shown} {:o} {:?}", meta.mode() & 0o777, String::from_utf8_lossy(&std::fs::read(&p).unwrap()));
        }
    }
}
fn changes(all: &[Change]) -> String {
    all.iter().map(|c| format!("{} {} +{} -{}\n{}", c.kind, c.path, c.added, c.removed, c.diff)).collect()
}

fn host(seed: u64, from: u64, to: u64, show: bool) {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let base = std::env::temp_dir().join(format!("revfuzz-{}", std::process::id()));
    let (mut h, mut good, mut changed, mut undone) = (0xcbf29ce484222325u64, 0u64, 0u64, 0u64);
    for case in from..to {
        let mut r = Rng(seed.wrapping_mul(1_000_003) ^ case.wrapping_mul(0x5851f42d4c957f2d));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("d/e")).unwrap();
        let root = std::fs::canonicalize(&base).unwrap();
        for name in ["a.txt", "b.txt", "d/a.txt", "d/b.txt", "d/e/c.txt", "ro.txt"] {
            if r.p(85) {
                std::fs::write(root.join(name), body(&mut r)).unwrap();
            }
        }
        std::fs::write(root.join("crlf.txt"), body(&mut r).replace('\r', "").replace('\n', "\r\n")).unwrap();
        std::fs::write(root.join("bin"), [0u8, 255, 1, 10, 13, r.n(256) as u8]).unwrap();
        let _ = symlink("a.txt", root.join("l.txt"));
        let _ = symlink("d", root.join("ld"));
        let _ = std::fs::set_permissions(root.join("ro.txt"), std::fs::Permissions::from_mode(0o444));
        let quiet = r.p(60);
        let acts = (0..if quiet { 0 } else { 6 })
            .map(|_| {
                let what = [0, 1, 1, 2, 3, 4, 5, 6][r.n(8)];
                let path = match what { 4 | 6 => r.one(&["d", "d/e"]), 5 => "n", _ => r.one(&["a.txt", "b.txt", "d/a.txt", "d/e/c.txt", "n.txt"]) };
                (path.to_string(), what, body(&mut r))
            })
            .collect();
        let mut text = String::from("needs write\n");
        for _ in 0..1 + r.n(9) {
            let op = operation(&mut r, 0);
            text.push_str(&if r.p(93) { format!("print(str(try {{ {op} }}));\n") } else { format!("print(str({op}));\n") });
        }
        text.push_str("1");
        let plan = r.p(25);
        if show {
            println!("--- {case} plan {plan}\n{text}");
        }
        let program = match compile(&text) {
            Ok(p) => p,
            Err(e) => {
                println!("{case} REFUSED {}\n{text}", &e[..e.len().min(600)]);
                continue;
            }
        };
        let options = tanda_host::Options {
            root: root.clone(),
            plan,
            /*DIFFS*/
            ..tanda_host::Options::default()
        };
        let mut before = String::new();
        disk(&root, &root, &mut before);
        let local = tanda_host::LocalHost::new(options).unwrap();
        let door = Door { host: &local, root: &root, acts, at: AtomicUsize::new(0), printed: Default::default() };
        let end = door.declare(&program.needs).map(|()| tanda_vm::run_counted(&program, &door, &tanda_vm::Limits::default()));
        let mut out = String::new();
        if show {
            let _ = writeln!(out, "BEFORE\n{before}");
        }
        for line in door.printed.lock().unwrap().iter() {
            let _ = writeln!(out, "{line}");
        }
        let mut wrote = false;
        match end {
            Err(e) => drop(writeln!(out, "declare {} {}", e.code, e.msg)),
            Ok(end) => {
                let _ = writeln!(out, "{}", told(&end));
                if end.0.is_ok() {
                    match local.commit() {
                        Ok(all) => {
                            good += 1;
                            wrote = !all.is_empty() && !plan;
                            changed += all.len() as u64;
                            out.push_str(&if plan { changes(&all) } else { all.iter().map(|c| format!("{} {} +{} -{}\n", c.kind, c.path, c.added, c.removed)).collect() });
                        }
                        Err(e) => drop(writeln!(out, "commit {} {}", e.code, e.msg)),
                    }
                } else if let Err(e) = local.rollback(0) {
                    let _ = writeln!(out, "rollback {} {}", e.code, e.msg);
                }
            }
        }
        let _ = writeln!(out, "notes {:?}", local.printed());
        disk(&root, &root, &mut out);
        if wrote && r.p(40) {
            match tanda_host::undo(&root) {
                Ok(all) => {
                    undone += 1;
                    out.push_str("undo\n");
                    out.push_str(&changes(&all));
                }
                Err(e) => drop(writeln!(out, "undo {} {}", e.code, e.msg)),
            }
            disk(&root, &root, &mut out);
        }
        let out = out.replace(&*root.to_string_lossy(), "ROOT");
        if show {
            println!("{out}");
        }
        fnv(&mut h, &out);
        if (case + 1) % 50 == 0 || case + 1 == to {
            println!("{} {h:016x} good {good} changes {changed} undone {undone}", case + 1);
        }
    }
    let _ = std::fs::remove_dir_all(&base);
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize| a[i].parse::<u64>().unwrap();
    match a[0].as_str() {
        "data" => data(&a[1], n(2), n(3), n(4), a.len() > 5),
        "host" => host(n(1), n(2), n(3), a.len() > 4),
        _ => panic!("data or host"),
    }
}
