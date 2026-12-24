//! Every code of the checker, with its message and its fix.
mod common;
use common::{error, errors, fixed, ok, value};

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
    has("enum Shape { Circle, Box }\nCircle", &["C010", "Shape::Circle", "fix: Shape::Circle"]);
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
    has("print(1, 2)", &["C022"]);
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
    assert_eq!(fixed("fn f(n: Int) -> Int { n += 1; n }\nf(1)"), "fn f(mut n: Int) -> Int { n += 1; n }\nf(1)");
    // Changing a copy that nobody gets back would be no repair.
    assert_eq!(fixed("fn f(xs: [Int]) { xs.push(1); }"), "fn f(xs: &mut [Int]) { xs.push(1); }");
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
fn one_mistake_is_one_message() {
    has("let x = nothing(1); let y = x.a.b(2) + 1; for z in y { print(z.q); } match y { 1 => 2 }", &["C010"]);
    has("let xs = [1].fliter(|x| x.a); xs.map(|x| x.b).sum()", &["C021"]);
    has("let f = |x| x.lne(); f(\"a\")", &["C021", "fix: len"]);
    has("fn f(x: Foo) -> Int { x.a }", &["C010"]);
    // Two that have nothing to do with each other are two.
    assert_eq!(errors("let a: Int = \"x\"; let b: Str = 1; a").len(), 2);
    // A message is one line, also when it quotes several.
    has("let n = map(|x| {\n  x + 1\n})", &["map is a method: write xs.map(|x| { x + 1 }) for what xs is here"]);
    // Not more than ten
    let many: String = (0..50).map(|i| format!("let a{i}: Int = \"x\";\n")).collect();
    assert_eq!(errors(&many).len(), 10);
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
    for (ty, each) in [(": Json", "[X, X]"), (": Json", "{a: X, b: X}"), ("", "[X, X]")] {
        has(&chain(30, ty, each), &["C023", "a constant with more than 1000000 values"]);
        common::ok(&chain(15, ty, each));
    }
    // Here the type doubles as well, and that has a smaller limit.
    has(&chain(30, "", "(X, X)"), &["C023", "this type has more than 2,000 parts"]);
    common::ok(&chain(9, "", "(X, X)"));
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

/// A repair must not turn a change of the caller's value into one of a copy that nobody sees.
#[test]
fn a_changed_parameter_is_repaired_by_its_result() {
    let p = "struct P { life: Int }\n";
    let lent = |from: &str, to: &str| assert_eq!(fixed(&format!("{p}{from}\n1")), format!("{p}{to}\n1"));
    lent("fn hit(p: P, n: Int) -> Bool { p.life -= n; p.life > 0 }", "fn hit(p: &mut P, n: Int) -> Bool { p.life -= n; p.life > 0 }");
    lent("fn hit(p: &P) -> Int { p.life -= 1; p.life }", "fn hit(p: &mut P) -> Int { p.life -= 1; p.life }");
    lent("fn hit(p: P) { p.life -= 1; }", "fn hit(p: &mut P) { p.life -= 1; }");
    lent("fn next(xs: [Int]) -> Option<Int> { xs.push(1); xs.last() }", "fn next(xs: &mut [Int]) -> Option<Int> { xs.push(1); xs.last() }");
    lent("fn put<T>(xs: [T], x: T) -> Int { xs.push(x); xs.len() }", "fn put<T>(xs: &mut [T], x: T) -> Int { xs.push(x); xs.len() }");
    // The result has the type of the parameter, so the copy can be meant.
    lent("fn hit(p: P) -> P { p.life -= 1; p }", "fn hit(mut p: P) -> P { p.life -= 1; p }");
    lent("fn add<T>(xs: [T], x: T) -> [T] { xs.push(x); xs }", "fn add<T>(mut xs: [T], x: T) -> [T] { xs.push(x); xs }");
    lent("fn hit(p: (Int, Int)) -> Int { p.0 -= 1; p.0 }", "fn hit(p: &mut (Int, Int)) -> Int { p.0 -= 1; p.0 }");
    // A number or a text is a copy for everybody.
    lent("fn half(n: Int) -> Float { n -= 1; n / 2.0 }", "fn half(mut n: Int) -> Float { n -= 1; n / 2.0 }");
    lent("fn wait(n: Int) { while n > 0 { n -= 1; } }", "fn wait(mut n: Int) { while n > 0 { n -= 1; } }");
    lent("fn size(s: &str) -> Int { s += \"é\"; s.len() }", "fn size(mut s: &str) -> Int { s += \"é\"; s.len() }");
    // A second repair is for the call.
    let first = fixed("fn hit(n: [Int]) -> Bool { n.push(1); n.len() > 3 }\nlet mut a = [5]; hit(a); a");
    assert_eq!(fixed(&first), "fn hit(n: &mut [Int]) -> Bool { n.push(1); n.len() > 3 }\nlet mut a = [5]; hit(&mut a); a");
}

/// Each program, and what it gives in Rust when its author adds what the compiler asks for. With its repairs it gives the same, or there
/// is none for it. `-`: Rust has two ways, so there must be no repair.
#[test]
fn a_repair_does_not_change_the_result() {
    let foes = "struct Foe { life: Int }\nimpl Foe { fn hit(&mut self, n: Int) -> Int { self.life -= n; self.life } }\nlet mut xs = [Foe { life: 5 }, Foe { life: 7 }]; let mut i = 0;\n";
    let mut repaired = 0;
    for (source, want) in [
        // A name for a place
        ("let e = &mut xs[0]; e.life -= 3; xs[0].life", "2"),
        ("let e = &mut xs[0]; e.life -= 3; e.life", "2"),
        ("let mut e = &mut xs[0]; e.life -= 3; if e.life <= 2 { \"dead\" } else { \"alive\" }", "\"dead\""),
        ("let e = &mut xs[i]; i += 1; e.life -= 3; (xs[0].life, xs[1].life)", "(2, 7)"),
        ("let e = &mut xs[i]; e.life -= 3; i += 1; (xs[0].life, xs[1].life)", "(2, 7)"),
        ("let e = &mut xs[i]; while i < 1 { e.life -= 3; i += 1; } (xs[0].life, xs[1].life)", "(2, 7)"),
        ("let e = &mut xs[i]; for k in 0..2 { e.life -= k; if k == 0 { i = 1; } } (xs[0].life, xs[1].life)", "(4, 7)"),
        ("let e = &mut xs[i]; { let i = 1; e.life -= i; } (xs[0].life, xs[1].life)", "(4, 7)"),
        ("let e = &mut xs[i]; let n = e.hit(1); (n, xs[0].life)", "(4, 4)"),
        ("fn next(n: &mut Int) -> Int { n += 1; n }\nlet e = &mut xs[next(&mut i)]; e.life -= 3; (i, xs[1].life)", "(1, 4)"),
        // A parameter
        ("fn inc(n: Int) { n += 1; }\ninc(i); i", "-"),
        ("fn inc(n: Int) { n = n + 1; }\ninc(i); i", "-"),
        ("fn add(s: Str, x: Str) { s += x; }\nlet mut s = \"é\"; add(s, \"b\"); s", "-"),
        ("fn inc(n: Int) { print(n); n += 1; }\ninc(i); i", "-"),
        ("fn inc(n: Int) -> Int { n += 1; n }\n(inc(i), i)", "(1, 0)"),
        ("fn down(n: Int) -> Int { let mut sum = 0; while n > 0 { sum += n; n -= 1; } sum }\ndown(3)", "6"),
        ("fn down(n: Int) -> Int { let mut sum = 0; loop { if n == 0 { return sum; } sum += 1; n -= 1; } }\ndown(3)", "3"),
        // The items of a list, and what a case holds
        ("for x in xs { x.life += 1; } xs[0].life", "6"),
        ("let mut out = []; let mut ys = [1, 2]; for x in ys { x += 1; out.push(x); } (ys, out)", "-"),
        ("let ys = [1, 2]; for x in ys { print(x); x += 1; } ys", "[2, 3]"),
        ("let mut o = Some(1); if let Some(n) = o { n += 1; print(n); } o", "-"),
        ("let mut o = Some(1); match o { Some(n) => { n += 1; n } None => 0 }", "-"),
        ("let mut o = Some([1]); match o { Some(n) => n.push(2), None => {} } o", "Some([1, 2])"),
        ("let mut ys = [[1, 2]]; for y in ys { let last = y.pop(); print(last); } ys", "[[1]]"),
        // Nobody reads what a lambda changes.
        ("[1, 2].each(|x| { x += 1; }); i", "-"),
        ("[1, 2].map(|x| { x += 1; x })", "[2, 3]"),
        ("let ys = [1]; ys.push(2); ys", "[1, 2]"),
        // Calls that have no place to give: a copy, when the function looks at it
        ("fn total(ns: [Int]) -> Int { let mut s = 0; while ns.len() > 0 { s += ns.pop().or(0); } s }\ntotal([1, 2, 3])", "6"),
        ("fn total(ns: [Int]) -> Int { let mut s = 0; while ns.len() > 0 { s += ns.pop().or(0); } s }\n[[1], [2, 3]].map(total)", "[1, 5]"),
        ("fn total(ns: [Int]) -> Int { ns.push(4); ns.sum() }\n[[1], [2, 3]].map(|n| total(n))", "[5, 9]"),
        ("fn total(ns: [Int]) -> Int { ns.push(4); ns.sum() }\nlet ys = [1]; let f = || total(ys); (f(), ys)", "(5, [1])"),
        ("fn total(ns: [Int]) -> Int { ns.push(4); ns.sum() }\nlet ys = [1, 2]; (total(ys[1..]), ys)", "(6, [1, 2])"),
        ("impl Foe { fn left(self, n: Int) -> Int { self.life -= n; self.life } }\nFoe { life: 9 }.left(2)", "7"),
        ("impl Foe { fn left(&self, n: Int) -> Int { self.life -= n; self.life } }\nxs.map(|f| f.left(2))", "[3, 5]"),
        ("impl Foe { fn left(self) -> Int { self.life -= 1; self.life } }\nxs.map(Foe::left)", "[4, 6]"),
        // Both ways, or a change that nobody sees
        ("fn total(ns: [Int]) -> Int { ns.push(4); ns.sum() }\nlet mut ys = [1]; (total(ys), total([1]), ys)", "-"),
        ("fn put(ns: [Int]) { ns.push(4); }\nput([1]); 1", "-"),
        ("impl Foe { fn left(self) { self.life -= 1; } }\nFoe { life: 9 }.left(); 1", "-"),
        // Only places, also through a loop and another function
        ("fn put(ns: [Int]) { ns.push(4); }\nfn twice(ns: [Int]) { put(ns); put(ns); }\nlet ys = [1]; twice(ys); ys", "[1, 4, 4]"),
        ("fn put(ns: [Int]) { ns.push(4); }\nlet ys = [[1], [2]]; for y in ys { put(y); } ys", "[[1, 4], [2, 4]]"),
    ] {
        let mut text = format!("{foes}{source}");
        let mut first = true;
        loop {
            let Err(found) = tanda_check::check(&common::parse(&text), &text) else {
                assert_ne!(want, "-", "{text}");
                assert_eq!(value(&text), want, "{text}");
                repaired += 1;
                break;
            };
            assert!(!first || found[0].code == "C030", "{}", found[0].render(&text));
            first = false;
            let Some(fix) = &found[0].fix else { break };
            text.replace_range(fix.span.start as usize..fix.span.end as usize, &fix.text);
        }
    }
    assert_eq!(repaired, 22);
}

#[test]
fn what_a_repair_cannot_know_is_said() {
    let p = "struct P { life: Int }\nlet mut xs = [P { life: 5 }]; let mut i = 0;\n";
    let source = format!("{p}let mut e = &mut xs[i];\ne.life -= 3;\nif e.life <= 0 {{ e.life = 0; }}");
    has(&source, &["C030", "e is a copy of xs[i], there are no references: write xs[i] for e in every place, which is in lines 4 and 5"]);
    assert_eq!(errors(&source).len(), 1);
    has("fn inc(n: Int) { n += 1; }", &["C030", "n is a copy that changes here, and nothing reads it after that: write n: &mut Int, and &mut in front of it in each call, to change the caller's, or mut n if that is meant"]);
    has(
        "let xs = [1]; let mut out = [0]; for x in xs { x += 1; out.push(x); }",
        &["C030", "write &mut before what for goes over, to change that, or let mut x = x; to change a copy"],
    );
}

/// The programs of the command, whose answers are written down
#[test]
fn the_repairs_of_the_cases() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../cli/tests/binary/cases");
    let mut seen = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap().replace("\r\n", "\n");
        for part in text.split("\n=== ") {
            let code = part.split_once('\n').map_or("", |(_, rest)| rest.split("\n--- ").next().unwrap());
            // Other files are not here.
            if !code.contains("use \"") {
                common::mends(code);
                seen += 1;
            }
        }
    }
    assert!(seen > 100, "{seen}");
}
