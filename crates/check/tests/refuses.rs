//! Every code of the checker, with its message and its fix.
mod common;
use common::{error, errors, fixed, ok};

/// One message, with all of these parts in it.
#[track_caller]
fn has(source: &str, parts: &[&str]) {
    let e = error(source);
    for part in parts {
        assert!(e.contains(part), "{e:?} lacks {part:?}\n{source}");
    }
}

#[test]
fn unknown_names() {
    has("let size = 1; sise + 1", &["C010", "no name \"sise\"", "did you mean \"size\"?", "fix: size"]);
    has("raed(\"a\")", &["C010", "\"read\"", "fix: read"]);
    has("fn big(x: Int) -> Int { x }\nbgi(1)", &["C010", "fix: big"]);
    has("let x: Strr = \"a\"; x", &["C010", "no type \"Strr\"", "fix: Str"]);
    has("struct Row { a: Int }\nlet r = Rwo { a: 1 }; r", &["C010", "fix: Row"]);
    has("enum Shape { Circle, Box }\nShape::Circel", &["C010", "fix: Circle"]);
    has(
        "enum Shape { Circle, Box }\nenum Round { Circle }\nCircle",
        &["C010", "Circle is a case of several enums: write Round::Circle or Shape::Circle"],
    );
    has("needs wirte(\"a\")\n1", &["C010", "fix: write"]);
    has("let xs = [1, 2]; len(xs)", &["C010", "is a method", "fix: xs.len()"]);
    has("let x = null; x", &["C010", "None"]);
    has("let total = 1;\nfn f() -> Int { total }\nf()", &["C010", "functions do not see"]);
    // One unknown name is one message, however often it is there.
    has("nme + nme.len() + nme", &["C010"]);
    // Only the name is replaced.
    assert_eq!(fixed("let size = 1; sise + 1"), "let size = 1; size + 1");
    assert_eq!(fixed("let xs = [1, 2]; len(xs)"), "let xs = [1, 2]; xs.len()");
}

#[test]
fn defined_twice() {
    has("fn f() -> Int { 1 }\nfn f() -> Int { 2 }\nf()", &["C011", "f is defined twice", "line 1"]);
    has("const A = 1\nstruct A { x: Int }\n1", &["C011"]);
    has("struct A { x: Int, x: Str }\n1", &["C011"]);
    has("enum A { X, X }\n1", &["C011"]);
    has("fn f(a: Int, a: Int) -> Int { a }\nf(1, 2)", &["C011"]);
    has("let (a, a) = (1, 2); 1", &["C011"]);
    has("let r = {a: 1, a: 2}; 1", &["C011"]);
    has("struct Json { x: Str }\n1", &["C011"]);
}

#[test]
fn unknown_fields() {
    has("struct Row { name: Str, size: Int }\nfn f(r: Row) -> Int { r.sise }", &["C020", "Row has no field \"sise\"", "fix: size"]);
    has("let r = {name: 1, size: 2}; r.owner", &["C020", "it has name, size"]);
    has("struct Row { name: Str }\nRow { nmae: \"a\" }", &["C020", "fix: name"]);
    has("(1, 2).2", &["C020", ".2"]);
    has("let m = {\"a\": 1}; m.a", &["C020", "[\"a\"]"]);
    assert_eq!(fixed("let m = {\"a\": 1}; m.a"), "let m = {\"a\": 1}; m[\"a\"]");
    has("let xs = [{a: 1}]; xs.a", &["C020", ".map(|x| x.a)"]);
    has("let xs = [{a: 1}]; xs.first().a", &["C020", "?"]);
    has("[1].len", &["C020", "fix: len()"]);
    has("let mut r = {a: 1}; r.b = 2;", &["C020"]);
    has("let r = {a: 1}; match r { {b} => b }", &["C020"]);
}

/// A name of mathematics says what is wanted. What looks like it here means something else, so it is no repair.
#[test]
fn names_of_mathematics_are_no_typing_mistakes() {
    let names = "sign sgn signum cot sec csc cis sinc sind cosd tand asind acosd atand atan2d asin acos sinh cosh tanh coth asinh acosh \
        atanh sinpi cospi sincos expm1 log lg sqr square cbrt isqrt hypot trunc fract rint rem inv recip rad deg std";
    for name in names.split_whitespace() {
        for source in [format!("0.5.{name}()"), format!("4.{name}()"), format!("let x = 0.5; {name}(x)"), format!("[0.5].map({name})")] {
            let errors = errors(&source);
            assert!(errors.len() == 1 && errors[0].fix.is_none() && !errors[0].msg.contains("did you mean"), "{source}: {errors:?}");
        }
    }
    // These are there, as methods.
    for name in ["tan", "exp", "ln", "log2", "log10"] {
        ok(&format!("0.5.{name}()"));
        ok(&format!("4.{name}()"));
        assert_eq!(fixed(&format!("let x = 0.5; {name}(x)")), format!("let x = 0.5; x.{name}()"));
    }
    // These mean the same, or are typing mistakes.
    for (name, same) in
        [("powf", "pow"), ("powi", "pow"), ("fabs", "abs"), ("arctan2", "atan2"), ("coss", "cos"), ("sni", "sin"), ("sqrtt", "sqrt")]
    {
        let rest = if same == "pow" || same == "atan2" { "(2.0)" } else { "()" };
        assert_eq!(fixed(&format!("0.5.{name}{rest}")), format!("0.5.{same}{rest}"));
    }
    // Nor is a function of the program or of a library that has the name of another function of mathematics.
    for (name, own) in [("asin", "sin"), ("sign", "sin"), ("atan", "tan"), ("exp2", "exp"), ("cosh", "cos")] {
        for head in
            [format!("needs lib(\"m\")\nextern \"m\" {{ fn {own}(x: f64) -> f64; }}"), format!("fn {own}(x: Float) -> Float {{ x }}")]
        {
            for source in [format!("{head}\nlet x = 0.5; {name}(x)"), format!("{head}\n[0.5].map({name})"), format!("{head}\n0.5.{name}()")]
            {
                let errors = errors(&source);
                assert!(!errors.is_empty(), "{source}");
                let good = |e: &tanda_core::Diag| !e.msg.contains("did you mean") && e.fix.as_ref().is_none_or(|f| f.text == "atan2(1.0)");
                assert!(errors.iter().all(good), "{source}: {errors:?}");
            }
        }
    }
    // A function of the program may be meant.
    assert_eq!(fixed("fn signs(x: Float) -> Float { x }\n0.5.sign()"), "fn signs(x: Float) -> Float { x }\n0.5.signs()");
}

#[test]
fn unknown_methods() {
    has("[1].fliter(|x| x > 0)", &["C021", "[Int] has no method \"fliter\"", "fix: filter"]);
    has("let j = \"{}\".json(); j.items.map(|x| x.a)", &["C021", ".list()", "fix: .list()"]);
    assert_eq!(fixed("let j = \"{}\".json(); j.items.map(|x| x.a)"), "let j = \"{}\".json(); j.items.list().map(|x| x.a)");
    assert_eq!(fixed("let j = \"{}\".json(); j.name.upper()"), "let j = \"{}\".json(); j.name.str().upper()");
    assert_eq!(fixed("let m = {\"a\": 1}; m.map(|(k, v)| v)"), "let m = {\"a\": 1}; m.pairs().map(|(k, v)| v)");
    assert_eq!(fixed("[\"a\"].first().upper()"), "[\"a\"].first()?.upper()");
    has("let j = \"{}\".json(); j.a.is_object()", &["C021", "try { j.keys() }"]);
    assert_eq!(fixed("0.5.atan()"), "0.5.atan2(1.0)");
    assert_eq!(fixed("let n = 2; n.atan() + 1.0"), "let n = 2; n.atan2(1.0) + 1.0");
    has("let mut b = \"\".bytes(); b -= b;", &["C023"]);
    assert_eq!(fixed("needs write\nwrite_bytes(\"a\", [1, 2])"), "needs write\nwrite_bytes(\"a\", [1, 2].bytes())");
    for (call, words) in [
        ("0.5.log()", "x.ln(), x.log2() or x.log10()"),
        ("8.0.log(2.0)", "x.ln() / b.ln()"),
        ("5.wrapping_sub(7)", "x.wrapping_add(-y)"),
        ("5.to_be_bytes()", "x.bytes_be(size)"),
        ("0.5.to_le_bytes()", "x.bytes_le(size)"),
        ("5.wrapping_neg()", "no method"),
        ("5.bit_count()", "no method"),
    ] {
        let errors = errors(call);
        assert!(errors.len() == 1 && errors[0].code == "C021" && errors[0].fix.is_none(), "{call}: {errors:?}");
        has(call, &["C021", words]);
    }
    for other in ["asin", "acos", "sinh", "cosh", "tanh", "asinh", "acosh", "atanh", "exp2", "log1p"] {
        // `sin`, `cos`, `tan` and `exp` look like them and are no repair.
        let source = format!("0.5.{other}()");
        let errors = errors(&source);
        assert!(errors.len() == 1 && errors[0].code == "C021" && errors[0].fix.is_none(), "{source}");
    }
    has("read(\"a\").unwrap_or(\"\")", &["C021", "try"]);
    has("let r = {size: 1}; r.size()", &["C021", "is a field", "fix: size"]);
    has("let r = {f: |x: Int| x}; r.f(1)", &["C021", "(x.f)(...)"]);
    has("struct R { a: Int }\nfn show(r: R) -> Str { \"\" }\nR { a: 1 }.shwo()", &["C021", "fix: show"]);
}

#[test]
fn numbers_of_arguments() {
    has("fn f(a: Int, b: Str) -> Int { a }\nf(1)", &["C022", "f takes 2 arguments (a: Int, b: Str), found 1"]);
    has("read()", &["C022", "read takes 1 argument (Str), found 0"]);
    has("[1].take()", &["C022", ".take takes 1 argument (Int), found 0"]);
    has("[1].map(|a, b| a)", &["C022"]);
    has("[(1, 2)].map(|a, b| a)", &["C022", "|(a, b)|"]);
    has("[1].sort_by(|a, b| a)", &["C022", ".sort_by(|r| -r.size)"]);
    has("let f = |x: Int| x; f(1, 2)", &["C022"]);
    has("enum E { A(Int) }\nE::A()", &["C022"]);
    has("let x: Option = None; x", &["C022"]);
    has("fn main(x: Int) { }", &["C022"]);
    // One mistake, one message
    assert_eq!(errors("let x = if true { 1 }; x + 1").len(), 1);
    has("[1, 2].reduce(|a, b| a + b)", &["C022", ".fold(0, |sum, x| sum + x)"]);
}

#[test]
fn types_that_do_not_fit() {
    has("let s = \"a\"; let x: Int = s; x", &["C023 expected Int, found Str", "fix: .int()"]);
    // A literal is written in another way.
    has("let x: Int = \"5\"; x", &["C023 expected Int, found Str", "fix: 5"]);
    has("let x: Int = \"a\"; x", &["C023 expected Int, found Str"]);
    has("let r: Result<Int, Str> = \"5\".int(); r", &["C023", "fix: try { \"5\".int() }"]);
    has("let m = {\"a\": \"x\", \"b\": 1}; m", &["C023", "the values of a map have one type", "Json"]);
    has("for f in files(\"*\") { print(read(f)); }", &["C023", "found File", "fix: .path"]);
    has("let mut n = \"a\"; n -= 1; n", &["C023", "- does not work on Str"]);
    has("let mut m = {:}; m[\"a\"] += true; m", &["C023", "+= does not work on Bool"]);
    has("1 == \"1\"", &["C023", "Int and Str"]);
    has("\"a\" + 1", &["C023", "Str and Int", "f\""]);
    has("fn f(x: Str) -> Str { x }\nf(1)", &["expected Str, found Int", "fix: \"1\""]);
    has("if 1 { 2 } else { 3 }", &["C023"]);
    has("let xs = [1, \"a\"]; 1", &["C023 expected Int, found Str"]);
    has("let x = if true { 1 } else { \"a\" }; x", &["C023"]);
    has("fn f() -> Int { \"a\" }\nf()", &["C023 expected Int, found Str"]);
    has("fn f() -> Int { 5; }\nf()", &["C023", "leave out the last ;"]);
    has("fn f() { 5 }\nf()", &["C023", "-> Int"]);
    has("fn f(x: Int) -> Int { if x > 0 { return \"a\"; } 1 }\nf(1)", &["C023 expected Int, found Str"]);
    has("let x: Option<Int> = 1; x", &["Some(...)", "fix: Some(1)"]);
    has("let x: Int = [1].first(); x", &["Option<Int>", "?"]);
    has("let j = \"{}\".json(); let x: Int = j.a; x", &["found Json", ".int()", "fix: .int()"]);
    has("let j = \"{}\".json(); j.a + 1", &["C023", "Json and Int", ".int()"]);
    has("let j = \"{}\".json(); j.a < 1", &["C023", "Json and Int"]);
    has("let j = \"{}\".json(); j.a == None", &["C023", ".is_null()"]);
    has("struct A { x: Int }\nstruct B { x: Int }\nlet a: A = B { x: 1 }; a", &["expected A, found B", "different names"]);
    has("struct A { x: Int }\nstruct B { x: Int }\nlet a = A { x: 1 }; let b = B { x: 1 }; a == b", &["C023", "A and B"]);
    has("struct A { x: Int, y: Int }\nfn f(a: A) -> Int { a.x }\nf({x: 1})", &["C023", "y is missing"]);
    has("struct A { x: Int, y: Int }\nA { x: 1 }", &["C023", "A needs y: Int"]);
    has("struct A { x: Int, y: Int }\nlet xs = [1].map(|x| {y: x, x: x}); let a: [A] = xs; a", &["C023", "another order"]);
    has("let mut n = 0; n += 1.5; n", &["expected Int, found Float", "0.0"]);
    has("let mut xs = [1]; xs += 2; xs", &["C023", ".push(...)"]);
    has("let mut xs = [1]; xs.push(\"a\"); xs", &["expected Int, found Str"]);
    has("for x in 5 { }", &["C023", "0..n"]);
    has("\"abc\"[0]", &["C023", "Str has no index"]);
    has("let s = \"a\"; s(1)", &["C023", "not a function"]);
    has("let x = if 1 > 0 { 5 }; x", &["C023", "else"]);
    has("needs exec\nexec(\"git\", \"status\")", &["expected [Str], found Str", "fix: [\"status\"]"]);
    has("struct R { r: R }\n1", &["C023", "contains itself"]);
    has("struct A { b: B }\nstruct B { a: Option<A> }\n1", &["C023", "contains itself"]);
    has("-\"a\"", &["C023"]);
    has("let f = |x| x(x); 1", &["C023"]);
    has("const A = 9223372036854775807 + 1\nA", &["C023", "does not fit in Int"]);
    has("const A = 1 / 0\nA", &["C023", "division by zero"]);
    has("const A = read(\"a\")\nA", &["C023", "a const is a literal"]);
    has("const A = B\nconst B = A\nB", &["C010", "needs its own value"]);
}

#[test]
fn what_signatures_cannot_say() {
    has("[\"a\"].sum()", &["C023", "Str cannot be added up"]);
    has("[{a: 1}].sort()", &["C023", "has no order", ".sort_by"]);
    has("let a = {a: 1}; a < {a: 2}", &["C023", "has no order"]);
    has("[Some(1)].max()", &["C023", "has no order"]);
    has("[{a: [1.5]}].group_by(|r| r.a)", &["C023", "cannot be a key"]);
    has("{1.5: 1}", &["C023", "Float cannot be a key"]);
    has("let m: {Float: Int} = {:}; m", &["C023", "Float cannot be a key"]);
    has("fn f(m: {[Int]: Int}) { }", &["C023", "cannot be a key"]);
    has("[1].csv()", &["C023", "a row of CSV"]);
    has("[{\"a\": [1]}].csv()", &["C023", "a row of CSV"]);
    has("\"a\".csv::<Int>()", &["C023", "a row of CSV"]);
    has("({f: |x: Int| x}).to_json()", &["C023", "does not fit in JSON"]);
    has("read_bytes(\"a\").to_json()", &["C023", "Bytes", ".base64()"]);
    has("read_bytes(\"a\")[0]", &["C023", "Bytes has no index", ".get(i)"]);
    has("\"a\".json::<Bytes>()", &["C023"]);
    has("let f = |x: Int| x; f == f", &["C023", "never equal"]);
    has("let f = |x: Int| x; print(f)", &["C023", "cannot be shown"]);
}

#[test]
fn formats() {
    has("let n = 5; f\"{n:>5q}\"", &["C023 unknown format \">5q\""]);
    has("let s = \"a\"; f\"{s:05}\"", &["C023 format \"05\" is for numbers, this is Str"]);
    has("let f = |x| f\"{x:,}\"; f([1])", &["C023", "for numbers, this is a list"]);
    has("let o = Some(\"a\"); f\"{o:+}\"", &["C023", "for numbers"]);
    has("let j = \"1\".json(); f\"{j:%}\"", &["C023 unknown format"]);
    for good in ["let j = \"1\".json(); f\"{j:.2} {j:>8} {j:x}\"", "f\"{Some(1.5):.2} {[1]:?} {true:>6} {5:.2} {5:,}\""] {
        common::ok(good);
    }
}

#[test]
fn a_value_that_is_not_used() {
    has("let mut xs = [2, 1]; xs.sort(); xs", &["C023", "xs = xs.sort()"]);
    assert_eq!(fixed("let mut xs = [2, 1]; xs.sort(); xs"), "let mut xs = [2, 1]; xs = xs.sort(); xs");
    has("let mut s = \"a\"; s.trim(); s", &["C023", "changes nothing"]);
}

#[test]
fn types_that_cannot_be_found() {
    has("let f = |x| x; 1", &["C024", "|x: Int|"]);
    has("let f = |x| x.len(); 1", &["C024", ".len()"]);
    has("let f = |x| x.name; 1", &["C024", "name"]);
    has("fn f(x: _) -> Int { 1 }", &["C024"]);
    has("let f = |{name}| name; 1", &["C024"]);
}

#[test]
fn what_cannot_change() {
    has("let x = 1; x = 2; x", &["C030", "x cannot change", "fix: mut "]);
    assert_eq!(fixed("let xs = [1]; xs.push(2); xs"), "let mut xs = [1]; xs.push(2); xs");
    assert_eq!(fixed("fn f(n: Int) -> Int { n += 1; n }\nf(1)"), "fn f(n: Int) -> Int { let mut n = n; n += 1; n }\nf(1)");
    // Changing a copy that nobody gets back is not a repair.
    assert!(!error("fn f(xs: &mut [Int]) { xs.push(1); }").contains("fix"));
    has("let x = 1; x += 1; x += 2; x", &["C030"]);
    has("const A = 1\nA = 2;", &["C030", "constant"]);
    has("[1].push(2)", &["C030", "let mut"]);
    has("for x in [1] { x += 1; }", &["C030", "copy of the item", "xs[i]"]);
    has("let mut n = 0; [1].each(|x| { n += x; }); n", &["C031", "fold"]);
    has("let mut xs = []; [1].each(|x| xs.push(x)); xs", &["C031", "for"]);
}

#[test]
fn patterns() {
    let shape = "enum Shape { Circle(Float), Box(Float, Float), Empty }\nlet s = Shape::Empty;\n";
    has(&format!("{shape}match s {{ Shape::Circle(_) => 1 }}"), &["C040", "Shape::Box(_, _), Shape::Empty"]);
    has(
        &format!("{shape}match Some(s) {{ Some(Shape::Empty) => 1, None => 2, Some(Shape::Box(_, _)) => 3 }}"),
        &["C040", "Some(Shape::Circle(_))"],
    );
    has("match true { true => 1 }", &["C040", "false"]);
    has("match 5 { 1 => 1 }", &["C040", "every value"]);
    has("match 5 { ..0 => 1, 1.. => 2 }", &["C040", " 0:"]);
    has("match (true, Some(1)) { (true, _) => 1, (_, None) => 2 }", &["C040", "(false, Some(_))"]);
    has("match (1, true) { (1, _) => 1, (_, true) => 2 }", &["C040", "(_, false)"]);
    has("match [1].first() { Some(x) if x > 0 => x, None => 0 }", &["C040", "Some(_)"]);
    has("struct R { a: Bool, b: Int }\nmatch (R { a: true, b: 1 }) { R { a: true, .. } => 1 }", &["C040", "R {a: false, ..}"]);
    has("let Some(x) = [1].first(); x", &["C040", "None", "if let"]);
    has("for Some(x) in [None, Some(1)] { print(x); }", &["C040"]);
    has("match 1 { \"a\" => 1, _ => 2 }", &["C041", "Str", "Int"]);
    has("match 1 { Some(x) => x, _ => 2 }", &["C041", "Option"]);
    has("match (1, 2) { (a, b, c) => a }", &["C041"]);
    has(&format!("{shape}match s {{ Shape::Circle => 1, _ => 2 }}"), &["C041", "Circle(_)"]);
    has(&format!("{shape}match s {{ Shape::Circle(1) | Shape::Box(x, _) => 1, _ => 2 }}"), &["C041", "|"]);
    has("struct R { a: Int, b: Int }\nmatch (R { a: 1, b: 1 }) { R { a } => a }", &["C041", "b", ".."]);
    has("match 5 { 9..=1 => 1, _ => 2 }", &["C041", "no numbers"]);
    has(&format!("{shape}match s {{ Shape::Sqare => 1, _ => 2 }}"), &["C010"]);
}

#[test]
fn out_of_place() {
    has("break;", &["C050", "break"]);
    has("fn f() { continue; }", &["C050", "continue"]);
    has("for x in [1] { [2].each(|y| { break; }); }", &["C050"]);
    has("fn f(x: Int) -> Int requires ({ return true }) { x }", &["C050"]);
}

#[test]
fn effects() {
    has("write(\"a.txt\", \"x\")", &["C060", "needs write(\"a.txt\")", "fix: needs write(\"a.txt\")\n"]);
    assert_eq!(fixed("write(\"a.txt\", \"x\")"), "needs write(\"a.txt\")\nwrite(\"a.txt\", \"x\")");
    // Two files of one folder are the folder, and what is not a literal is everything.
    has("write(\"out/a\", \"x\"); write(\"out/b\", \"x\")", &["fix: needs write(\"out\")\n"]);
    has("let p = \"x\" + \"y\"; write(p, \"x\"); write(\"a\", \"\")", &["fix: needs write\n"]);
    has("let n = 1; write(f\"out/{n}.txt\", \"x\")", &["fix: needs write(\"out\")\n"]);
    has(
        "exec(\"git\", []); get(\"https://api.github.com/x\"); env(\"HOME\")",
        &["fix: needs exec(\"git\"), net(\"api.github.com\"), env(\"HOME\")\n"],
    );
    has("get(\"http://localhost:8080/x\")", &["net(\"localhost\")"]);
    has("request(\"PUT\", \"https://api.x.com/v1\", \"\", {})", &["C060", "fix: needs net(\"api.x.com\")\n"]);
    has("needs net(\"a.com\")\nrequest(\"GET\", \"https://b.com/\", \"\", {})", &["C060", "b.com is not in needs net(\"a.com\")"]);
    has("rename(\"a/x\", \"b/y\")", &["write(\"a/x\", \"b/y\")"]);
    has("read(\"../other/a\")", &["C060", "read(\"../other/a\")"]);
    has("test \"t\" { write(\"a\", \"\") }", &["C060"]);
    has("[\"a\"].map(|p| remove(p))", &["fix: needs write\n"]);
    // What is there is completed.
    assert_eq!(fixed("needs write(\"a\")\nwrite(\"b/c\", \"\")"), "needs write(\"a\", \"b/c\")\nwrite(\"b/c\", \"\")");
    assert_eq!(
        fixed("needs exec(\"git\")\nwrite(\"a\", \"\"); exec(\"git\", [])"),
        "needs exec(\"git\"), write(\"a\")\nwrite(\"a\", \"\"); exec(\"git\", [])"
    );
    assert_eq!(fixed("needs exec(\"git\"), net\nneeds env\nwrite(\"a\", \"\")").matches("needs").count(), 3);
    assert_eq!(
        fixed("needs exec(\"git\"), write(\"x\")\nwrite(\"a\", \"\")"),
        "needs exec(\"git\"), write(\"x\", \"a\")\nwrite(\"a\", \"\")"
    );
    has("needs net(\"a.com\")\nget(\"https://b.com/\")", &["C060", "b.com is not in needs net(\"a.com\")"]);
    has("needs exec(\"git\")\nexec(\"cargo\", [])", &["C060", "cargo"]);
}

#[test]
fn effects_in_contracts() {
    has("fn f(p: Str) -> Str requires exists(p) { p }\nf(\"a\")", &["C061", "read"]);
    has(
        "fn there(p: Str) -> Bool { exists(p) }\nfn g(p: Str) -> Bool { there(p) }\nfn f(p: Str) -> Str ensures g(result) { p }\nf(\"a\")",
        &["C061", "g"],
    );
}

const LIB: &str =
    "needs lib(\"a\")\nextern \"a\" { fn f(x: i32) -> i32; fn g(b: out bytes, c: out bytes); fn h(s: cstr) -> cstr; fn k(p: ptr); }\n";

#[test]
fn libraries() {
    let with = |rest: &str, parts: &[&str]| has(&format!("{LIB}{rest}"), parts);
    // Its permission
    let source = "extern \"user32\" { fn f(); }\nf()";
    has(source, &["C060", "needs lib(\"user32\")", "fix: needs lib(\"user32\")\n"]);
    assert!(fixed(source).starts_with("needs lib(\"user32\")\n"));
    has("needs lib(\"b\")\nextern \"a\" { fn f(); }\nf()", &["C060", "a is not in needs lib(\"b\")", "fix: lib(\"b\", \"a\")"]);
    has("needs libs(\"b\")\n1", &["C010", "fix: lib"]);
    // Names
    has("extern \"a\" { fn f(); fn f(); }\n1", &["C011", "f is defined twice"]);
    has("extern \"a\" { fn f(); }\nfn f() { }\n1", &["C011"]);
    has("extern \"a\" { fn f(); }\nneeds lib\nff()", &["C010", "fix: f"]);
    has("struct Ptr { x: Int }\n1", &["C011"]);
    // Arguments
    with("f()", &["C022", "f takes 1 argument (x: i32), found 0"]);
    with("f(1.5)", &["C023", "expected Int, found Float"]);
    with("f(\"a\")", &["C023", "expected Int, found Str"]);
    with("f::<Int>(1)", &["C022"]);
    with("let x: Str = h(\"a\"); x", &["C023", "expected Str, found Option<Str>", "fix: ?"]);
    with("k(0)", &["C023", "expected Ptr, found Int", "Ptr::NULL"]);
    with("k(None)", &["C023", "Ptr::NULL"]);
    with("k(null)", &["C010", "Ptr::NULL"]);
    // What is written into
    with("let a = \"a\".bytes(); let mut b = a; g(a, b)", &["C030", "a cannot change", "fix: mut"]);
    with("let mut a = \"a\".bytes(); g(a, a)", &["C030", "twice"]);
    with("let mut a = [\"a\".bytes(), \"b\".bytes()]; g(a[0], a[1])", &["C030", "twice"]);
    with("let mut a = \"a\".bytes(); g(a, \"b\".bytes())", &["C030", "only a value"]);
    with("let mut a = \"a\".bytes(); let mut b = \"b\"; g(a, b)", &["C023", "expected a variable of type Bytes, found Str"]);
    with("let mut a = \"a\".bytes(); [1].each(|x| { let mut b = a; g(a, b) });", &["C031"]);
    with("let q = g; 1", &["C030", "can only be called"]);
    // A Ptr is only kept, compared and given back.
    with("Ptr::NULL < Ptr::NULL", &["C023", "Ptr has no order"]);
    with("[Ptr::NULL].sort()", &["C023", "Ptr has no order"]);
    with("Ptr::NULL + 1", &["C023"]);
    with("Ptr::NULL.to_json()", &["C023", "Ptr does not fit in JSON"]);
    with("let j: Json = [Ptr::NULL]; j", &["C023", "does not fit in JSON"]);
    with("\"1\".json::<Ptr>()", &["C023", "cannot be read from text"]);
    with("{(Ptr::NULL): 1}", &["C023", "cannot be a key"]);
    // Where nothing may be touched
    has(&format!("{LIB}fn a(x: Int) -> Int requires f(x) > 0 {{ x }}\na(1)"), &["C061", "may not call a library"]);
    with("const A = f(1)\nA", &["C023", "a const is"]);
}

#[test]
fn libraries_in_several_threads() {
    let with = |rest: &str, parts: &[&str]| has(&format!("{LIB}{rest}"), parts);
    with("[1].par_map(|x| f(x))", &["C062", "a library inside of par_map", ".map(...)"]);
    with("[1].par_map(f)", &["C062"]);
    with("fn a(x: Int) -> Int { f(x) }\n[1].par_map(a)", &["C062", "a uses a library"]);
    with(
        "fn a(x: Int) -> Int { f(x) }\nfn b(x: Int) -> Int { if x > 0 { b(x - 1) } else { a(x) } }\n[1].par_map(|x| b(x) + 1)",
        &["C062", "b, which calls a,"],
    );
    // What does not run in it is fine.
    common::ok(&format!("{LIB}fn a(x: Int) -> Int {{ f(x) }}\n[a(1), f(1)].map(f).par_map(|x| x + 1).map(a)"));
}

#[test]
fn a_result_that_does_not_fit_its_operands() {
    for rest in ["match i % 3 { 0 => { }, _ => { } } let v: Str = i;", "let v: Str = i; match i % 3 { 0 => { }, _ => { } }"] {
        has(&format!("for i in [] {{ {rest} }}"), &["C023", "Str"]);
        has(&format!("for i in [1] {{ {rest} }}"), &["C023", "Str"]);
    }
    has("for i in [] { let v: Float = i; match i % 3 { 0..2 => { }, _ => { } } }", &["C041", "Float"]);
    has("for i in [] { match i % 1.5 { 0..2 => { }, _ => { } } }", &["C023", "expected Int, found Float"]);
    has("for i in [1.5] { match i % 3 { 0..2 => { }, _ => { } } }", &["C041", "Float"]);
    has("for (a, b) in [] { match a + b { \"x\" => { }, _ => { } } let v: Int = a; }", &["C023", "Str"]);
}

#[test]
fn sounds() {
    let good =
        "needs sound\nlet p = tone(\"sine\", 440, 1).play(1);\np.volume(0.5); p.side(-1); p.stop(); p.close(); p.finish();\np.is_playing()";
    common::ok(good);
    has("tone(\"sine\", 440, 1).play(1).finish()", &["C060", "uses sound", "needs sound"]);
    assert_eq!(fixed("tone(\"sine\", 440, 1).play_loop(1).stop()"), "needs sound\ntone(\"sine\", 440, 1).play_loop(1).stop()");
    has("needs sound(\"a\")\ntone(\"sine\", 440, 1).play(1).stop()", &["C022", "takes nothing more", "fix: sound"]);
    has("tone(\"sin\", 440, 1)", &["C010", "no wave \"sin\"", "fix: \"sine\""]);
    has("tone(\"\", 440, 1)", &["C010", "\"noise\""]);
    has("tone(\"sine\", 440)", &["C022"]);
    has("sound(\"shot.wav\")", &["C023"]);
    // A sound is data and never closed, and what plays is no sound.
    has("tone(\"sine\", 440, 1).close()", &["C021"]);
    has("needs sound\nfn f(p: Playing) { p.play(1); }\n1", &["C021"]);
    has("tone(\"sine\", 440, 1).to_json()", &["C023", "Sound does not fit in JSON"]);
    has("print({(tone(\"sine\", 440, 1)): 1})", &["C023", "cannot be a key"]);
    has("\"1\".json::<Sound>()", &["C023", "cannot be read from text"]);
    let contract = errors("fn f(s: Sound) requires { s.play(1).is_playing() } { }\n1");
    assert!(contract[0].code == "C061" && contract[0].msg.contains("may not play a sound"), "{contract:?}");
    has("struct Sound { x: Int }\n1", &["C011", "is a type of the language"]);
    has("enum Playing { A }\n1", &["C011", "is a type of the language"]);
    // Making one touches nothing, also when the text is only known later.
    common::ok("fn f(wave: Str) -> Sound { tone(f\"../{wave}\", 440, 1) }\n1");
    common::ok("[1, 2].par_map(|n| tone(\"sine\", 440 * n, 1)); [82, 73].bytes().sound() == tone(\"noise\", 9, 1)");
}

#[test]
fn one_mistake_is_one_message() {
    has("let x = nothing(1); let y = x.a.b(2) + 1; for z in y { print(z.q); } match y { 1 => 2 }", &["C010"]);
    has("let xs = [1].fliter(|x| x.a); xs.map(|x| x.b).sum()", &["C021"]);
    has("let f = |x| x.lne(); f(\"a\")", &["C021", "fix: len"]);
    has("fn f(x: Foo) -> Int { x.a }", &["C010"]);
    // Two that have nothing to do with each other are two.
    assert_eq!(errors("let a: Int = \"x\"; let b: Str = 1; a").len(), 2);
    // Not more than ten
    let many: String = (0..50).map(|i| format!("let a{i}: Int = \"x\";\n")).collect();
    assert_eq!(errors(&many).len(), 10);
}

#[test]
fn what_stays_open_is_only_kept_and_used() {
    let with = |body: &str, wants: &[&str]| has(&format!("fn f(s: Tcp, u: Udp) {{ {body} }}\n1"), wants);
    with("print(s < s)", &["C023", "Tcp has no order"]);
    with("print([s].sort())", &["C023", "Tcp has no order"]);
    with("print({(s): 1})", &["C023", "cannot be a key"]);
    with("print(s == u)", &["C023"]);
    with("print(s.to_json())", &["C023", "Tcp does not fit in JSON"]);
    with("let j: Json = {a: s}; print(j)", &["C023", "does not fit in JSON"]);
    with("print(\"1\".json::<Tcp>())", &["C023", "cannot be read from text", "only a builtin opens"]);
    with("s.close(1)", &["C022"]);
    with("s.clos()", &["C021", "fix: close"]);
    has("1.close()", &["C021"]);
    has("fn f(s: Tpc) { }\n1", &["C010", "fix: Tcp"]);
    has("struct Tcp { x: Int }\n1", &["C011", "is a type of the language"]);
    has("fn f(s: Tcp) requires { s.close(); true } { }\n1", &["C061"]);
}

#[test]
fn connections() {
    let starts = |source: &str, needs: &str| assert!(fixed(source).starts_with(needs), "{}", fixed(source));
    has("connect(\"Example.com:80\").close()", &["C060", "needs net(\"example.com:80\")"]);
    starts("let p = 1; connect(f\"localhost:{p}\").close()", "needs net(\"localhost\")\n");
    starts("let p = \"a\"; connect(p).close()", "needs net\n");
    starts("listen(\"127.0.0.1:80\").close()", "needs listen(\"80\")\n");
    starts("listen_udp(\"0.0.0.0:80\").close()", "needs listen(\"0.0.0.0:80\")\n");
    starts("udp().send_to(\"[::1]:53\", \"\")", "needs net(\"[::1]:53\")\n");
    has("needs net(\"localhost:80\")\nconnect(\"localhost:81\").close()", &["C060", "localhost:81 is not in needs"]);
    has("needs listen(\"80\")\nlisten(\"0.0.0.0:80\").close()", &["C060", "0.0.0.0:80 is not in needs listen(\"80\")"]);
    // One form for the same host, and a whole address stands for its port.
    has("needs net(\"127.0.0.1:9\")\nconnect(\"127.1:10\").close()", &["C060", "127.0.0.1:10 is not in needs"]);
    has("needs net(\"http://localhost:9\")\nconnect(\"localhost:10\").close()", &["C060", "localhost:10 is not in needs"]);
    has("needs net(\"https://localhost\")\nconnect(\"localhost:80\").close()", &["C060", "localhost:80 is not in needs"]);
    has("needs net(\"ñ.com\")\nconnect(\"n.com:80\").close()", &["C060", "n.com:80 is not in needs"]);
    has("needs net\nlisten(\"80\").close()", &["C060", "listen"]);
    has("needs lisen(\"80\")\n1", &["C010", "fix: listen"]);
    let with = |body: &str, wants: &[&str]| has(&format!("fn f(s: Tcp, u: Udp, l: Listener) {{ {body}; }}\n1"), wants);
    with("s.write(1)", &["C023", "Int cannot be sent, only Str and Bytes can", "str(...)"]);
    with("u.reply(\"a\", {a: 1})", &["C023", ".to_json()"]);
    with("s.write(s)", &["C023", "Tcp cannot be sent"]);
    with("s.read()", &["C022", "read"]);
    with("s.read(\"a\")", &["C023"]);
    with("l.read(1)", &["C021"]);
    with("s.wait(\"1\")", &["C023"]);
    has("fn f(s: Tcp) requires s.wait(1.0) { }\n1", &["C061"]);
}

/// A constant can be made from others, again and again. It never gets deeper or larger than what may be written.
#[test]
fn constants_have_an_end() {
    let chain = |n: usize, ty: &str, each: &str| {
        let more: String = (1..=n).map(|i| format!("const A{i}{ty} = {};\n", each.replace('X', &format!("A{}", i - 1)))).collect();
        format!("const A0{ty} = {};\n{more}A{n}", if ty == ": Str" { "\"0123456789abcdef\"" } else { "1" })
    };
    let deep = "a constant with more than 256 values inside of each other";
    has(&chain(257, ": Json", "[X]"), &["C023", "data nested deeper than 256 levels"]);
    has(&chain(257, ": Json", "{a: X}"), &["C023", "data nested deeper than 256 levels"]);
    has(&chain(130, ": Json", "[[X]]"), &["C023", "data nested deeper than 256 levels"]);
    has(&chain(257, "", "[X]"), &["C023", deep]);
    has(&chain(257, "", "(X, 1)"), &["C023", deep]);
    for (ty, each) in [(": Json", "[X, X]"), (": Json", "{a: X, b: X}"), ("", "[X, X]"), ("", "(X, X)")] {
        has(&chain(30, ty, each), &["C023", "a constant with more than 1000000 values"]);
        common::ok(&chain(15, ty, each));
    }
    has(&chain(30, ": Str", "X + X"), &["C023", "a constant with more than 1000000 bytes"]);
    has(&chain(30, ": [Int]", "X + X").replace("= 1;", "= [1];"), &["C023", "a constant with more than 1000000 values"]);
    common::ok(&chain(256, ": Json", "[X]"));
    // What is made from a wrong constant is not wrong as well.
    has("const A = 1 / 0\nconst B = A + 1\nconst C: Json = [B, -A]\nC", &["C023", "division by zero"]);
    // The same holds for the value of a parameter.
    has("const A = 1 / 0\nfn f(a: Int = A + 1, b: [Int] = [A]) -> Int { a }\nf()", &["C023", "division by zero"]);
    let last = |chain: String, ty: &str, value: &str| {
        let (lines, name) = chain.rsplit_once('\n').unwrap();
        format!("{lines}\nfn f(a: {ty} = {}) -> Int {{ 1 }}\nf()", value.replace('X', name))
    };
    has(&last(chain(256, ": Json", "[X]"), "Json", "[X]"), &["C023", "data nested deeper than 256 levels"]);
    has(&last(chain(15, ": Str", "X + X"), "Str", "X + X"), &["C023", "a constant with more than 1000000 bytes"]);
    common::ok(&last(chain(255, ": Json", "[X]"), "Json", "[X]"));
}

#[test]
fn imports_annotations_and_routes() {
    has("import wbe;\n1", &["C010", "no module \"wbe\"", "did you mean \"web\"?", "fix: web"]);
    has("@gget(\"/a\")\nfn f() -> HttpResponse { http_text(200, \"ok\") }\n1", &["C010", "unknown annotation @gget", "fix: get"]);
    has("@api(\"x\")\nfn f() { }\n1", &["C022", "@api takes no arguments"]);
    has("@get(\"/a\")\nstruct S { x: Int }\n1", &["C023", "@get only goes on `fn`"]);
    has("@get(\"users\")\nfn f() -> HttpResponse { http_text(200, \"ok\") }\n1", &["C023", "must start with `/`"]);
    has(
        "@get(\"/users/:id\")\nfn a() -> HttpResponse { http_text(200, \"a\") }\n\
         @get(\"/users/:uid\")\nfn b() -> HttpResponse { http_text(200, \"b\") }\n1",
        &["C011", "defined twice"],
    );
    has("web_serve(\"127.0.0.1:0\")", &["C060", "listen", "fix: needs listen(\"0\")"]);
    has(
        "needs listen(\"127.0.0.1:0\")\n\
         @get(\"/w\")\nfn w() -> HttpResponse { write(\"x.txt\", \"hi\"); http_text(200, \"ok\") }\n\
         web_serve(\"127.0.0.1:0\")",
        &["C060", "write"],
    );
    has("@ws(\"/ws\")\nfn ws_hook() { }\n1", &["C023", "@ws handler ws_hook must take (WebSocket)"]);
    has("@ws(\"/ws\")\nfn ws_hook(ws: WebSocket) -> Int { ws.close(); 1 }\n1", &["C023", "@ws handler ws_hook must return ()"]);
    has(
        "@ws(\"/ws\")\nfn a(ws: WebSocket) { ws.close(); }\n\
         @ws(\"/ws\")\nfn b(ws: WebSocket) { ws.close(); }\n1",
        &["C011", "route WS /ws is defined twice"],
    );
    let ok_prog = common::ok(
        "needs listen(\"127.0.0.1:0\")\nimport web, socket, service;\n\
         @controller(\"/api\")\n@get(\"/users/:id\")\nfn show(req: HttpRequest) -> HttpResponse { http_json(200, {id: req.params.get(\"id\").or(\"\")}) }\n\
         @ws(\"/ws\")\nfn ws_hook(ws: WebSocket) { while let Some(msg) = ws.recv() { ws.send(msg); } ws.close(); }\n\
         @service(\"Svc\")\nfn tick() -> Bool { false }\n\
         \"ok\"",
    );
    assert_eq!(ok_prog.routes.len(), 2);
    assert_eq!((ok_prog.routes[0].method.as_str(), ok_prog.routes[0].path.as_str()), ("GET", "/api/users/:id"));
    assert_eq!((ok_prog.routes[1].method.as_str(), ok_prog.routes[1].path.as_str()), ("WS", "/ws"));
}

#[test]
fn ssr_component_page_and_action_annotations() {
    has("@component\nstruct S { x: Int }\n1", &["C023", "@component only goes on `fn`"]);
    has("@component(\"x\")\nfn c() -> HtmlNode { text(\"hi\") }\n1", &["C022", "@component takes no arguments"]);
    has("@component\nfn c() -> Str { \"hi\" }\n1", &["C023", "@component c must return HtmlNode"]);
    has("@page(\"home\")\nfn p() -> HtmlNode { text(\"hi\") }\n1", &["C023", "must start with `/`"]);
    has("@action(\"/do\")\nfn a() -> Str { \"hi\" }\n1", &["C023", "must return HttpResponse or HtmlNode"]);
    has("@page(\"/x\")\nfn p(n: [Int]) -> HtmlNode { text(str(n)) }\n1", &["C023", "n would be the body, and GET has none"]);
    has("@page(\"/x\", \"a\", \"b\")\nfn p() -> HtmlNode { text(\"a\") }\n1", &["C022", "may take a title"]);
    has(
        "@page(\"/\")\nfn a() -> HtmlNode { text(\"a\") }\n\
         @get(\"/\")\nfn b() -> HttpResponse { http_text(200, \"b\") }\n1",
        &["C011", "defined twice"],
    );
    has(
        "@action(\"/save\")\nfn a() -> HtmlNode { text(\"a\") }\n\
         @post(\"/save\")\nfn b() -> HttpResponse { http_text(200, \"b\") }\n1",
        &["C011", "defined twice"],
    );
    let ok_prog = common::ok(
        "needs listen(\"127.0.0.1:0\")\nimport web;\n\
         @component\nfn badge() -> HtmlNode { el(\"span\", {:}, [text(\"ok\")]) }\n\
         @controller(\"/app\")\n@page(\"/\")\nfn home() -> HtmlNode { badge() }\n\
         @controller(\"/app\")\n@action(\"/inc\")\nfn inc(_req: HttpRequest) -> HtmlNode { badge() }\n\
         @page(\"/raw\")\nfn raw() -> HttpResponse { http_html(200, \"<p>ok</p>\") }\n\
         web_serve(\"127.0.0.1:0\")",
    );
    assert_eq!(ok_prog.routes.len(), 3);
    assert_eq!(
        (ok_prog.routes[0].method.as_str(), ok_prog.routes[0].path.as_str(), ok_prog.routes[0].wrap),
        ("GET", "/app", tanda_core::hir::RouteWrap::Page)
    );
    assert_eq!(
        (ok_prog.routes[1].method.as_str(), ok_prog.routes[1].path.as_str(), ok_prog.routes[1].wrap),
        ("POST", "/app/inc", tanda_core::hir::RouteWrap::Action)
    );
    assert_eq!(
        (ok_prog.routes[2].method.as_str(), ok_prog.routes[2].path.as_str(), ok_prog.routes[2].wrap),
        ("GET", "/raw", tanda_core::hir::RouteWrap::Page)
    );
}

#[test]
fn handlers_with_types_guards_and_a_status() {
    use tanda_core::hir::{RouteFrom::*, RouteGives};
    let program = common::ok(
        "struct New { name: Str }\n\
         fn check(req: HttpRequest) -> Option<HttpResponse> { None }\n\
         @put(\"/shops/:shop/items/{rest...}\")\n@status(202)\n@guard(\"check\")\n\
         fn f(shop: Int, rest: Str, req: HttpRequest, new: New, tag: Option<Str>, page: Int = 1) -> [New] { [new] }\n\
         @delete(\"/a\")\nfn g() { }\n1",
    );
    let route = &program.routes[0];
    let from: Vec<_> = route.params.iter().map(|p| (p.name.as_str(), p.from, p.default.is_some())).collect();
    assert_eq!(
        from,
        [
            ("shop", Path, false),
            ("rest", Path, false),
            ("req", Request, false),
            ("new", Body, false),
            ("tag", Query, false),
            ("page", Query, true)
        ]
    );
    assert_eq!((route.gives, route.status, route.around.guards.len()), (RouteGives::Data, Some(202), 1));
    assert_eq!(program.routes[1].gives, RouteGives::Nothing);

    let refused = |head: &str, tail: &str, words: &[&str]| {
        has(&format!("fn check(req: HttpRequest) -> Option<HttpResponse> {{ None }}\n{head}\nfn f{tail}\n1"), words)
    };
    refused("@post(\"/a\")", "(x: [Int], y: [Str]) -> Int { 1 }", &["C023", "x and y would both be the body"]);
    refused("@get(\"/a\")", "(x: [Int]) -> Int { 1 }", &["C023", "GET has none"]);
    refused("@post(\"/a\")", "(x: [Bytes]) -> Int { 1 }", &["C023", "[Bytes] cannot be read from JSON"]);
    refused("@get(\"/a/:id\")", "(idd: Int) -> Int { idd }", &["C023", "no parameter takes \"id\""]);
    refused("@get(\"/a/:id\")", "(id: Option<Int>) -> Int { 1 }", &["C023", "id is a part of the path"]);
    refused("@get(\"/a\")", "() -> Bytes { \"\".bytes() }", &["C023", "what fits in JSON, found Bytes"]);
    refused("@get(\"/a\")", "() -> HtmlNode { text(\"a\") }", &["C023", "a page is given by @page"]);
    refused("@get(\"/a\")\n@guard(\"chek\")", "() -> Int { 1 }", &["C010", "did you mean \"check\"?"]);
    refused("@get(\"/a\")\n@guard(\"f\")", "() -> Int { 1 }", &["C023", "must be a fn(HttpRequest) -> Option<HttpResponse>"]);
    refused(
        "@get(\"/a\")\n@guard(\"check\", \"admin\")",
        "() -> Int { 1 }",
        &["C023", "must be a fn(HttpRequest, Str) -> Option<HttpResponse>"],
    );
    // Which types would it get?
    refused(
        "fn any<T>(req: HttpRequest) -> Option<HttpResponse> { None }\n@get(\"/a\")\n@guard(\"any\")",
        "() -> Int { 1 }",
        &["C023", "must be a fn(HttpRequest) -> Option<HttpResponse>"],
    );
    refused("@get(\"/a\")\n@guard()", "() -> Int { 1 }", &["C022", "the name of a function"]);
    refused("@get(\"/a\")\n@status(99)", "() -> Int { 1 }", &["C022", "from 200 to 599"]);
    refused("@get(\"/a\")\n@status(201)", "() -> HttpResponse { http_text(200, \"\") }", &["C023", "has one already"]);
    // What a guard does is asked for as well.
    has(
        "needs listen(\"0\")\nfn log(req: HttpRequest) -> Option<HttpResponse> { write(\"log\", req.path); None }\n\
         @get(\"/a\")\n@guard(\"log\")\nfn f() -> Int { 1 }\nweb_serve(\"0\")",
        &["C060", "write"],
    );
}

/// The functions that the tests below name
const HOOKS: &str = "\
fn log(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse { next(req) }
fn check(req: HttpRequest) -> Option<HttpResponse> { None }
fn wrap(req: HttpRequest, next: fn() -> Json) -> Json { next() }
fn tag(req: HttpRequest, next: fn() -> HttpResponse) -> HttpResponse { next() }
fn problem(e: HttpError, req: HttpRequest) -> HttpResponse { http_json(e.status, e.message) }
fn late(e: Late, req: HttpRequest) -> HttpResponse { http_text(409, e.why) }
struct Late { why: Str }
";

#[test]
fn what_stands_around_a_route() {
    let program = common::ok(&format!(
        "{HOOKS}@controller(\"/api\")\n@filter(\"late\")\n@limit(\"body\", \"2 KB\")\nstruct Api {{}}\n\
         @controller(\"/\")\n@middleware(\"log\")\n@filter(\"problem\")\nstruct App {{}}\n\
         @get(\"/api/a\")\n@middleware(\"log\")\n@guard(\"check\")\n@interceptor(\"wrap\")\n@interceptor(\"tag\")\n@limit(\"time\", \"500 ms\")\n\
         fn a() -> Result<Int, Late> {{ Ok(1) }}\n@ws(\"/live\")\n@guard(\"check\")\nfn live(ws: WebSocket) {{ }}\n1"
    ));
    let paths: Vec<_> = program.places.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(paths, ["/", "/api"]);
    assert_eq!(program.places[1].around.body, Some(2048));
    let around = &program.routes[0].around;
    assert_eq!((around.middleware.len(), around.guards.len(), around.time), (1, 1, Some(500)));
    assert_eq!(around.interceptors.iter().map(|i| i.data).collect::<Vec<_>>(), [true, false]);
    assert_eq!(program.routes[1].around.guards.len(), 1);

    let refused = |head: &str, tail: &str, words: &[&str]| has(&format!("{HOOKS}{head}\n{tail}\n1"), words);
    let get = |attr: &str, words: &[&str]| refused(&format!("@get(\"/a\")\n{attr}"), "fn f() -> Int { 1 }", words);
    get("@middleware(\"lgo\")", &["C010", "no function \"lgo\" for @middleware, did you mean \"log\"?"]);
    get(
        "@middleware(\"check\")",
        &["C023", "the middleware check must be a fn(HttpRequest, fn(HttpRequest) -> HttpResponse) -> HttpResponse"],
    );
    get("@interceptor(\"log\")", &["C023", "the interceptor log must be a fn(HttpRequest, fn() -> Json) -> Json"]);
    get("@filter(\"check\")", &["C023", "the filter check must be a fn(HttpError, HttpRequest) -> HttpResponse"]);
    get("@filter(\"late\")\n@filter(\"late\")", &["C011", "a filter before late takes the same type"]);
    get("@limit(\"body\")", &["C022", "@limit takes what and how much"]);
    get("@limit(\"size\", \"1 KB\")", &["C010", "there are \"body\", \"time\", \"file\""]);
    for text in ["2", "s", "-2 s", "2 h", "0 s", "1.5 s", "99999999999999999999 s"] {
        get(&format!("@limit(\"time\", \"{text}\")"), &["C022", "\"2 s\", with ms, s or min"]);
    }
    get("@limit(\"body\", \"65 MB\")", &["C022", "more than the most", "64 MB"]);
    get("@limit(\"time\", \"1 s\")\n@limit(\"time\", \"2 s\")", &["C011", "is there twice"]);

    // An interceptor of data has nothing to do where there is none.
    refused("@page(\"/a\")\n@interceptor(\"wrap\")", "fn f() -> HtmlNode { text(\"a\") }", &["C023", "this handler gives none"]);
    refused("@ws(\"/a\")\n@middleware(\"log\")", "fn f(ws: WebSocket) { }", &["C023", "@middleware does not go with @ws"]);
    refused("@middleware(\"log\")\nenum E { A }", "", &["C023", "only goes on `fn` or on a `struct`"]);

    // What looks as if it protects something, and does not.
    refused("@guard(\"check\")", "fn f() -> Int { 1 }", &["C023", "@guard does nothing on f, which is no route"]);
    refused("@guard(\"check\")", "struct S {}", &["C023", "@guard on a struct needs @controller"]);
    let twice = "@controller(\"/a/:id\")\n@guard(\"check\")\nstruct A {}\n@controller(\"/a/{x}/\")\n@guard(\"check\")\nstruct B {}";
    refused(twice, "", &["C011", "/a/{x}/ has a struct with @controller already, in line 8"]);
    refused("@controller(\"/a/{rest...}\")\n@guard(\"check\")", "struct A {}", &["C023", "so it has no ..."]);
}

#[test]
fn an_error_of_a_handler_has_a_filter() {
    let of = |place: &str, path: &str| {
        format!("{HOOKS}@controller(\"{place}\")\n@filter(\"late\")\nstruct P {{}}\n@get(\"{path}\")\nfn f() -> Result<Int, Late> {{ Ok(1) }}\n1")
    };
    for (place, path) in [("/", "/a"), ("/a", "/a"), ("/a", "/a/b"), ("/a/", "/a/b"), ("/:x", "/a/b"), ("/:x", "/:y/b")] {
        common::ok(&of(place, path));
    }
    // A place that covers only some of its requests is not enough.
    for (place, path) in [("/a", "/ab"), ("/a/b", "/a"), ("/a", "/:x"), ("/a", "/{rest...}")] {
        has(&of(place, path), &["C023", "no filter takes the Late of this Result", "fn(Late, HttpRequest) -> HttpResponse"]);
    }
    // These need none.
    for error in ["HttpError", "HttpResponse"] {
        common::ok(&format!("@get(\"/a\")\nfn f() -> Result<Int, {error}> {{ Ok(1) }}\n1"));
    }
    has("@get(\"/a\")\nfn f() -> Result<Int, Str> { Ok(1) }\n1", &["C023", "no filter takes the Str"]);
}

#[test]
fn what_stands_around_a_route_is_asked_for_too() {
    let code = "needs listen(\"0\")\n@controller(\"/\")\n@middleware(\"log\")\nstruct App {}\n\
         fn log(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse { append(\"log\", req.path); next(req) }\n\
         web_serve(\"0\")";
    has(code, &["C060", "write"]);
    // The routes may do anything, so this is no contract.
    has("fn f() -> Int requires web_ask(\"GET\", \"/\", \"\", {:}).status == 200 { 1 }\nf()", &["C061"]);
    common::ok("web_ask(\"GET\", \"/\", \"\", {:}).status");
}

/// SQL that stands in the program is compared with what it is given.
#[test]
fn parameters_of_sql() {
    let run = |sql: &str, given: &str| format!("let db = sqlite(\":memory:\"); db.run(\"{sql}\", {given})");
    has(&run("select @nme", "{name: 1}"), &["C020", "no field \"nme\" is in {name}", "fix: @name"]);
    assert_eq!(fixed(&run("select @nme", "{name: 1}")), run("select @name", "{name: 1}"));
    has(&run("select @a", "{b: 1}"), &["C020", "no field \"a\" is in {b}"]);
    has(&run("select @a", "{a: 1, b: 2}"), &["C020", "does not use \"b\": it has @a"]);
    has(&run("select 1", "{a: 1}"), &["C020", "it has no parameters"]);
    has(&run("select 1", "7"), &["C022", "no parameter for this Int"]);
    has(&run("select @a, @b", "7"), &["C022", "2 parameters, @a, @b: give a record"]);
    has("let db = sqlite(\":memory:\"); db.run(\"select @a\")", &["C022", "the SQL has @a", "add {a: ...}"]);
    has("let db = sqlite(\":memory:\"); let n = 1; db.query(f\"select {n}\")", &["C023", "write @id"]);
    has("let db = sqlite(\":memory:\"); let n = \"x\"; db.query(\"select \" + n)", &["C023", "write @id"]);
    has(&run("select @a", "[{b: 1}]"), &["C020", "no field \"a\""]);
    has(&run("select @a", "|x: Int| x"), &["C023", "cannot be the parameters of SQL"]);
    has(&run("select @a", "db"), &["C023", "Db cannot be the parameters of SQL"]);
    has("let db = sqlite(\":memory:\"); db.query::<fn(Int) -> Int>(\"select 1\")", &["C023", "a row of a database is a struct"]);
    has("let db = sqlite(\":memory:\"); db.many::<[Int]>(\"select 1\")", &["C023", "a tuple with a list or an Option for each statement"]);
    has("let db = sqlite(\"a.db\"); 1", &["C060", "fix: needs write(\"a.db\")"]);
    // A model may have more than one statement needs, one value stands alone, and what is a text or a comment has no parameters.
    ok("struct User { id: Int, name: Str }\nlet db = sqlite(\":memory:\"); db.run(\"select @id\", User { id: 1, name: \"\" })");
    ok(&run("select @id, '@no' -- @no", "7"));
    ok(&run("select @a in @a", "{a: [1, 2]}"));
    ok("let db = sqlite(\":memory:\"); let id = 7; db.one::<Int>(\"select @id\", {id})");
    ok("let db = sqlite(\":memory:\"); let by = \"select 1 order by \" + \"1\"; db.query(by)");
    ok("let db = sqlite(\":memory:\"); let m = {\"a\": 1}; db.query(\"select @a\", m)");
    // Constants that are joined are as sure as one text, and are looked at like it.
    let joined = |name: &str| {
        format!("const ALL: Str = \"select 1 as a\";\nlet db = sqlite(\":memory:\"); db.query(ALL + \" where 1 = @{name}\", {{id: 1}})")
    };
    ok(&joined("id"));
    has(&joined("di"), &["C020", "no field \"di\" is in {id}"]);
    ok("let db = sqlite(\":memory:\"); let r: [(Int, Str)] = db.query(\"select 1, 'a'\"); r");
}

/// The services that the tests below ask for
const SERVICES: &str = "\
struct Settings { name: Str }
struct Hits { all: Shared<{Str: Int}> }
struct User { name: Str }
@singleton
fn hits(s: Settings) -> Hits { Hits { all: shared({:}) } }
@singleton
fn settings() -> Result<Settings, Str> { Ok(Settings { name: \"a\" }) }
@scoped
fn user(req: HttpRequest, hits: Hits) -> Result<User, HttpError> { Ok(User { name: req.path }) }
";

#[test]
fn services_are_asked_for_by_their_type() {
    use tanda_core::hir::{Asks, RouteFrom};
    let program = common::ok(&format!(
        "{SERVICES}@post(\"/a/:id\")\n@guard(\"check\")\nfn f(user: User, id: Int, body: [Int], hits: Hits, page: Int = 1) -> Int {{ 1 }}\n\
         fn check(req: HttpRequest, user: User) -> Option<HttpResponse> {{ None }}\n\
         @ws(\"/live\")\nfn live(ws: WebSocket, user: User) {{ }}\n1"
    ));
    // Each one is after those that it is made from.
    let services: Vec<_> = program.services.iter().map(|s| (s.gives.to_string(), s.scoped, s.can_fail, s.params.clone())).collect();
    assert_eq!(
        services,
        [
            ("Settings".into(), false, false, vec![]),
            ("Hits".into(), false, false, vec![Asks::Service(0)]),
            ("User".into(), true, true, vec![Asks::Request, Asks::Service(1)]),
        ]
    );
    let from: Vec<_> = program.routes[0].params.iter().map(|p| p.from).collect();
    assert_eq!(from, [RouteFrom::Service(2), RouteFrom::Path, RouteFrom::Body, RouteFrom::Service(1), RouteFrom::Query]);
    assert_eq!(program.routes[0].around.guards[0].services, [2]);
    assert_eq!(program.routes[1].params[0].from, RouteFrom::Service(2));
}

#[test]
fn a_service_that_cannot_be_made_is_refused() {
    let refused = |code: &str, words: &[&str]| has(&format!("{SERVICES}{code}\n1"), words);
    refused(
        "struct B { b: Int }\n@singleton\nfn b(user: User) -> B { B { b: 1 } }",
        &["C023", "it is made once, and user for each request"],
    );
    refused("struct B { b: Int }\n@singleton\nfn b(req: HttpRequest) -> B { B { b: 1 } }", &["C023", "made before the first request"]);
    refused("struct B { b: Int }\n@singleton\nfn b(b: B) -> B { b }", &["C023", "it asks for itself"]);
    let circle =
        "struct B { b: Int }\nstruct C { c: Int }\n@scoped\nfn b(c: C) -> B { B { b: 1 } }\n@scoped\nfn c(b: B) -> C { C { c: 1 } }";
    refused(circle, &["C023", "it is made from what b gives, which is made from this one"]);
    refused("struct B { b: Int }\nstruct C { c: Int }\n@scoped\nfn b(c: C) -> B { B { b: 1 } }", &["C023", "gives the C of c"]);
    refused("struct B { b: Int }\n@singleton\nfn b(n: Int = 1) -> B { B { b: 1 } }", &["C023", "no parameters with a value"]);
    refused("@singleton\nfn other() -> User { User { name: \"b\" } }", &["C011", "user makes a User already"]);
    for ty in ["Int", "Option<Str>", "[User]", "{a: Int}", "HttpRequest", "HttpResponse", "Json", "WebSocket"] {
        refused(&format!("@scoped\nfn b() -> {ty} {{ fail(\"\") }}"), &["C023", "whoever asks for a service only says its type"]);
    }
    refused("struct B { b: Int }\n@scoped\nfn b() -> Result<B, Str> { Err(\"\") }", &["C023", "only an HttpError or an HttpResponse"]);
    refused("@singleton\nstruct B { b: Int }", &["C023", "@singleton goes on a `fn` that makes the value"]);
    refused("struct B { b: Int }\n@singleton(\"b\")\nfn b() -> B { B { b: 1 } }", &["C022", "takes no arguments"]);
    refused("struct B { b: Int }\n@singleton\n@scoped\nfn b() -> B { B { b: 1 } }", &["C011", "b has @singleton already"]);
    refused("struct B { b: Int }\n@get(\"/b\")\n@scoped\nfn b() -> B { B { b: 1 } }", &["C023", "cannot be a route too"]);

    // Who asks for one that is not there
    refused("struct B { b: Int }\n@get(\"/a\")\nfn f(b: B) -> Int { 1 }", &["C023", "or what a function with @singleton or @scoped gives"]);
    refused("@get(\"/a\")\nfn f(user: User = User { name: \"\" }) -> Int { 1 }", &["C023"]);
    refused("struct B { b: Int }\n@ws(\"/a\")\nfn f(ws: WebSocket, b: B) { }", &["C023", "and services after it"]);
    let guard = "@get(\"/a\")\n@guard(\"g\")\nfn f() -> Int { 1 }\n";
    refused(
        &format!("{guard}struct B {{ b: Int }}\nfn g(req: HttpRequest, b: B) -> Option<HttpResponse> {{ None }}"),
        &["C023", "the guard g takes a B, and no function"],
    );
    refused(
        &format!("{guard}fn g(user: User) -> Option<HttpResponse> {{ None }}"),
        &["C023", "must be a fn(HttpRequest)", "Services can follow"],
    );
    // A filter is there for what went wrong.
    let filter = "@get(\"/a\")\n@filter(\"p\")\nfn f() -> Int { 1 }\n";
    refused(
        &format!("{filter}fn p(e: HttpError, req: HttpRequest, user: User) -> HttpResponse {{ http_text(e.status, \"\") }}"),
        &["C023", "p is asked when something went wrong, so it cannot take the User"],
    );
    common::ok(&format!(
        "{SERVICES}{filter}fn p(e: HttpError, req: HttpRequest, s: Settings) -> HttpResponse {{ http_text(e.status, \"\") }}\n1"
    ));
    // What they touch is asked for, also when no route takes them.
    has(
        "needs listen(\"0\")\nstruct B { b: Str }\n@singleton\nfn b() -> B { B { b: env(\"B\").or(\"\") } }\nweb_serve(\"0\")",
        &["C060", "env(\"B\")"],
    );
}

#[test]
fn only_data_is_shared() {
    has("let s = shared(|x: Int| x + 1);", &["C023", "cannot be shared, because there is a function in it"]);
    has("let s = shared([shared(1)]);", &["C023", "cannot be shared, because there is another Shared in it"]);
    has("struct S { s: Shared<fn(Int) -> Int> }", &["C023", "cannot be shared"]);
    has("let s: Shared = shared(1);", &["C022", "Shared takes 1 type"]);
    has("struct Shared { a: Int }", &["C011", "is a type of the language"]);
    has("shared(1).to_json()", &["C023", "does not fit in JSON"]);
    has("let s = shared(1); s.push(2);", &["C023", "expected Shared<[_]>, found Shared<Int>"]);
    has("let s = shared(1); s.modify(|n| n + 1);", &["C021", "it has get, set, update"]);
    has("fn f(s: Shared<Int>) requires s.get() > 0 { }", &["C061"]);
    has("@post(\"/a\")\nfn f(s: Shared<Int>) -> Int { 1 }", &["C023", "cannot be read from JSON"]);
    let program = common::ok("let s = shared([]); s.push(2); s");
    assert_eq!(program.main.body.ty.to_string(), "Shared<[Int]>");
}

#[test]
fn rules_of_fields() {
    let field = |text: &str, says: &[&str]| has(&format!("struct A {{ {text} }}"), says);
    field("@min(\"x\") a: Int", &["C022", "@min of a says a whole number"]);
    field("@min(1.5) a: Int", &["C022", "a whole number"]);
    field("@min a: Int", &["C022"]);
    field("@max(-1) a: Str", &["C022"]);
    field("@max(1) a: Bool", &["C023", "@max is for a number, a text, a list or a map"]);
    field("@email a: Int", &["C023", "@email is for a text"]);
    field("@filled a: [Str]", &["C023", "@filled is for a text"]);
    field("@pattern(\"(\") a: Str", &["C022", "unclosed group"]);
    field("@pattern a: Str", &["C022"]);
    field("@min(3) @max(2) a: Int", &["C022", "no value fits"]);
    field("@min(1) @min(2) a: Int", &["C011"]);
    field("@min(3) a: Int = 1", &["C022", "the value that a has when it is left out breaks its own rule: it is less than 3"]);
    field("@mail a: Str", &["C010", "no rule @mail"]);
    has("@min(1) struct A { a: Int }", &["C023"]);
    has("@email fn a() { }", &["C023"]);
    let program = common::ok("struct A { @min(-1.5, \"more\") @max(2) a: Option<Float>, b: Int, @max(3) c: {Str: Int} }\n1");
    assert_eq!(program.rules[0].fields.len(), 2);
}

#[test]
fn rules_beside_methods() {
    let program = common::ok(
        "@check(\"c\") struct A { @min(1) a: Int, @max(2) b: Str, fn c(self) -> Int { self.a } }\n\
         fn c(a: A) -> {Str: Str} { if a.c() > 9 { {\"a\": \"big\"} } else { {:} } }\n1",
    );
    assert_eq!((program.rules[0].fields.len(), program.rules[0].checks.len()), (2, 1));
    has("@check(\"c\") struct A { a: Int, fn c(self) -> Int { self.a } }", &["C010", "no function \"c\" for @check"]);
}

#[test]
fn rules_of_the_whole_value() {
    has("@check(\"no\") struct A { a: Int }", &["C010", "no function \"no\" for @check"]);
    has("@check struct A { a: Int }", &["C022"]);
    has("@check(\"c\") struct A { a: Int }\nfn c(a: A) -> Bool { true }", &["C023", "must be a fn(A) -> {Str: Str}"]);
    has("@check(\"c\") struct A { a: Int }\nfn c(a: A, b: Int) -> {Str: Str} { {:} }", &["C023", "it only gets the value"]);
    has("@check(\"c\") fn c() { }", &["C023"]);
    has("@check(\"c\") struct A<T> { a: T }\nfn c(a: A<Int>) -> {Str: Str} { {:} }", &["C0"]);
    // What it touches is asked for.
    has(
        "needs listen(\"0\")\n@check(\"c\") struct A { a: Str }\nfn c(a: A) -> {Str: Str} { if env(\"B\").is_some() { {:} } else { {\"a\": \"no\"} } }\nweb_serve(\"0\")",
        &["C060"],
    );
}

#[test]
fn services_are_replaced_in_tests_only() {
    has(&(SERVICES.to_string() + "web_use(User { name: \"a\" });"), &["C023", "so only a `test` calls it"]);
    has(
        &(SERVICES.to_string() + "fn f() { web_use(User { name: \"a\" }) }\nfn g() { f() }\n@get(\"/a\") fn a() { g() }"),
        &["C023", "so only a `test` calls it"],
    );
    has(&(SERVICES.to_string() + "test \"a\" { web_use(1); }"), &["C023", "no function with @singleton or @scoped gives a Int"]);
    let behind = "interface I { fn a(self) -> Int; }\nstruct R: I { fn a(self) -> Int { 1 } }\n@singleton\nfn i() -> I { R { } }\n";
    has(
        &format!("{behind}test \"a\" {{ web_use(R {{ }}); }}"),
        &["C023", "the service is a I, so give it one: let other: I = ...; web_use(other)"],
    );
    common::ok(&format!("{SERVICES}test \"a\" {{ web_use(User {{ name: \"a\" }}); let f = || web_use(User {{ name: \"b\" }}); f(); g() }}\nfn g() {{ web_use(User {{ name: \"c\" }}) }}\n1"));
}

/// In a route that takes the body as bytes `req.body` is empty, so whoever reads it there would check nothing.
#[test]
fn nobody_reads_the_text_of_a_body_that_is_taken_as_bytes() {
    let raw = "@post(\"/raw\")\nfn raw(data: Bytes) -> Int { data.len() }\n1";
    let guard = |body: &str| format!("fn g(req: HttpRequest) -> Option<HttpResponse> {{ {body} }}\n@guard(\"g\")\n{raw}");
    let words = ["C023", "g reads req.body", "POST /raw", "Bytes"];
    has(&guard("if req.body.len() > 4 { Some(http_text(413, \"big\")) } else { None }"), &words);
    // Also when it goes a longer way to it.
    has(&guard("let other = req; if other.path == \"\" { Some(http_text(413, other.body)) } else { None }"), &words);
    has(&guard("if [1].any(|x| req.body == \"\") { None } else { None }"), &words);
    has(
        &format!("fn size(r: HttpRequest) -> Int {{ r.body.len() }}\n{}", guard("if size(req) > 4 { None } else { None }")),
        &["size reads"],
    );
    has(&guard("print(req); None"), &words);
    has(
        &format!("fn m(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse {{ print(req.body); next(req) }}\n@middleware(\"m\")\n{raw}"),
        &["C023", "m reads req.body"],
    );
    // On a place above the route, also when only some of its requests are below that place.
    let place = "fn g(req: HttpRequest) -> Option<HttpResponse> { if req.body == \"\" { None } else { None } }
@guard(\"g\")\n@controller(\"/files/admin\")\nstruct Admin {}\n";
    has(&format!("{place}@post(\"/files/:name\")\nfn f(name: Str, data: Bytes) -> Int {{ 1 }}\n1"), &["C023", "g reads req.body"]);
    has(
        "@post(\"/a\")\nfn f(req: HttpRequest, data: Bytes) -> Int { req.body.len() }\n1",
        &["C023", "f reads req.body", "Bytes parameter"],
    );
    has(
        "struct Who { n: Int }\n@scoped\nfn who(req: HttpRequest) -> Who { Who { n: req.body.len() } }\n@post(\"/a\")\nfn f(who: Who, data: Bytes) -> Int { 1 }\n1",
        &["C023", "who reads req.body"],
    );
    // What looks at the rest of the request is fine, and so is the body in a route that takes text.
    common::ok(
        "fn g(req: HttpRequest) -> Option<HttpResponse> { if header(req) == None && http_cookies(req).len() == 0 && http_bearer(req) == None { None } else { None } }
fn header(r: HttpRequest) -> Option<Str> { r.headers.get(\"x\") }
fn m(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse { next(HttpRequest { headers: {\"a\": \"b\"}, ..req }) }
@guard(\"g\")\n@middleware(\"m\")\n@post(\"/raw\")\nfn raw(req: HttpRequest, data: Bytes) -> Str { req.path + req.method }
fn t(req: HttpRequest) -> Option<HttpResponse> { if req.body == \"\" { None } else { None } }
@guard(\"t\")\n@post(\"/text\")\nfn text_of(req: HttpRequest) -> Str { req.body }
1",
    );
}

#[test]
fn a_route_takes_files_as_the_body_or_as_fields_of_it() {
    for fine in [
        "@post(\"/a\")\nfn f(file: Upload) -> Str { file.name + file.type }",
        "@post(\"/a\")\nfn f(file: Option<Upload>) -> Int { 1 }",
        "@post(\"/a\")\nfn f(files: [Upload]) -> Int { files.len() }",
        "struct New { title: Str, n: Option<Int>, photo: Upload, more: [Upload] }\n@post(\"/a\")\nfn f(new: New) -> Int { new.photo.data.len() }",
        "struct New { photo: Upload }\n@post(\"/a\")\nfn f(new: Result<New, Form>) -> Int { 1 }",
        "@post(\"/a\")\n@limit(\"parts\", \"5\")\n@limit(\"file\", \"2 MB\")\n@limit(\"part header\", \"1 KB\")\nfn f(file: Upload) -> Int { 1 }",
        "struct Upload { n: Int }\n@post(\"/a\")\nfn f(mine: Upload) -> Int { mine.n }",
    ] {
        ok(&format!("{fine}\n1"));
    }
    has("@get(\"/a\")\nfn f(file: Upload) -> Int { 1 }\n1", &["C023", "file would be the body, and GET has none"]);
    has("@post(\"/a\")\nfn f(a: Upload, b: Upload) -> Int { 1 }\n1", &["C023", "would both be the body"]);
    // A form that may be wrong has a struct for its fields: the fields of Upload itself are not those of a form.
    has("@post(\"/a\")\nfn f(file: Result<Upload, Form>) -> Int { 1 }\n1", &["C023", "has a struct for its fields and not Upload"]);
    has("struct In { u: Upload }\nstruct Out { in: In }\n@post(\"/a\")\nfn f(new: Out) -> Int { 1 }\n1", &["C023", "deeper inside"]);
    has("@post(\"/a\")\nfn f(new: {Str: Upload}) -> Int { 1 }\n1", &["C023", "deeper inside"]);
    has("struct New { u: Upload, at: Bytes }\n@post(\"/a\")\nfn f(new: New) -> Int { 1 }\n1", &["C023", "at of New is a Bytes"]);
    has("@post(\"/a\")\nfn f(file: Upload) -> Upload { file }\n1", &["C023"]);
    has("fn f(file: Upload) -> Str { to_json(file) }\n1", &["C023"]);
    // req.body is empty there, so a check of it would check nothing.
    has("@post(\"/a\")\nfn f(req: HttpRequest, file: Upload) -> Int { req.body.len() }\n1", &["C023", "takes files"]);
    let guard = "fn g(req: HttpRequest) -> Option<HttpResponse> { if req.body == \"\" { None } else { None } }\n";
    has(&format!("{guard}@post(\"/a\")\n@guard(\"g\")\nfn f(file: Upload) -> Int {{ 1 }}\n1"), &["C023", "g reads req.body"]);
    has("@post(\"/a\")\n@limit(\"file\", \"1 MB\")\nfn f(data: Bytes) -> Int { 1 }\n1", &["C023", "takes no Upload"]);
    has("@post(\"/a\")\n@limit(\"parts\", \"1001\")\nfn f(file: Upload) -> Int { 1 }\n1", &["C022", "1000"]);
    has("@post(\"/a\")\n@limit(\"parts\", \"0\")\nfn f(file: Upload) -> Int { 1 }\n1", &["C022"]);
    has("@post(\"/a\")\n@limit(\"file\", \"65 MB\")\nfn f(file: Upload) -> Int { 1 }\n1", &["C022", "64 MB"]);
}

#[test]
fn a_job_has_a_beat_and_takes_only_services() {
    let job = |at: &str, rest: &str| format!("{at}\nfn j({rest}\n1");
    for at in [
        "@every(\"30\")",
        "@every(\"0 s\")",
        "@every(\"99 ms\")",
        "@every(\"367 d\")",
        "@every(\"-1 s\")",
        "@every(\"1.5 s\")",
        "@every",
        "@every(\"1 s\", \"2 s\")",
    ] {
        has(&job(at, ") {}"), &["C022", "@every takes how long"]);
    }
    common::ok(&job("@every(\"100 ms\")", ") {}"));
    common::ok(&job("@every(\"366 d\")", ") {}"));
    common::ok(&job("@every(\"2 min\")", ") -> Result<(), Str> { Ok(()) }"));
    has(&job("@every(\"1 s\")", ") -> Int { 1 }"), &["C023", "nobody to give a Int to"]);
    has(&job("@every(\"1 s\")", "n: Int) {}"), &["C023", "all that it takes are services"]);
    has(&job("@every(\"1 s\")", "req: HttpRequest) {}"), &["C023", "all that it takes are services"]);
    has(&job("@every(\"1 s\")\n@every(\"2 s\")", ") {}"), &["C011", "has @every already"]);
    has(&job("@every(\"1 s\")\n@get(\"/j\")", ") {}"), &["C023", "cannot be @get too"]);
    let both = common::errors(&job("@every(\"1 s\")\n@singleton", ") {}"));
    assert!(both.iter().any(|d| d.code == "C023" && d.msg.contains("cannot be @singleton")), "{}", both[0].msg);
    has(&job("@every(\"1 s\")\n@guard(\"g\")", ") {}"), &["C023", "no route"]);
    has("@every(\"1 s\") struct S { a: Int }\n1", &["C023", "@every goes on the `fn`"]);
    let made = "struct U { name: Str }\n@scoped fn user(req: HttpRequest) -> U { U { name: req.path } }\nstruct D { u: U }\n@scoped fn d(u: U) -> D { D { u: u } }\n";
    has(&format!("{made}@every(\"1 s\") fn j(d: D) {{}}\n1"), &["C023", "no request", "is made from one"]);
    // What a job touches has to be declared, as for a handler.
    has("@every(\"1 s\") fn j() { write(\"a.txt\", \"x\") }\n1", &["C060", "write"]);
}

#[test]
fn only_tests_move_the_time_of_jobs() {
    let job = "@every(\"1 s\") fn j() {}\n";
    has(&format!("{job}web_tick(1);"), &["C023", "so only a `test` calls it"]);
    has(&format!("{job}@every(\"1 s\") fn k() {{ web_tick(1) }}\n1"), &["C023", "so only a `test` calls it"]);
    has(&format!("{job}@get(\"/a\") fn a() {{ web_tick(1) }}\n1"), &["C023", "so only a `test` calls it"]);
    common::ok(&format!("{job}fn later() {{ web_tick(1) }}\ntest \"a\" {{ later(); web_tick(2) }}\n1"));
}
