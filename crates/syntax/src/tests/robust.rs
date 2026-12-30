//! No text may break the parser, whatever it is.
use super::{errors, program};
use crate::{parse, MAX_ERRORS};
use std::time::{Duration, Instant};
use tanda_core::Span;

const SAMPLE: &str = include_str!("sample.tanda");

/// The stack that a thread gets where nothing asked for more. A build without optimizations uses several times as much
/// of it for each level, and on Windows the deepest shapes did not fit, so that build gets twice as much.
fn on_small_stack(run: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(if cfg!(debug_assertions) { 4 << 20 } else { 2 << 20 }).spawn(run).unwrap().join().unwrap();
}

/// Parses it and checks what must be true of every answer.
fn sound(source: &str) {
    let Err(found) = parse(source) else { return };
    assert!(!found.is_empty() && found.len() <= MAX_ERRORS);
    assert!(found.windows(2).all(|w| w[0].span.start <= w[1].span.start));
    let good = |s: Span| s.start <= s.end && source.get(s.start as usize..s.end as usize).is_some();
    for e in &found {
        assert!(good(e.span) && e.fix.as_ref().is_none_or(|f| good(f.span)), "{e:?}\n{source}");
    }
}

#[test]
fn nesting_has_a_limit() {
    on_small_stack(|| {
        let deep = |open: &str, core: &str, close: &str, n: usize| open.repeat(n) + core + &close.repeat(n);
        let shapes = [
            ("(", "1", ")"),
            ("[", "1", "]"),
            ("{", "1", "}"),
            ("-", "1", ""),
            ("!", "a", ""),
            ("& ", "a", ""),
            ("not ", "a", ""),
            ("f(", "1", ")"),
            ("|x| ", "1", ""),
            ("{a: ", "1", "}"),
            ("{\"a\": ", "1", "}"),
            ("if a { ", "1", " }"),
            ("match a { _ => ", "1", " }"),
            ("return ", "1", ""),
            ("a = ", "1", ""),
            ("xs[", "1", "]"),
            ("a.b(|x| { let y = ", "1", "; y })"),
            ("fn f() { ", "1", " }"),
            ("if a { 1 } else ", "{ 2 }", ""),
            ("a + (b || c && d == ", "1", ")"),
            ("vec![", "1", "]"),
            ("assert ", "a", ""),
            ("try { ", "1", " }"),
            ("f(a || b && c == d + e * -", "1", ")"),
            ("while a { for x in ", "xs", " { } }"),
            ("Row { a: ", "1", " }"),
            ("println!(\"{}\", ", "1", ")"),
            ("assert!(a, \"{}\", ", "1", ")"),
            ("let Some(x) = y else { ", "1", " }"),
            ("for x in xs { ", "1", " }"),
            ("|x| -> Int { ", "1", " }"),
            ("[f(1); ", "1", "]"),
            ("String::from(", "1", ")"),
            ("a::<Int>(", "1", ")"),
            ("(a, b) = ", "c", ""),
            ("0..(", "1", ")"),
            ("if let Some(x) = y { ", "1", " }"),
            ("{1; let a = ", "1", " }"),
            ("while let Some(x) = y { ", "1", " }"),
            ("'a: loop { ", "break 'a", " }"),
        ];
        for (open, core, close) in shapes {
            assert!(parse(&deep(open, core, close, 10)).is_ok(), "{open}\n{}", errors(&deep(open, core, close, 10)));
            for n in [201, 5000] {
                let found = errors(&deep(open, core, close, n));
                assert!(found.starts_with("P006") && found.lines().count() == 1, "{open} {n}\n{found}");
            }
        }
        for (open, close) in [("Option<", ">"), ("[", "]"), ("(", ")"), ("{Str: ", "}"), ("fn(", ")"), ("&", "")] {
            assert!(parse(&format!("let a: {} = 1", deep(open, "Int", close, 100))).is_ok(), "{open}");
            assert!(errors(&format!("let a: {} = 1", deep(open, "Int", close, 5000))).starts_with("P006"), "{open}");
        }
        for (open, close) in [("Some(", ")"), ("(", ")"), ("{a: ", "}")] {
            assert!(errors(&format!("match x {{ {} => 1 }}", deep(open, "a", close, 5000))).starts_with("P006"), "{open}");
        }
        // Where a class holds expressions, the limit is the same.
        for (before, after) in
            [("class A(x: Int = ", ") { }"), ("class A(): B(", ") { }"), ("class A() requires ", " { }"), ("class A() { x: Int = ", " }")]
        {
            let found = errors(&format!("{before}{}{after}", deep("(", "1", ")", 5000)));
            assert!(found.starts_with("P006") && found.lines().count() == 1, "{before}\n{found}");
        }
        assert!(parse(&deep("(", "1", ")", 150)).is_ok());
        // What grows to the left has no brackets, but the tree is as high.
        assert!(parse(&("a".to_string() + &" + a".repeat(190))).is_ok());
        assert!(errors(&("a".to_string() + &" + a".repeat(5000))).starts_with("P006"));
        assert!(errors(&("a".to_string() + &".b()".repeat(5000))).starts_with("P006"));
        assert!(errors(&("a".to_string() + &"?".repeat(5000))).starts_with("P006"));
        assert!(errors(&deep("f\"{", "1", "}\"", 5000)).starts_with("P006"));
        assert!(parse(&deep("f\"{", "1", "}\"", 50)).is_ok());
    });
}

#[test]
fn strange_text_is_refused_quickly() {
    on_small_stack(|| {
        let pieces = [
            "(",
            ")",
            "[",
            "]",
            "{",
            "}",
            "f\"{",
            "f\"",
            "\"",
            "'",
            "\"\"\"",
            "/*",
            "*/",
            "#[derive(",
            "#[",
            "#",
            "|",
            "||",
            "-",
            "&",
            "*",
            "a.",
            "a::",
            "a<",
            "::<",
            "if x {} else ",
            "if ",
            "match x {",
            "match x { a => ",
            "fn f(",
            "fn f() {",
            "struct A {",
            "class A(",
            "class A {",
            "abstract class ",
            "private ",
            "override ",
            "super.",
            "): B(",
            "new ",
            "enum E {",
            "let ",
            "let x = ",
            "return ",
            "{;",
            "{a: ",
            "{\"a\": ",
            "([{",
            ")]}",
            "([)",
            "{)",
            "(}",
            "println!(\"{}\", ",
            "println!(\"{0}{0}\", x);",
            "vec![",
            "assert ",
            "..",
            "=",
            "?",
            ",",
            ";",
            ":",
            "\\",
            "\0",
            "ñ",
            "“",
            "0x",
            "1e",
            "1.",
            "0'",
            "'a:",
            "'a: loop ",
            "'a: loop ',",
            "break 'a ",
            "break 'a b',",
            "&'a ",
            "r#",
            "r#\"",
            "test \"a\" {",
            "needs a(",
            "use a::{",
            "pub ",
            "requires ",
            "not ",
            "and ",
            "in ",
            "for ",
            "\r",
            "\n",
            "$ ",
            "x as ",
            "{ (",
            "(1, ",
            "a = ",
            "a < b ",
            "a\n(",
            "f\"{a:",
            "f\"{{",
            "f\"}",
            "f\"\"\"\n {",
            "if let ",
            "while let ",
            "try ",
            "break ",
            "!",
        ];
        let start = Instant::now();
        for piece in pieces {
            sound(&piece.repeat(20_000));
            sound(&format!("fn f() {{ {} }}\nlet x = 1;", piece.repeat(300)));
            for other in pieces {
                sound(&[piece, other].concat().repeat(3));
                sound(&format!("let a = {piece} b {other};\nlet c = 1;\n"));
            }
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
    });
}

/// The same numbers in every run
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

#[test]
fn broken_programs_never_break_the_parser() {
    program(SAMPLE);
    on_small_stack(|| {
        let ends: Vec<usize> = SAMPLE.char_indices().map(|(i, _)| i).collect();
        for end in ends.iter().step_by(3) {
            sound(&SAMPLE[..*end]);
            sound(&SAMPLE[*end..]);
        }
        let mut dice = Dice(0x2545F4914F6CDD1D);
        let odd = [
            "{", "}", "(", ")", "[", "]", "\"", "'", "`", ";", ",", ":", "::", "|", "=>", "..", "f\"", "{{", "\\", "#", "/*", "é", "🙂",
            "\n", "let", "fn", "1e", "\"\"\"", "", " ",
        ];
        for _ in 0..4000 {
            let mut text = SAMPLE.to_string();
            for _ in 0..1 + dice.roll(4) {
                let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
                let at = dice.roll(ends.len());
                let to = (at + dice.roll(8)).min(ends.len() - 1);
                let (from, to) = (ends[at], ends[to]);
                match dice.roll(3) {
                    0 => text.replace_range(from..to, ""),
                    1 => text.replace_range(from..to, odd[dice.roll(odd.len())]),
                    _ => {
                        let part = text[from..to].to_string();
                        let into = ends[dice.roll(ends.len())];
                        text.insert_str(into, &part);
                    }
                }
            }
            sound(&text);
        }
    });
}

/// One wrong character gives few messages: the parser finds its way back.
#[test]
fn one_mistake_gives_few_messages() {
    let mut worst = vec![];
    let ends: Vec<usize> = SAMPLE.char_indices().map(|(i, _)| i).collect();
    for w in ends.windows(2).filter(|w| "(){}[];,:=.".contains(&SAMPLE[w[0]..w[1]])) {
        let text = SAMPLE[..w[0]].to_string() + &SAMPLE[w[1]..];
        if let Err(found) = parse(&text) {
            worst.push((found.len(), w[0], found.iter().map(|e| e.render(&text)).collect::<Vec<_>>().join("\n")));
        }
    }
    worst.sort_by_key(|w| std::cmp::Reverse(w.0));
    let total: usize = worst.iter().map(|w| w.0).sum();
    let average = total as f64 / worst.len() as f64;
    println!("{} broken programs, {average:.3} messages each, most {}", worst.len(), worst[0].0);
    assert!(worst[0].0 <= 3 && average < 1.05, "{average} {}\n{}", worst[0].1, worst[0].2);
}

#[test]
fn time_grows_with_the_length() {
    // Without the last line, which is the value of the program
    let part = SAMPLE.trim_end().rsplit_once('\n').unwrap().0.to_string() + "\n";
    let time = |n: usize, times: usize| {
        let text = part.repeat(n);
        let once = |_| {
            let start = Instant::now();
            assert!(parse(&text).is_ok());
            start.elapsed()
        };
        (0..times).map(once).min().unwrap().as_secs_f64() / n as f64
    };
    // Other programs only add time, so the best of all rounds is the nearest to the truth, for both lengths.
    let (mut small, mut large) = (f64::INFINITY, f64::INFINITY);
    for _ in 0..10 {
        small = small.min(time(20, 25));
        large = large.min(time(320, 3));
        println!("{:.1} MB/s", part.len() as f64 / large / 1e6);
        if large < small * 3.0 {
            return;
        }
    }
    panic!("16 times the length took {:.1} times as long for each part", large / small);
}
