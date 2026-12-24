//! The formatter: how a program looks after it, and that it still is the same program.
//!
//! `PROGRAMS=1000000 SEED=1 cargo test --release -p tanda-syntax --test format random` tries more of them.
mod make;

use make::{Dice, Make};
use std::path::{Path, PathBuf};
use tanda_core::{ast::Program, Span};
use tanda_syntax::{format, parse, walk};

fn tree(source: &str) -> Program {
    let mut program = parse(source).unwrap_or_else(|e| panic!("{}\n{source}", e[0].render(source)));
    walk::move_spans(&mut program, &|_| Span::default());
    program
}

/// Everything that has to be true of a program that can be read. Gives its new form.
fn sound(source: &str) -> String {
    let new = format(source).unwrap_or_else(|e| panic!("{}\n{source}", e[0].render(source)));
    assert!(tree(source) == tree(&new), "another program\n{source}\n=====\n{new}");
    let again = format(&new).unwrap();
    assert!(again == new, "the second time is different\n{source}\n=====\n{new}\n=====\n{again}");
    // With all letters in their order the comments are the same too.
    let letters = |s: &str| s.chars().filter(|c| !c.is_whitespace() && *c != '\u{feff}').collect::<String>();
    assert_eq!(letters(source), letters(&new), "a letter was lost\n{source}");
    new
}

fn becomes(source: &str, expected: &str) {
    assert_eq!(sound(source), expected, "{source}");
}

#[test]
fn spaces() {
    for (source, expected) in [
        ("let x=1+2*-3;", "let x = 1 + 2 * -3;"),
        ("let   mut  xs:[Int]=[ 1,2 , 3 ];", "let mut xs: [Int] = [1, 2, 3];"),
        ("xs . map ( |x|x+1 ) [ 0 ] ?", "xs.map(|x| x + 1)[0]?"),
        ("f( a,b )(c)", "f(a, b)(c)"),
        ("if(a||b){1}else{(2)}", "if (a || b) { 1 } else { (2) }"),
        ("{ name : 1 , ..base }", "{name: 1, ..base}"),
        ("Row{name:1}", "Row { name: 1 }"),
        ("let m={ : };f({ })", "let m = {:}; f({})"),
        ("{\"a\" :1}", "{\"a\": 1}"),
        ("let t:{Str:Int}=x", "let t: {Str: Int} = x"),
        ("struct Row{name:Str,tags:Option < [Str] >}", "struct Row { name: Str, tags: Option<[Str]> }"),
        ("enum S{A( Float ),B}", "enum S { A(Float), B }"),
        ("fn f( x:Int )->fn( Int )->Int{|y|x- y}", "fn f(x: Int) -> fn(Int) -> Int { |y| x - y }"),
        ("t . json :: < Row > ( )", "t.json::<Row>()"),
        ("let x:Vec<Int>= y", "let x: Vec<Int>= y"),
        ("s[ 1 .. 3 ]+s[ .. 2 ]+s[2 ..]+s[1 : 3]", "s[1..3] + s[..2] + s[2..] + s[1:3]"),
        ("match n{1 ..= 9=>1,10 .. =>2,_ if n< - 1=>3,_=>4}", "match n { 1..=9 => 1, 10.. => 2, _ if n < -1 => 3, _ => 4 }"),
        ("match r{Row{name,..}=>1,{ name }=>2}", "match r { Row { name, .. } => 1, {name} => 2 }"),
        ("match s{S :: A(r)|S::B=>! r}", "match s { S::A(r) | S::B => !r }"),
        ("(1 .0,t.0 .1,1 .max(2))", "(1 .0, t.0.1, 1.max(2))"),
        ("not a and b==c", "not a and b == c"),
        ("println ! (\"{}\",x) ;", "println!(\"{}\", x);"),
        ("vec ! [ 1;3 ]", "vec![1; 3]"),
        ("fn f(x:&'static str,y:& mut i64){}", "fn f(x: &'static str, y: &mut i64) {}"),
        ("||1", "|| 1"),
        ("| |1", "| | 1"),
        ("& & a", "& &a"),
        ("needs write (\"a\"),exec( \"git\" )", "needs write(\"a\"), exec(\"git\")"),
        ("a=- 1;b+=2;c&&! d", "a = -1; b += 2; c && !d"),
        ("f(/* one */1 /* two */ , 2)// three", "f(/* one */ 1 /* two */, 2) // three"),
        ("f\"{ x+1 :>3} {y}\"+r#\"a  b\"#", "f\"{ x+1 :>3} {y}\" + r#\"a  b\"#"),
        ("use std :: fs :: { self , File } ;", "use std::fs::{self, File};"),
        ("assert(x>0),\"no\"", "assert (x > 0), \"no\""),
        ("return-1", "return -1"),
    ] {
        becomes(source, &format!("{expected}\n"));
    }
}

#[test]
fn lines() {
    becomes("", "");
    becomes("\n\n  // only this \n\n", "// only this\n");
    becomes("let a = 1;\n\n\n\nlet b = 2;   ", "let a = 1;\n\nlet b = 2;\n");
    becomes("fn f() {\n\n\n1\n\n}", "fn f() {\n  1\n}\n");
    becomes("\u{feff}let a=1;\r\n// x \r\na\r\n", "\u{feff}let a = 1;\r\n// x\r\na\r\n");
    becomes("\n\"a\r\nb\"\n+1\r\n", "\"a\r\nb\"\n  + 1\n");
    becomes(
        "#[derive(Debug)] struct A { x: Int }\n#[allow(x)]\nfn f() {}",
        "#[derive(Debug)] struct A { x: Int }\n#[allow(x)]\nfn f() {}\n",
    );
}

#[test]
fn indentation() {
    becomes(
        r#"
fn big(rows: [Row], min: Int) -> [Row]
requires min >= 0,
min < 10
        ensures result.len() > 0
{
    // the large ones
rows
.filter(|r| {
let x = r.size;   // its size
x >= min
})
      .sort_by(|r| -r.size)
// the end
}
let total =
a
+ b;
let r = {
name: 1,
..base
};
if a
&& b {
f(1, |x| {
x
}, [
1,
2,
]);
} else if c {
match x {
A(x)
| B(x) => x,
C =>
3,
}
}
write("a", """
      raw   text
  """);
assert a == b,
"no"
"#,
        r#"fn big(rows: [Row], min: Int) -> [Row]
  requires min >= 0,
  min < 10
  ensures result.len() > 0
{
  // the large ones
  rows
    .filter(|r| {
      let x = r.size; // its size
      x >= min
    })
    .sort_by(|r| -r.size)
  // the end
}
let total =
  a
  + b;
let r = {
  name: 1,
  ..base
};
if a
  && b {
  f(1, |x| {
    x
  }, [
    1,
    2,
  ]);
} else if c {
  match x {
    A(x)
    | B(x) => x,
    C =>
      3,
  }
}
write("a", """
      raw   text
  """);
assert a == b,
  "no"
"#,
    );
}

#[test]
fn a_program_with_a_mistake_is_refused_with_its_messages() {
    for source in ["let x = ;", "f(", "\"abc", "a ^ b"] {
        assert_eq!(format(source).unwrap_err(), parse(source).unwrap_err(), "{source}");
    }
}

// ---- every program of the repository ----

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        if path.is_dir() {
            if !name.starts_with('.') && !matches!(&name[..], "target" | "node_modules" | "dist") {
                files(&path, out);
            }
        } else if [".tanda", ".md", ".mdx", ".txt", ".rs"].iter().any(|end| name.ends_with(end)) {
            out.push(path);
        }
    }
}

/// Whatever could be a program in a file: the file itself, its blocks of code, its cases, and the texts in the tests of the language
fn programs(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    let text = text.replace("\r\n", "\n");
    match path.extension().and_then(|e| e.to_str()) {
        Some("tanda") => vec![text],
        Some("md" | "mdx") => {
            let blocks = text.split("```").skip(1).step_by(2).filter_map(|b| b.split_once('\n'));
            blocks.filter(|(head, _)| head.starts_with("tanda") || head.starts_with("rust")).map(|(_, code)| code.to_string()).collect()
        }
        Some("txt") => text.split("\n=== ").filter_map(|c| c.split_once('\n')?.1.split_once("\n--- ")).map(|c| c.0.to_string()).collect(),
        _ => {
            let plain = |t: &str| t.replace("\\n", "\n").replace("\\\"", "\"").replace("\\\\", "\\");
            let long = text.split("r#\"").skip(1).filter_map(|t| t.split_once("\"#")).map(|t| t.0.to_string());
            let short = text.lines().filter_map(|l| l.trim().trim_end_matches(',').strip_prefix('"')?.strip_suffix('"').map(plain));
            long.chain(short).collect()
        }
    }
}

fn all_programs() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = vec![];
    files(&root, &mut paths);
    paths.sort();
    paths.into_iter().flat_map(|p| programs(&p).into_iter().map(move |t| (p.clone(), t)).collect::<Vec<_>>()).collect()
}

#[test]
fn every_program_of_the_repository() {
    let (mut good, mut own) = (0, 0);
    for (path, text) in all_programs() {
        let is_file = path.extension().is_some_and(|e| e == "tanda");
        if parse(&text).is_err() {
            assert!(!is_file, "{} cannot be read", path.display());
            continue;
        }
        sound(&text);
        good += 1;
        own += usize::from(is_file);
    }
    println!("{good} programs, {own} of them files");
    assert!(good > 400 && own > 20, "{good} {own}");
}

// ---- random programs ----

fn number(name: &str, or: u64) -> u64 {
    std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or)
}

#[test]
fn random_programs() {
    let (count, seed) = (number("PROGRAMS", 4000), number("SEED", 1));
    let work = move |part: u64| {
        let mut read = 0;
        for n in (0..count).filter(|n| n % 4 == part) {
            let source = Make::new(seed * 1_000_003 + n + 1).source();
            if parse(&source).is_ok() {
                read += 1;
                sound(&source);
            }
        }
        read
    };
    let threads: Vec<_> = (0..4).map(|part| std::thread::Builder::new().stack_size(64 << 20).spawn(move || work(part)).unwrap()).collect();
    let read: u64 = threads.into_iter().map(|t| t.join().unwrap()).sum();
    println!("{read} of {count} programs could be read");
    assert!(read * 2 > count, "only {read} of {count} are programs");
}

/// Good programs with other spaces, or with a piece gone or moved: what still can be read has to stay the same.
#[test]
fn random_changes() {
    let all: Vec<String> = all_programs().into_iter().map(|p| p.1).filter(|t| t.len() < 3000 && parse(t).is_ok()).collect();
    let mut dice = Dice::new(number("SEED", 1));
    let mut read = 0;
    for _ in 0..number("ROUNDS", 4) {
        for text in &all {
            let mut text = text.clone();
            for _ in 0..1 + dice.roll(6) {
                let places: Vec<usize> = text.char_indices().map(|c| c.0).collect();
                if places.is_empty() {
                    break;
                }
                let first = dice.roll(places.len());
                let (at, to) = (places[first], places[(first + dice.roll(6)).min(places.len() - 1)]);
                let signs = [" ", "\n", "\t", "\n\n", "/**/", " // x\n", ";", ",", "\r\n", "&", "-", ".0", " .0"];
                match dice.roll(3) {
                    0 => text.replace_range(at..to, ""),
                    1 => text.insert_str(at, signs[dice.roll(signs.len())]),
                    _ => {
                        let part = text[at..to].to_string();
                        text.insert_str(places[dice.roll(places.len())], &part);
                    }
                }
            }
            if parse(&text).is_ok() {
                read += 1;
                sound(&text);
            }
        }
    }
    println!("{read} programs with changes could be read");
    assert!(read > 300, "{read}");
}
