//! What is accepted by habit is the same tree as the plain form.
use super::{errors, program, show, shown};
use tanda_core::ast::*;

fn same(cases: &[(&str, &str)]) {
    for (habit, plain) in cases {
        assert_eq!(shown(habit), shown(plain), "{habit}");
    }
}

#[test]
fn main_is_called_when_nothing_else_runs() {
    assert_eq!(shown("fn main() { print(1) }"), "main()");
    assert_eq!(shown("fn main() { print(1) }\nmain();"), "main();");
    assert_eq!(shown("fn main(a: Int) { }"), "");
    assert_eq!(shown("fn other() { }"), "");
}

#[test]
fn pub_and_use_and_attributes_are_ignored() {
    let p = program(
        "#!/usr/bin/env tanda\n#![allow(dead_code)]\nuse std::fs;\nuse std::{io::{self, Read}, collections::HashMap};\nuse a::b\n\
         #[derive(Debug)] pub struct A { pub a: i32, pub(crate) b: String }\npub(crate) fn f() {}\npub enum E { X }\npub const C: i64 = 1;",
    );
    assert_eq!((p.structs[0].fields.len(), p.funcs.len(), p.enums.len(), p.consts.len()), (2, 1, 1, 1));
    assert!(p.main.stmts.is_empty() && p.main.tail.is_none());
}

#[test]
fn a_type_of_the_program_is_no_habit() {
    let p = program("struct Box<T> { it: T fn new(it: T) -> Box<T> { Box { it } } }\nBox::new(1)");
    assert!(matches!(&p.funcs[0].result.as_ref().unwrap().kind, TypeKind::Name(name, args) if name == "Box" && args.len() == 1));
    assert!(shown("struct Box { n: Int }\nBox::new(1)").contains("Box::new"));
}

#[test]
fn names_of_types() {
    let cases = [
        ("i32", "Int"),
        ("i64", "Int"),
        ("u32", "Int"),
        ("u64", "Int"),
        ("usize", "Int"),
        ("isize", "Int"),
        ("u8", "Int"),
        ("int", "Int"),
        ("f32", "Float"),
        ("f64", "Float"),
        ("float", "Float"),
        ("bool", "Bool"),
        ("String", "Str"),
        ("&str", "Str"),
        ("str", "Str"),
        ("string", "Str"),
        ("&'static str", "Str"),
        ("&mut String", "Str"),
        ("Vec<i32>", "[Int]"),
        ("&[String]", "[Str]"),
        ("Vec<Vec<u8>>", "[[Int]]"),
        ("[i32; 3]", "[Int]"),
        ("Vec", "[_]"),
        ("HashMap<String, Vec<i64>>", "map{Str: [Int]}"),
        ("BTreeMap<str, _>", "map{Str: _}"),
        ("std::collections::HashMap<int, int>", "map{Int: Int}"),
        ("{string: int}", "map{Str: Int}"),
        ("Option<&str>", "Option<Str>"),
        ("impl Fn(i32) -> bool", "fn(Int) -> Bool"),
        ("&dyn Fn(i32)", "fn(Int) -> ()"),
        ("Result<(), Box<dyn std::error::Error>>", "Result<(), Str>"),
    ];
    for (habit, plain) in cases {
        let p = program(&format!("fn f(x: {habit}) -> {habit} {{ x }}"));
        assert_eq!(show::ty(&p.funcs[0].params[0].1), plain, "{habit}");
        assert_eq!(show::ty(p.funcs[0].result.as_ref().unwrap()), plain, "{habit}");
        assert_eq!(shown(&format!("let x: {habit} = y;")), format!("let x: {plain} = y;"));
    }
}

#[test]
fn marks_are_dropped() {
    same(&[
        ("f(&x, &mut y, *z, &&w)", "f(x, y, z, w)"),
        ("*x += 1", "x += 1"),
        ("*count.a = 2", "count.a = 2"),
        ("xs.filter(|&x| *x > 0)", "xs.filter(|x| x > 0)"),
        ("xs.map(|&(a, b)| a)", "xs.map(|(a, b)| a)"),
        ("let (mut a, b) = c;", "let mut (a, b) = c;"),
        ("for &x in &xs { }", "for x in xs { }"),
        ("for mut x in xs { }", "for x in xs { }"),
        ("match &x { Some(ref y) => y, &None => z }", "match x { Some(y) => y, None => z }"),
        ("a * *b", "a * b"),
        ("f(move |x| x)", "f(|x| x)"),
    ]);
    let p = program("fn f(mut x: Int, &y: Int) { }");
    assert_eq!(p.funcs[0].params.iter().map(|(n, _)| &n.text[..]).collect::<Vec<_>>(), ["x", "y"]);
}

#[test]
fn print_and_format() {
    same(&[
        ("println!(\"a\")", "print(\"a\")"),
        ("println!()", "print(\"\")"),
        ("print!(\"{} {x}\", y)", "print(f\"{y} {x}\")"),
        ("println!(\"{} {x}\", y);", "print(f\"{y} {x}\");"),
        ("eprintln!(\"{0}\", a.b())", "print(f\"{a.b()}\")"),
        ("println!(\"{:?} {:#?} {x:?}\", a, b)", "print(f\"{a} {b} {x}\")"),
        ("println!(\"{:>8} {:.2} {n:05}\", a, b, n = c + 1)", "print(f\"{a:>8} {b:.2} {c + 1:05}\")"),
        ("println!(\"{{}} {}\", a,)", "print(f\"{{}} {a}\")"),
        ("println!(\"{x.name}: {f(1)}\")", "print(f\"{x.name}: {f(1)}\")"),
        ("println!(x)", "print(x)"),
        ("println!(f\"{x}\")", "print(f\"{x}\")"),
        ("let s = format!(\"{}-{}\", a, b);", "let s = f\"{a}-{b}\";"),
        ("format!(r#\"\"{}\"\"#, a)", "f\"\\\"{a}\\\"\""),
        ("format!(\"{}\", format!(\"{}\", a))", "f\"{f\"{a}\"}\""),
        ("format!(\"x\")", "\"x\""),
        ("f\"{format!(\\\"{}\\\", a)}\"", "f\"{f\"{a}\"}\""),
    ]);
    // A value that is shown twice is still found out once.
    assert_eq!(shown("format!(\"{0} {0} {}\", a())"), "{let 0' = a(); f(0', \" \", 0', \" \", 0')}");
}

#[test]
fn other_macros() {
    same(&[
        ("vec![]", "[]"),
        ("vec![1, 2,]", "[1, 2]"),
        ("vec!(1)", "[1]"),
        ("assert!(a > 1)", "assert a > 1"),
        ("assert!(a, \"x {}\", b);", "assert a, f\"x {b}\";"),
        ("assert_eq!(a, b)", "assert a == b"),
        ("assert_eq!(a, b, \"no\");", "assert a == b, \"no\";"),
        ("assert_eq!(a + 1, b || c)", "assert ((a + 1) == (b || c))"),
        ("assert_ne!(a, b,)", "assert a != b"),
        ("assert(a)", "assert a"),
        ("assert !a.b()", "assert (!(a.b()))"),
        ("assert !(a) || b", "assert ((!a) || b)"),
        ("assert\n!(a), \"no\"", "assert (!a), \"no\""),
        ("a\n!(b)", "a\n!b"),
        ("print\n!(b)", "print\n!b"),
        ("assert(a, \"no\")", "assert a, \"no\""),
        ("panic!(\"no {}\", x)", "fail(f\"no {x}\")"),
        ("panic!(\"no\");", "fail(\"no\");"),
        ("matches!(x, Some(1) | None)", "match x { Some(1) | None => true, _ => false }"),
    ]);
    // Apart, the `!` is no part of the name, and nothing may lose it.
    for source in ["print !(a)", "f(format !(a))", "ready !(a)", "vec !{ a }", "'a: loop { print !('a') }", "while let x = vec ![a] { }"] {
        let errors = errors(source);
        assert!(!errors.contains("macro") && !errors.contains("without `!`"), "{source}: {errors}");
    }
    assert_eq!(shown("vec![0; n]"), "(0..n).map(|_| 0)");
    assert_eq!(shown("[f(x); 2]"), "{let 0' = f(x); (0..2).map(|_| 0')}");
}

#[test]
fn conversions_that_do_nothing() {
    same(&[
        ("\"x\".to_string()", "\"x\""),
        ("x.to_string()", "f\"{x}\""),
        ("\"x\".into()", "\"x\""),
        ("a.b.into()", "a.b"),
        ("String::from(\"x\")", "\"x\""),
        ("Box::new(f(1))", "f(1)"),
        ("String::new() + a", "\"\" + a"),
        ("Vec::new()", "[]"),
        ("Vec::<i32>::new()", "[]"),
        ("HashMap::new()", "{:}"),
        ("std::collections::BTreeMap::new()", "{:}"),
        ("i64::MAX - 1", "9223372036854775807 - 1"),
        ("std::cmp::max(a, b)", "max(a, b)"),
        ("fs::write(a, b)", "write(a, b)"),
        ("[1u64, 2i32, 3usize, 1_u8]", "[1, 2, 3, 1]"),
        ("[1f64, 1.5f32]", "[1.0, 1.5]"),
    ]);
    assert_eq!(shown("enum shape { a }\nshape::a"), "shape::a");
    // A function of the program with that name wins.
    assert_eq!(shown("fn into(x: Int) -> Int { x }\n1.into()"), "1.into()");
}

#[test]
fn python() {
    same(&[
        ("a and b or not c", "a && b || !c"),
        ("not a == b", "!(a == b)"),
        ("not a.b() and c", "!a.b() && c"),
        ("[True, False]", "[true, false]"),
        ("match x { True => 1, False => 2 }", "match x { true => 1, false => 2 }"),
        ("# a comment\na\n  # another\nb  # and one more", "a\nb"),
        ("['a', 'it\\'s']", "[\"a\", \"it's\"]"),
        ("f'{a} b'", "f\"{a} b\""),
        ("'''\n  a\n  '''", "\"a\n\""),
        ("xs[1:3]", "xs[1..3]"),
        ("[xs[:2], xs[2:]]", "[xs[..2], xs[2..]]"),
        ("for k, v in m { }", "for (k, v) in m { }"),
    ]);
}

#[test]
fn braces_with_nothing_are_a_map_where_a_value_is_needed() {
    same(&[
        ("let mut m = {};", "let mut m = {:};"),
        ("m[k] = {}", "m[k] = {:}"),
        ("f({}, [{}, {}], {a: {}, b: {}})", "f({:}, [{:}, {:}], {a: {:}, b: {:}})"),
        ("{\"a\": {}}", "{\"a\": {:}}"),
        ("m == {}", "m == {:}"),
    ]);
    assert_eq!(shown("match x { 1 => {}, _ => {} }"), "match x {1 => {}, _ => {}}");
    assert_eq!(shown("xs.each(|x| {})"), "xs.each(|x| {})");
    assert_eq!(shown("if a {} else {}"), "if a {} else {}");
}

#[test]
fn ranges_may_be_open_in_an_index() {
    assert_eq!(shown("xs[2..]"), "xs[(2..MAX)]");
    assert_eq!(shown("xs[..2]"), "xs[(0..2)]");
    assert_eq!(shown("xs[..=2]"), "xs[(0..=2)]");
    assert_eq!(shown("xs[..]"), "xs[(0..MAX)]");
    assert_eq!(shown("xs[a + 1..][0]"), "xs[((a + 1)..MAX)][0]");
    assert_eq!(shown("xs[-3..]"), "xs[((-3)..MAX)]");
}

#[test]
fn commas_and_semicolons_too_many() {
    same(&[
        ("f(a, b,)", "f(a, b)"),
        ("[a,, b,]", "[a, b]"),
        ("{a: 1,}", "{a: 1}"),
        ("{\"a\": 1,}", "{\"a\": 1}"),
        ("if a { b; };; c;", "if a { b; } c;"),
        ("match a { 1 => b;\n _ => { c }, }", "match a { 1 => b, _ => { c } }"),
        ("if a { 1 }; else { 2 }", "if a { 1 } else { 2 }"),
        ("|a, b,| a", "|a, b| a"),
    ]);
    let p = program("struct A { a: Int; b: Int, };\nenum E { X, Y, };\nfn f(a: Int,) {};");
    assert_eq!((p.structs[0].fields.len(), p.enums[0].variants.len(), p.funcs[0].params.len()), (2, 2, 1));
}

#[test]
fn rust_that_has_an_equal_here() {
    assert_eq!(shown("let Some(x) = f() else { return };"), "let x = match f() {Some<x> => x, _ => {return}};");
    assert_eq!(shown("let Ok(_) = f() else { fail(\"no\") };"), "let _ = match f() {Ok<_> => (), _ => {fail(\"no\")}};");
    assert_eq!(shown("(a, b.c) = (b.c, a);"), "{let (0', 1',) = (b.c, a,); (a = 0'); (b.c = 1');};");
    assert_eq!(shown("_ = f();"), "{f();};");
    assert_eq!(shown("|x: i32| -> i32 { x }"), "|x: Int| {let 0': Int = {x}; 0'}");
    // Functions in functions are functions of the program.
    let p = program("fn main() { fn helper() -> i32 { 1 } let x = helper(); }");
    assert_eq!(p.funcs.iter().map(|f| &f.name.text[..]).collect::<Vec<_>>(), ["helper", "main"]);
    assert!(matches!(p.funcs[1].body.stmts[..], [Stmt::Let { .. }]));
}

/// Whole programs as an agent types them
#[test]
fn programs_by_habit() {
    let rust = r##"
use std::collections::HashMap;
use std::fs;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry { pub name: String, pub size: u64, pub tags: Vec<String> }

#[derive(Debug)]
pub enum Kind { Small, Large(u64) }

/// Finds the kind.
pub fn kind(entry: &Entry, limit: u64) -> Kind {
    if entry.size > limit { Kind::Large(entry.size) } else { Kind::Small }
}

fn count(words: &[&str]) -> HashMap<String, usize> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for word in words.iter() {
        let n = counts.get(*word).unwrap_or(0);
        counts.insert(word.to_string(), n + 1);
    }
    return counts;
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let entries: Vec<Entry> = vec![
        Entry { name: "a".to_string(), size: 10u64, tags: vec![] },
        Entry { name: String::from("b"), size: 2_000, tags: vec!["x".into(); 2] },
    ];
    let total: u64 = entries.iter().map(|e| e.size).sum();
    let big = entries.iter().filter(|e| matches!(kind(e, 100), Kind::Large(_))).collect::<Vec<_>>();
    for (i, e) in entries.iter().enumerate() {
        println!("{:>3}: {} ({:?}) of {total}", i + 1, e.name, kind(&e, 100));
    }
    let Some(first) = big.first() else { panic!("nothing big in {}", entries.len()); };
    match first.size {
        0 => println!("empty"),
        n if n % 2 == 0 => { println!("even {n}"); }
        _ => (),
    };
    assert_eq!(count(&["a", "b", "a"]).len(), 2, "wrong count");
    fs::write("out.txt", format!("{}\n", first.name))?;
    Ok(())
}
"##;
    let p = program(rust);
    assert_eq!((p.structs.len(), p.enums.len(), p.funcs.len()), (1, 1, 3));
    assert_eq!(show::body(&p.main), "main()");

    let python = r##"
# Which files are large?
let total = 0
let mut names = []
for path in files("src/**/*.py") {
    if path.size > 100 and not path.dir or path.name == 'x' {
        names.append(path.name)  # keep it
    } else if path.name.endswith('.md') {
        continue
    } elif_(1)
}
let short = names[:10]
let last = names[-1]
let text = f'{len(names)} files: {", ".join(names)}'
print(text)
{'names': short, 'last': last, "ok": True}
"##;
    let p = program(python);
    assert_eq!(p.main.stmts.len(), 7);
    assert!(matches!(p.main.tail.unwrap().kind, ExprKind::Map(m) if m.len() == 3));
}
