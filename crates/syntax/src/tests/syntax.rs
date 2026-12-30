//! Sections 1, 2 and 4 of the SPEC.
use super::{errors, parse, program, show, shown};
use tanda_core::ast::*;

fn check(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        assert_eq!(&shown(source), expected, "{source}");
    }
}

#[test]
fn a_program_has_declarations_in_any_order() {
    let p = program(include_str!("sample.tanda"));
    assert_eq!(p.needs.iter().map(|n| (&n.kind.text[..], n.args.len())).collect::<Vec<_>>(), [("write", 2), ("exec", 2), ("net", 1)]);
    assert_eq!((p.consts.len(), p.structs.len(), p.enums.len(), p.funcs.len(), p.tests.len()), (2, 2, 1, 8, 1));
    assert_eq!(
        p.classes.iter().map(|c| (&c.name.text[..], c.is_abstract, c.methods.len())).collect::<Vec<_>>(),
        [("Base", true, 2), ("Item", false, 2)]
    );
    let big = &p.funcs[0];
    assert_eq!((big.requires.len(), big.ensures.len()), (2, 1));
    assert_eq!(show::expr(&big.ensures[0]), "result.all(|r| (r.size >= min))");
    assert_eq!(show::ty(big.result.as_ref().unwrap()), "[Row]");
    assert_eq!(p.enums[0].variants[1].1.len(), 2);
    assert_eq!(p.tests[0].name, "ñandú: areas");
    assert!(matches!(p.main.tail.unwrap().kind, ExprKind::Record { .. }));
}

#[test]
fn operators_bind_as_in_rust() {
    check(&[
        ("1 + 2 * 3 - 4", "((1 + (2 * 3)) - 4)"),
        ("a || b && c == d + 1", "(a || (b && (c == (d + 1))))"),
        ("-x.abs() * !y", "((-x.abs()) * (!y))"),
        ("a - -b", "(a - (-b))"),
        ("0..n + 1", "(0..(n + 1))"),
        ("a..=b || c", "(a..=(b || c))"),
        ("x = y = 1", "(x = (y = 1))"),
        ("x.a[0] += 1 + 2", "(x.a[0] += (1 + 2))"),
        ("(1 + 2) * 3 % 4", "(((1 + 2) * 3) % 4)"),
        ("f(1)(2)[3].a.0.1?", "f(1)(2)[3].a.0.1?"),
        ("return a + b", "return (a + b)"),
        ("|x| x + 1 == 2", "|x| ((x + 1) == 2)"),
        ("|x| y += x", "|x| (y += x)"),
        ("a < b && b < c", "((a < b) && (b < c))"),
        ("-9223372036854775808", "-9223372036854775808"),
        ("- 5", "(-5)"),
    ]);
}

#[test]
fn numbers() {
    check(&[
        ("[1_000, 0xff, 0b101, 0o17, 0XFF]", "[1000, 255, 5, 15, 255]"),
        ("[1.5, 1e9, 1.5e-3, 2E+2, 1_0.2_5]", "[1.5, 1000000000.0, 0.0015, 200.0, 10.25]"),
        ("1.max(2)", "1.max(2)"),
        ("1..5", "(1..5)"),
        ("1.5.floor()", "1.5.floor()"),
        ("t.0.1.2", "t.0.1.2"),
        ("9223372036854775806", "9223372036854775806"),
    ]);
    assert!(errors("9223372036854775808").starts_with("P005 1:1"));
    assert!(errors("99999999999999999999").starts_with("P005 1:1"));
    assert!(errors("-9223372036854775809").starts_with("P005 1:2"));
    assert!(errors("12kb").contains("`12kb` is not a number"));
    assert!(errors("0x").contains("is not a number"));
    assert!(errors("1e999").contains("too large"));
}

#[test]
fn texts() {
    check(&[
        (r#""a\n\t\\\"\'\u{1F600}\x41\u00e9\ud83d\ude00\0""#, r#""a\n\t\\\"'😀Aé😀\0""#),
        ("\"two\nlines\"", "\"two\\nlines\""),
        ("\"windows\r\nlines\"", "\"windows\\nlines\""),
        ("\"go \\\n     on\"", "\"go on\""),
        (r#"r"\d+\s""#, r#""\\d+\\s""#),
        (r###"r#"a "b" \"# "###, r#""a \"b\" \\""#),
        (r####"r##"a "# b"## "####, r##""a \"# b""##),
        ("'it is \"so\"'", "\"it is \\\"so\\\"\""),
        ("\"{name}\"", "\"{name}\""),
        ("\"\"", "\"\""),
        ("[\"\", '']", "[\"\", \"\"]"),
    ]);
}

/// The texts in the line of a label mean the same in both kinds of quotes.
#[test]
fn texts_beside_a_label() {
    let words = ["if", "and", "or", "in", "else", "as", "is", "requires", "x", ",", " ", "f", " if ", "{", "}", "if x", "a: b"];
    let ways = [
        "'a: for c in [A, B] { break 'a; }",
        "'a: for c in t.split(A) { if c == B { continue 'a } }",
        "'a: while f(A) { g(B) }",
        "loop { if c == A { break 'a } f(B) }",
    ];
    for way in ways {
        for a in words {
            for b in words {
                let with = |quote: &str| way.replace('A', &format!("{quote}{a}{quote}")).replace('B', &format!("{quote}{b}{quote}"));
                let (single, double) = (with("'"), with("\""));
                assert_eq!(shown(&single), shown(&double), "{single}");
            }
        }
    }
}

/// A label begins like a text in single quotes. Whatever was a text stays one.
#[test]
fn labels_and_texts_in_single_quotes() {
    check(&[
        ("'a:\n  while b { }", "'a: while b {}"),
        ("let x = 'a: loop { }", "let x = 'a: loop {};"),
        ("'a: for c in ['x', 'y'] { }", "'a: for c in [\"x\", \"y\"] {}"),
        ("'a: for c in t.split(',') { break 'a }", "'a: for c in t.split(\",\") {break 'a}"),
        ("'a: for c in t.split(',').zip(u.split(' ')) { }", "'a: for c in t.split(\",\").zip(u.split(\" \")) {}"),
        ("'a: for c in f(\"it's\") { }", "'a: for c in f(\"it's\") {}"),
        // `if` inside of a text is not the word between two texts.
        ("'a: for c in ['if'] { break 'a; }", "'a: for c in [\"if\"] {break 'a;}"),
        ("'a: for c in ['if', ','] { if s == 'if' { break 'a } }", "'a: for c in [\"if\", \",\"] {if (s == \"if\") {break 'a}}"),
        ("'a: for c in ['in', 'or', 'else'] { f(c) }", "'a: for c in [\"in\", \"or\", \"else\"] {f(c)}"),
        ("'a: loop { } // don't", "'a: loop {}"),
        ("'a: loop { 'b: loop { continue 'a } }", "'a: loop {'b: loop {continue 'a}}"),
        ("'a: loop { if b { break 'a } f('x') }", "'a: loop {if b {break 'a}; f(\"x\")}"),
        ("'_a1: loop { break '_a1 // it's over\n}", "'_a1: loop {break '_a1}"),
        ("loop { break\n'a' }", "loop {break; \"a\"}"),
        // Texts
        ("'a: for b'", "\"a: for b\""),
        ("f('a: loop', 'b')", "f(\"a: loop\", \"b\")"),
        ("['a: for x', 'b: while y', \"c\"]", "[\"a: for x\", \"b: while y\", \"c\"]"),
        ("{'a: loop {': 1}", "map{\"a: loop {\": 1}"),
        ("'a: loop' == b", "(\"a: loop\" == b)"),
        ("'a: loop' and'b'", "(\"a: loop\" && \"b\")"),
        ("['a: loop', not'b']", "[\"a: loop\", (!\"b\")]"),
        ("'a: loop' and b", "(\"a: loop\" && b)"),
        ("if x == 'a: loop' { 1 } else { 2 }", "if (x == \"a: loop\") {1} else {2}"),
        ("['a: loop', r'\\d', f'{b}', '''c''']", "[\"a: loop\", \"\\\\d\", f(b), \"c\"]"),
        // A special space, as copied text has it, is a space.
        ("['a: for b'\u{a0}, 'c']", "[\"a: for b\", \"c\"]"),
        ("['a: for b'\u{2028}\u{feff} , 'c']", "[\"a: for b\", \"c\"]"),
        ("'a: loop'\u{3000}== 'b'", "(\"a: loop\" == \"b\")"),
        ("'a: loop'\u{a0}and\u{3000}b", "(\"a: loop\" && b)"),
        ("'a: for x in [1] { print(x) } //'\u{a0}+ \"b\"", "(\"a: for x in [1] { print(x) } //\" + \"b\")"),
        ("print('a: for x in [1] { } //'\u{a0}\n)", "print(\"a: for x in [1] { } //\")"),
        ("'a:\u{a0}loop { break\u{a0}'a }", "'a: loop {break 'a}"),
        // As in Rust
        ("'a : loop { break 'a }", "'a: loop {break 'a}"),
        ("['a : loop', 'b']", "[\"a : loop\", \"b\"]"),
        ("'a: loop' # don't", "\"a: loop\""),
        ("'a: it\\'s for'", "\"a: it's for\""),
        ("f\"{m['a: loop']}\"", "f(m[\"a: loop\"])"),
        ("{'names': 'a'}", "map{\"names\": \"a\"}"),
    ]);
}

#[test]
fn long_texts_lose_their_indentation() {
    check(&[
        ("\"\"\"a\\n \"b\" c\"\"\"", "\"a\\\\n \\\"b\\\" c\""),
        ("\"\"\"\n    a\n      b\n\n    c\n    \"\"\"", "\"a\\n  b\\n\\nc\\n\""),
        // Up to the column of the closing quotes
        ("\"\"\"\n    a\n  \"\"\"", "\"  a\\n\""),
        ("\"\"\"\n  a\n      \"\"\"", "\"a\\n\""),
        // The closing quotes do not stand alone
        ("\"\"\"\n    a\n    b\"\"\"", "\"    a\\n    b\""),
        ("\"\"\"a\n    b\n    \"\"\"", "\"a\\nb\\n\""),
        ("\"\"\"\n\ta\n\t\tb\n\t\"\"\"", "\"a\\n\\tb\\n\""),
        ("\"\"\"\r\n  a\r\n  \"\"\"", "\"a\\n\""),
        ("\"\"\"\"\"\"", "\"\""),
        ("\"\"\"\n\"\"\"", "\"\""),
        ("\"\"\"say \"hi\"\"\"\"", "\"say \\\"hi\\\"\""),
        ("f\"\"\"\n    {a}\n      b {c}\n    d\n    \"\"\"", "f(a, \"\\n  b \", c, \"\\nd\\n\")"),
        ("f\"\"\"\n      x\n    {a}\n    \"\"\"", "f(\"  x\\n\", a, \"\\n\")"),
        ("f\"\"\"{{\"a\": {b}}}\"\"\"", "f(\"{\\\"a\\\": \", b, \"}\")"),
    ]);
}

#[test]
fn holes() {
    check(&[
        ("f\"{a} b {c.d(1)}\"", "f(a, \" b \", c.d(1))"),
        ("f\"{x:>8}{x:.2}{x:05}{x:}\"", "f(x:>8, x:.2, x:05, x)"),
        ("f\"{{{x}}}\"", "f(\"{\", x, \"}\")"),
        ("f\"plain {{}}\"", "\"plain {}\""),
        ("f\"{m[\"k\"]} {'q'}\"", "f(m[\"k\"], \" \", \"q\")"),
        ("f\"{xs.map(|x: Int| x)}\"", "f(xs.map(|x: Int| x))"),
        ("f\"{f\"{a}-{b:>3}\"}!\"", "f(f(a, \"-\", b:>3), \"!\")"),
        ("f\"{ {a: 1}.a } {Shape::Point}\"", "f(rec{a: 1}.a, \" \", Shape::Point)"),
        ("f\"{if a { 1 } else { 2 }:>3}\"", "f(if a {1} else {2}:>3)"),
        ("f\"\"", "\"\""),
        (r#"f"{m.get(\"k\")}\n""#, r#"f(m.get("k"), "\n")"#),
        ("rf\"\\d{x}\"", "f(\"\\\\d\", x)"),
    ]);
}

#[test]
fn braces_are_blocks_records_or_maps() {
    check(&[
        ("let a = {}", "let a = {:};"),
        ("a({ })", "a({:})"),
        ("{ }", "{}"),
        ("let a = {:}", "let a = {:};"),
        ("let a = { f(); 1 }", "let a = {f(); 1};"),
        ("{name: 1, size}", "rec{name: 1, size: size}"),
        ("{name, size}", "rec{name: name, size: size}"),
        ("{in: 1, match: 2,}", "rec{in: 1, match: 2}"),
        ("{a: 1, ..b}", "rec{a: 1 ..b}"),
        ("{\"a\": 1, \"b\": {\"c\": []}}", "map{\"a\": 1, \"b\": map{\"c\": []}}"),
        ("{(k): 1}", "map{k: 1}"),
        ("{(1, 2): 1, x: 2}", "map{(1, 2,): 1, x: 2}"),
        ("{1: 2, -1: 3}", "map{1: 2, (-1): 3}"),
        ("{true: 2}", "map{true: 2}"),
        ("{f\"{a}\": 2}", "map{f(a): 2}"),
        ("let a = { (1, 2).f(); 3 }", "let a = {(1, 2,).f(); 3};"),
        ("let a = { \"x\" }", "let a = {\"x\"};"),
        ("Row { name, size: 1 }", "Row{name: name, size: 1}"),
        ("xs.map(|x| {n: x})", "xs.map(|x| rec{n: x})"),
        ("if x == Name { 1 }", "if (x == Name) {1}"),
        ("for x in xs { f(x) }", "for x in xs {f(x)}"),
        ("if f(Row { a: 1 }) { 2 }", "if f(Row{a: 1}) {2}"),
        ("match x { _ => Row { a: 1 } }", "match x {_ => Row{a: 1}}"),
    ]);
}

#[test]
fn statements_end_at_a_semicolon_a_brace_or_a_line() {
    check(&[
        ("a; b", "a; b"),
        ("a; b;", "a; b;"),
        ("a\nb\nc", "a; b; c"),
        ("if a { 1 } b", "if a {1}; b"),
        ("if a { 1 }\n-b", "if a {1}; (-b)"),
        ("{ a } (b)", "{a}; b"),
        ("match a { _ => 1 }\n[1].len()", "match a {_ => 1}; [1].len()"),
        ("match a { _ => 1 }.abs()", "match a {_ => 1}.abs()"),
        ("if a { 1 } else { 2 } + 3", "(if a {1} else {2} + 3)"),
        ("try { a }?", "try {a}?"),
        ("let x = if a { 1 } else { 2 } let y = 3", "let x = if a {1} else {2}; let y = 3;"),
        ("a\n  .b()\n  .c()", "a.b().c()"),
        ("a\n+ b", "(a + b)"),
        (";;a;;b;;", "a; b;"),
        ("", ""),
        ("// only a comment", ""),
        ("a /* x /* y */ \n */ b", "a; b"),
    ]);
}

#[test]
fn control_flow() {
    check(&[
        ("if a { 1 } else if b { 2 } else { 3 }", "if a {1} else if b {2} else {3}"),
        ("if let Some(x) = f(y) { x } else { 0 }", "if let Some<x> = f(y) {x} else {0}"),
        ("while a < 3 { a += 1 }", "while (a < 3) {(a += 1)}"),
        ("while let Some(x) = f(y) { x }", "while let Some<x> = f(y) {x}"),
        ("while let (1 | 2, a) = xs.pop()? { } b", "while let (1 | 2, a,) = xs.pop()? {}; b"),
        ("while let Row { size, .. } = (Row { size: 1 }) { }", "while let Row{size: size ..} = Row{size: 1} {}"),
        ("loop { if a { break } continue }", "loop {if a {break}; continue}"),
        ("'out: for x in xs { break 'out; continue 'out }", "'out: for x in xs {break 'out; continue 'out}"),
        ("loop { break 5 }", "loop {break 5}"),
        ("loop { break a + 1; b }", "loop {break (a + 1); b}"),
        ("loop { break\n5 }", "loop {break; 5}"),
        ("loop { break -1 }", "loop {break (-1)}"),
        ("loop { break { a: 1 } }", "loop {break rec{a: 1}}"),
        ("'a: loop { loop { break 'a f(1) } }", "'a: loop {loop {break 'a f(1)}}"),
        ("'a: loop { break 'a 'x' }", "'a: loop {break 'a \"x\"}"),
        ("loop { break 'a: loop { break 'a 1 } }", "loop {break 'a: loop {break 'a 1}}"),
        ("loop { break 'a' + 'b c' }", "loop {break (\"a\" + \"b c\")}"),
        ("loop { while break { } }", "loop {while break {}}"),
        ("loop { match x { 1 => break 5, _ => break 'x, y' } }", "loop {match x {1 => break 5, _ => break \"x, y\"}}"),
        ("'a: while a { 'b: loop { if b { break 'a } continue 'b } }", "'a: while a {'b: loop {if b {break 'a}; continue 'b}}"),
        // Only a name written together with its `!` is a macro, also around labels and values of loops.
        ("'a: while !(x) { break 'a }", "'a: while (!x) {break 'a}"),
        ("while let true = !(x) { assert !(y) }", "while let true = (!x) {assert (!y)}"),
        ("while let Some(x) = f() { assert !(x), 'no' }", "while let Some<x> = f() {assert (!x) says \"no\"}"),
        ("'a: loop { loop { break 'a !(x) } }", "'a: loop {loop {break 'a (!x)}}"),
        ("loop { break !(x) }", "loop {break (!x)}"),
        ("assert !('a: loop { break 'a true })", "assert (!'a: loop {break 'a true})"),
        ("assert !'a: loop { break 'a true }", "assert (!'a: loop {break 'a true})"),
        ("assert!('a: loop { break 'a true })", "assert 'a: loop {break 'a true}"),
        ("assert !['a: loop', 'b'].is_empty()", "assert (![\"a: loop\", \"b\"].is_empty())"),
        ("loop { continue\n!(x) }", "loop {continue; (!x)}"),
        ("'a: loop { continue 'a\n!(x) }", "'a: loop {continue 'a; (!x)}"),
        ("for (k, v) in m { }", "for (k, v,) in m {}"),
        ("for i in 0..n { }", "for i in (0..n) {}"),
        ("let f = || return", "let f = || return;"),
        ("f(|a, (b, c), d: Int| a)", "f(|a, (b, c,), d: Int| a)"),
        ("assert a == b, \"x\"", "assert (a == b) says \"x\""),
        ("assert a, m", "assert a says m"),
        ("match x { 1 => assert a, 2 => assert b, \"no\", _ => { } }", "match x {1 => assert a, 2 => assert b says \"no\", _ => {}}"),
        ("match x { \"a\" => assert y, \"b\" => 1 }", "match x {\"a\" => assert y, \"b\" => 1}"),
        ("a::<Int>(b)", "a::<Int>(b)"),
        ("t.json::<[Row]>()", "t.json::<[Row]>()"),
        ("t.json::<Vec<Vec<Int>>>()", "t.json::<[[Int]]>()"),
    ]);
}

#[test]
fn patterns() {
    let arms = |arms: &str| shown(&format!("match x {{ {arms} }}"));
    let cases = [
        ("_ => 1", "_ => 1"),
        ("a => 1", "a => 1"),
        ("-1 => 1, 1.5 => 2, \"a\" => 3, true => 4, () => 5", "-1 => 1, 1.5 => 2, \"a\" => 3, true => 4, () => 5"),
        ("1..=9 => 1, 10..20 => 2", "1..=9 => 1, 10..20 => 2"),
        ("(a, _) => 1", "(a, _,) => 1"),
        ("Some(Ok(x)) => 1, None => 2", "Some<Ok<x>> => 1, None<> => 2"),
        ("Shape::Circle(r) => 1, Shape::Point => 2", "Shape::Circle<r> => 1, Shape::Point<> => 2"),
        ("Row { name, size: 0, .. } => 1", "Row{name: name, size: 0 ..} => 1"),
        ("{ name: Some(n) } => 1", "rec{name: Some<n>} => 1"),
        ("1 | 2 | 3 => 1", "1 | 2 | 3 => 1"),
        ("Some(1 | 2) => 1", "Some<1 | 2> => 1"),
        ("n if n > 3 && a => 1", "n if ((n > 3) && a) => 1"),
        ("1 => a\n2 => b", "1 => a, 2 => b"),
        ("1 => { a } 2 => b", "1 => {a}, 2 => b"),
        ("1 => return, _ => return 2,", "1 => return, _ => return 2"),
        ("-9223372036854775808..=9223372036854775807 => 1", "-9223372036854775808..=9223372036854775807 => 1"),
    ];
    for (source, expected) in cases {
        assert_eq!(arms(source), format!("match x {{{expected}}}"));
    }
}

#[test]
fn types() {
    let cases = [
        ("[Int]", "[Int]"),
        ("{Str: Int}", "map{Str: Int}"),
        ("{(Int, Str): [Int]}", "map{(Int, Str): [Int]}"),
        ("{name: Str}", "rec{name: Str}"),
        ("{Name: Str, size: Int}", "rec{Name: Str, size: Int}"),
        ("{Str: Int, b: Int}", "rec{Str: Int, b: Int}"),
        ("Option<Result<Int, Str>>", "Option<Result<Int, Str>>"),
        ("(Int, Str)", "(Int, Str)"),
        ("()", "()"),
        ("fn(Int, Str) -> Bool", "fn(Int, Str) -> Bool"),
        ("fn(Int)", "fn(Int) -> ()"),
        ("_", "_"),
    ];
    for (source, expected) in cases {
        let expected = format!("let a: {expected} = b;");
        assert_eq!(shown(&format!("let a: {source} = b")), expected);
        assert_eq!(shown(&format!("let a: {source}= b")), expected);
    }
}

#[test]
fn words_are_special_only_where_they_are_expected() {
    check(&[
        ("let test = 1; test", "let test = 1; test"),
        ("needs.push(result)", "needs.push(result)"),
        ("requires + ensures", "(requires + ensures)"),
        ("use(1)", "use(1)"),
        ("j.for.match.in", "j.for.match.in"),
        ("r + f + rf", "((r + f) + rf)"),
        ("pub", "pub"),
    ]);
}

#[test]
fn spans_are_exact() {
    let source = "// ñ\nlet é = 1;";
    assert!(errors(source).starts_with("P004 2:5"));
    let source = "let a = \"ñ日🙂\"; f\"ñ{ b.c(1) :>3}🙂{dd}\" ; (x + \"é\")";
    let p = program(source);
    let text = |e: &Expr| source[e.span.start as usize..e.span.end as usize].to_string();
    let Stmt::Let { value, span, .. } = &p.main.stmts[0] else { panic!() };
    assert_eq!(text(value), "\"ñ日🙂\"");
    assert_eq!(&source[span.start as usize..span.end as usize], "let a = \"ñ日🙂\"");
    let Stmt::Expr(e) = &p.main.stmts[1] else { panic!() };
    assert_eq!(text(e), "f\"ñ{ b.c(1) :>3}🙂{dd}\"");
    let ExprKind::Interp(parts) = &e.kind else { panic!() };
    let holes: Vec<String> = parts.iter().filter_map(|p| if let Part::Value(e, _) = p { Some(text(e)) } else { None }).collect();
    assert_eq!(holes, ["b.c(1)", "dd"]);
    assert_eq!(text(p.main.tail.as_ref().unwrap()), "(x + \"é\")");

    // Also in the text of a macro
    let source = "é; println!(\"ñ {x.y} {}\", z.w)".replacen('é', "a", 1);
    let p = program(&source);
    let ExprKind::Call { args, .. } = &p.main.tail.as_ref().unwrap().kind else { panic!() };
    let ExprKind::Interp(parts) = &args[0].kind else { panic!() };
    let spans: Vec<&str> = parts
        .iter()
        .filter_map(|p| if let Part::Value(e, _) = p { Some(&source[e.span.start as usize..e.span.end as usize]) } else { None })
        .collect();
    assert_eq!(spans, ["x.y", "z.w"]);
}

#[test]
fn the_value_may_stand_before_declarations() {
    assert_eq!(shown("a();\nb()\nfn f() { }\nstruct S { x: Int }"), "a(); b()");
    assert_eq!(shown("b() // the value\nfn f() { }"), "b()");
    assert_eq!(shown("b();\nfn f() { }"), "b();");
    assert_eq!(shown("b()\n;\nfn f() { }"), "b();");
    assert_eq!(shown("b()\nfn f() { }\nc();"), "b(); c();");
    assert_eq!(shown("let x = 1\nfn f() { }"), "let x = 1;");
}

#[test]
fn a_bracket_on_a_new_line_begins_something_new() {
    assert_eq!(shown("let a = b\n[1, 2]"), "let a = b; [1, 2]");
    assert_eq!(shown("a\n(b, c)"), "a; (b, c,)");
    assert_eq!(shown("const M = {\"a\": 1}\n[1]"), "[1]");
    assert_eq!(shown("a(\n1)[\n0]\n.b(2)"), "a(1)[0].b(2)");
}

#[test]
fn functions_of_libraries() {
    let p = program(
        "extern \"user32\" {\n  fn GetSystemMetrics(index: i32) -> i32; // one\n  pub fn Beep();\n}\n\
         extern \"/opt/libé.so\" { fn mix(a: u8, in: in bytes, out: out bytes, w: wstr,) -> cstr }\nextern \"empty\" { }\nlet extern = 1; extern",
    );
    let shown = p.externs.iter().map(|f| {
        let params: Vec<String> = f.params.iter().map(|(n, t)| format!("{}: {}", n.text, t.word())).collect();
        format!("{} {}({}) {}", f.lib.0, f.name.text, params.join(", "), f.result.map_or("-", |t| t.word()))
    });
    assert_eq!(
        shown.collect::<Vec<_>>(),
        [
            "user32 GetSystemMetrics(index: i32) i32",
            "user32 Beep() -",
            "/opt/libé.so mix(a: u8, in: in bytes, out: out bytes, w: wstr) cstr"
        ]
    );
    assert_eq!(show::body(&p.main), "let extern = 1; extern");
    for t in tanda_core::CType::ALL {
        assert_eq!(program(&format!("extern \"a\" {{ fn f(x: {}); }}", t.word())).externs[0].params[0].1, t);
    }
}

#[test]
fn imports_and_annotations() {
    let p = program(
        "import web, socket;\nimport service\n\
         @api\n@controller(\"/api\")\nstruct User { id: Int }\n\
         @api\nenum Role { Admin, Guest }\n\
         @controller(\"/users\")\n@get(\"/:id\")\nfn show(req: HttpRequest) -> HttpResponse { http_text(200, \"ok\") }\n\
         let import = 1; import",
    );
    let modules: Vec<&str> = p.imports.iter().map(|i| i.module.text.as_str()).collect();
    assert_eq!(modules, ["web", "socket", "service"]);
    assert_eq!(p.structs[0].attrs.len(), 2);
    assert_eq!(p.structs[0].attrs[1].name.text, "controller");
    assert_eq!(p.structs[0].attrs[1].args[0].0, "/api");
    assert_eq!(p.enums[0].attrs[0].name.text, "api");
    assert_eq!(p.funcs[0].attrs.len(), 2);
    assert_eq!(p.funcs[0].attrs[1].name.text, "get");
    assert_eq!(p.funcs[0].attrs[1].args[0].0, "/:id");
    assert_eq!(show::body(&p.main), "let import = 1; import");

    assert!(errors("@api\nlet x = 1;").starts_with("P009"));
    assert!(errors("@get(123)\nfn f() { }").starts_with("P001"));
    assert!(errors("fn f() { import web; }").starts_with("P009"));
}

#[test]
fn type_parameters() {
    let p = program(
        "fn f<T: Ordered + Data, U>(m: {T: U}, r: {name: T}) -> {T: Int} where U: Key { }\nstruct Page<T> { items: [T], by: {T: Int} }\nenum Found<K, V> { One({K: V}) }\nfn g(r: {T: Int}) { }",
    );
    let shown = |params: &[TypeParam]| {
        let bounds = |p: &TypeParam| {
            p.bounds
                .iter()
                .map(|b| if let TypeKind::Name(n, _) = &b.kind { n.clone() } else { String::new() })
                .collect::<Vec<_>>()
                .join("+")
        };
        params.iter().map(|p| format!("{}:{}", p.name.text, bounds(p))).collect::<Vec<_>>().join(" ")
    };
    assert_eq!(shown(&p.funcs[0].generics), "T:Ordered+Data U:Key");
    assert_eq!((shown(&p.structs[0].generics), shown(&p.enums[0].generics)), ("T:".into(), "K: V:".into()));
    // `{T: Int}` is a map when T is a type parameter, and a record with the field T elsewhere.
    assert!(matches!(p.funcs[0].params[0].1.kind, TypeKind::Map(..)));
    assert!(matches!(p.funcs[0].params[1].1.kind, TypeKind::Record(..)));
    assert!(matches!(p.funcs[0].result.as_ref().unwrap().kind, TypeKind::Map(..)));
    assert!(matches!(p.structs[0].fields[1].1.kind, TypeKind::Map(..)));
    assert!(matches!(p.enums[0].variants[0].1[0].kind, TypeKind::Map(..)));
    assert!(matches!(p.funcs[1].params[0].1.kind, TypeKind::Record(..)));
    // What programs in Rust, C# and TypeScript write
    let p = program("fn f<T: std::cmp::Ord + Clone + std::fmt::Debug, U: Hash + Eq, V extends Data>(x: T) { }");
    assert_eq!(shown(&p.funcs[0].generics), "T:Ordered U:Key V:Data");
}

#[test]
fn methods_and_interfaces() {
    let p = parse(
        "interface Store<T>: Reader<T>, Closer { fn find(self, id: Int) -> T; fn has(&self) -> Bool { true } fn put(&mut self) }\n\
         struct Memory<T: Data>: Store<T> { rows: [T], n: Int pub fn find(self, id: Int) -> T { self.rows[id] } fn new() -> Self { Self { rows: [], n: 0 } } }\n\
         enum E { A, B(Int) fn f(mut self) { } }\n\
         impl<T: Data> Closer for Memory<T> { fn close(&mut self) { } }\n\
         trait Closer { fn close(mut self); }",
    )
    .unwrap();
    let of = |f: &FnDecl| {
        let o = f.owner.as_ref().unwrap();
        format!("{}::{} {:?} {}{}", o.name.text, f.name.text, o.receiver, o.generics, if o.bare { " bare" } else { "" })
    };
    let all: Vec<String> = p.funcs.iter().map(of).collect();
    let want = [
        "Store::find Read 2 bare",
        "Store::has Read 2",
        "Store::put Change 2 bare",
        "Memory::find Read 1",
        "Memory::new None 1",
        "E::f Change 0",
        "Memory::close Change 1",
        "Closer::close Change 1 bare",
    ];
    assert_eq!(all, want);
    assert_eq!(p.interfaces[0].parents.len(), 2);
    assert_eq!(p.structs[0].fields.len(), 2);
    assert_eq!(p.impls[0].0.text, "Memory");
    // `Self` is the type itself, with its type parameters.
    let Some(TypeExpr { kind: TypeKind::Name(name, args), .. }) = &p.funcs[4].result else { panic!() };
    assert_eq!((name.as_str(), args.len()), ("Memory", 1));
    // The words are names everywhere else.
    assert!(parse("let interface = 1; let impl = interface; let trait = impl; trait").is_ok());
    assert!(parse("struct A { fn: Int, interface: Int } A { fn: 1, interface: 2 }.fn").is_ok());
}

#[test]
fn shorter_ways() {
    check(&[
        ("a ?? b ?? c", "(a ?? (b ?? c))"),
        ("a ?? b + 1 == 2 || c", "(a ?? (((b + 1) == 2) || c))"),
        ("x = a ?? 1", "(x = (a ?? 1))"),
        ("a.b()?? c", "(a.b() ?? c)"),
        ("a??.b()", "a??.b()"),
        ("a??[0]", "a??[0]"),
        ("a ?? [0]", "(a ?? [0])"),
        ("a ?? -1", "(a ?? (-1))"),
        ("f(1, size: 2 + 3, last = b)", "f(1, size: (2 + 3), last: b)"),
        ("x.f(a: 1)", "x.f(a: 1)"),
        ("x => x + 1", "|x| (x + 1)"),
        ("(a, b) => a + b", "|a, b| (a + b)"),
        ("(a: Int) => a", "|a: Int| a"),
        ("() => 1", "|| 1"),
        ("((a, b)) => a", "|(a, b,)| a"),
        ("[..a, 1, 2, ...b]", "((a + [1, 2]) + b)"),
        ("[..a]", "(a + [])"),
        ("[1, ..0..3]", "([1] + (0..3))"),
    ]);
}

#[test]
fn a_type_has_another_name() {
    let p = program("type Id = Int;\ntype Rows<T: Data> = [(Id, T?)];\nlet type = 1;\nlet m: {Id: Str} = {};");
    let names: Vec<(&str, String)> = p.aliases.iter().map(|a| (a.name.text.as_str(), show::ty(&a.ty))).collect();
    assert_eq!(names, [("Id", "Int".to_string()), ("Rows", "[(Id, Option<T>)]".to_string())]);
    assert_eq!(p.main.stmts.len(), 2);
}

#[test]
fn a_body_can_be_one_value() {
    let p = program("fn f(x: Int) -> Int => x * 2;\nstruct A { n: Int fn g(self) -> Int => self.n; fn h(self) -> Int => 1 }\nf(1)");
    let bodies: Vec<String> = p.funcs.iter().map(|f| show::expr(f.body.tail.as_ref().unwrap())).collect();
    assert_eq!(bodies, ["(x * 2)", "self.n", "1"]);
}

#[test]
fn an_arm_is_no_function() {
    let p = program("match a { n if ok => n, (a, b) if (ok) => a, _ => 0 }");
    let ExprKind::Match { arms, .. } = &p.main.tail.as_ref().unwrap().kind else { panic!() };
    assert_eq!(arms.iter().filter(|a| a.guard.is_some()).count(), 2);
}
