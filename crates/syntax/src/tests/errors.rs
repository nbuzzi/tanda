use super::{errors, repaired};
use crate::parse;

/// Exactly one message, that begins like this
fn one(source: &str, expected: &str) {
    let found = errors(source);
    assert!(found.starts_with(expected) && found.lines().count() == 1, "{source}\nwanted {expected}\nfound  {found}");
}

#[test]
fn a_word_of_the_language_is_no_name() {
    let taken = |word: &str| format!("`{word}` is a word of the language: take another name");
    for (source, at, word) in [
        ("fn match(x: Int) -> Int { x }", "1:4", "match"),
        ("let loop = 1;", "1:5", "loop"),
        ("fn f(for: Int) -> Int { 1 }", "1:6", "for"),
        ("struct if { x: Int }", "1:8", "if"),
        ("const while = 1", "1:7", "while"),
        ("enum E { return }", "1:10", "return"),
    ] {
        one(source, &format!("P001 {at} {}", taken(word)));
    }
}

/// Where the name is not written yet, the word on the next line begins something else and is not meant as the name.
#[test]
fn a_word_on_the_next_line_is_not_the_missing_name() {
    for source in ["let\nconst A = 1", "fn\nstruct S { a: Int }", "@\nfn f() { }", "struct\nfn f() { }"] {
        let found = errors(source);
        assert!(!found.is_empty() && !found.contains("is a word of the language"), "{source}: {found}");
    }
    one("match 1 {\n  while => 2,\n}", "P001 2:3 `while` is a word of the language: take another name");
}

/// `else` stands where the arm for all the rest is written in other languages.
#[test]
fn else_is_no_arm_of_match() {
    one("match 1 { 1 => 2, else => 3 }", "P001 1:19 the arm for all the rest is written `_ => ...`");
}

#[test]
fn says_what_was_expected() {
    one("let x = ;", "P001 1:9 expected a value, found `;`");
    one("let x 5;", "P001 1:7 expected `=` and a value, found `5`");
    one("a b", "P001 1:3 expected `;`, found `b` fix: ;");
    one("fn f(x) { }", "P001 1:7 expected `:` and the type of `x`, found `)`");
    one("fn (x: Int) { }", "P001 1:1");
    one("struct A { x Int }", "P001 1:14 expected `:` and the type of `x`, found `Int`");
    one("needs write(x)", "P001 1:13 expected a text in quotes, found `x`");
    one("let a = 1; a.\nconst B = 1", "P001 2:1 expected a field or a method, found `const`");
    one("let x = 1 +", "P001 1:12 expected a value, found the end of the program");
    one("match x { 1 2 }", "P001 1:13 expected `=>`, found `2`");
    one("Row { a = 1 }", "P001 1:9 expected `:` after the name of a field fix: :");
    one("fn f() : Int { 1 }", "P001 1:8 expected `->`");
    one("fn f(a: Int = 1, b: Int) { }\nf();", "P001 1:24 expected `=` and a value for `b`, like the parameter before it, found `)`");
    one("fn f(a: Int = ) { }\nf();", "P001 1:15 expected a value, found `)`");
    one("fn f(a = 1) { }", "P001 1:8 expected `:` and the type of `a`, found `=`");
}

#[test]
fn a_label_that_was_read_as_a_text() {
    let own = "If 'a is a label: its line may have no other `'`, so put the body of the loop on lines of its own";
    for source in ["'a: for c in b { f(c); } // the dogs'\n}", "let b = 1;\n'a: for x in xs { // of the dogs'\n  f(x);\n}"] {
        let found = errors(source);
        assert!(found.contains(own) && found.matches("is a label").count() == 1 && !found.contains(" fix: "), "{source}\n{found}");
    }
    let found = errors("f\"{'a: loop { break 'a 1 }}\"");
    assert!(found.contains("If 'a is a label: a loop with a label cannot stand inside of a text"), "{found}");
    // Where no loop is meant, nothing is said about labels.
    for source in [
        "['a: for b', 'c' 'd']",
        "let x = 'a: for b c';\nlet y = ;",
        "let x = 'a: for b c'; let y = ;",
        "let m = {'a: loop {': 1, 2};",
        "let x = 'it: is {'; let y = ;",
        "f('a: loop {';",
        "let x = 'abc;\nlet y = 1;",
        "f\"{'a: b' c}\"",
        "loop { break 'x, y' + ; }",
    ] {
        let found = errors(source);
        assert!(!found.contains("label"), "{source}\n{found}");
    }
}

#[test]
fn a_pattern_without_let() {
    one("while Some(x) = xs.pop() { }", "P001 1:15 expected `let` before a pattern, or `==` to compare fix: let ");
    one("if a { } else if Shape::Circle(r, _) = s { }", "P001 1:38 expected `let` before a pattern");
    one("if Some((a, Ok(1))) = f() { }", "P001 1:21 expected `let`");
    assert_eq!(repaired("while Some(x) = xs.pop() { }"), "while let Some(x) = xs.pop() { }");
    assert_eq!(repaired("if Ok(x) = f(y) { }"), "if let Ok(x) = f(y) { }");
    // Only what can be a pattern, and stands right after the word
    for source in [
        "if Some(x + 1) = y { }",
        "if a && Some(x) = y { }",
        "while f(x) = y { }",
        "if x = Some(1) { }",
        "match f() { a if Some(b) = a => 1 }",
    ] {
        assert!(!errors(source).contains("let"), "{source}\n{}", errors(source));
    }
    // `if let` takes one value, so nothing is repaired by itself.
    let two = errors("if Some(x) = a && b { }");
    assert!(two.contains("expected `let`") && !two.contains("fix"), "{two}");
}

#[test]
fn a_missing_bracket_names_its_line() {
    one("let a = f(1,\n  2;\nlet b = 3;", "P002 2:4 expected `,` or `)`, found `;`. The `(` is from line 1 fix: )");
    one("let a = [1, 2;\nlet b = 3;", "P002 1:14 expected `,` or `]`, found `;`");
    one("let a = [1, 2\nlet b = 3;", "P002 2:1 expected `,` or `]`, found `let`. The `[` is from line 1 fix: ]");
    one("f(a b)", "P001 1:5 expected `,` or `)`, found `b`. The `(` is from line 1 fix: ,");
    one("let x: Vec<Int = 1;", "P002 1:16 expected `,` or `>`, found `=`. The `<` is from line 1 fix: >");
    one("}\nlet a = 1;", "P002 1:1 this `}` closes nothing");
    one("fn a() {\n  if x {\n    f();\n}\n\nfn b() { }\n", "P002 2:8 this `{` is not closed, expected `}`");
    one("fn a() {\n  f();\n\nfn b() { }\ntest \"x\" { }", "P002 1:8 this `{` is not closed");
    one("match x\n  1 => { a }\n  _ => b\n}\nlet c = 1;", "P001 2:3 expected `{`, found `1` fix:  {");
    one("fn a() {\n  if x { b } else c }\n}\nlet d = 1;", "P001 2:19 expected `{`, found `c`");
    one("fn a() {\n  if x { b; else { c }\n}\nlet d = 1;", "P002 2:13 expected `}` before `else`. The `{` is from line 2 fix:  }");
    one("let a = {x: 1, y: [1, 2};\nlet b = 1;", "P002 1:24 expected `,` or `]`");
}

#[test]
fn texts_and_comments_that_do_not_end() {
    one("let a = 'abc;\nlet b = 1;", "P003 1:9 this text is not closed, expected `'`");
    one("let a = \"abc;\nlet b = \"x\";\nlet c = 1;", "P003 1:9 this text is not closed");
    one("a\n/* /* */\nb", "P003 2:1 this comment is not closed");
    one("let a = f\"x {b\";", "P003 1:13 this hole is not closed");
    one("let a = f\"x {b\"; let c = \"d\"; \"", "P003 1:13 this hole is not closed");
    one("f\"a } b\"", "P001 1:5 a `}` in a text with holes is written `}}` fix: }}");
    one("f\"{}\"", "P001 1:3 expected a value between `{` and `}`");
    one("f\"{a b}\"", "P001 1:6 expected `}` or `:` and a format, found `b`");
    one("\"\\d+\"", "P004 1:2 there is no `\\d` in a text");
    one("\"say \"hi\" to\"", "P007 1:7 a quote inside of a text");
    one("f\"\\u{1F600\"", "P004 1:3 expected a character");
    one("\"\\u{110000}\"", "P004 1:2 expected a character");
    one("\"\\ud800\"", "P004 1:2 expected a character");
}

#[test]
fn explains_what_does_not_exist_here() {
    one("while let Some(x) = a || b { }", "P007 1:23 `while let` goes on with `&&` only");
    one("if a && let Some(x) = b || c { }", "P007 1:25 `if let` goes on with `&&` only");
    one("while let Some(x) { }", "P001 1:19 expected `=` and a value, found `{`");
    one("while let = f() { }", "P001 1:11 expected a pattern, found `=`");
    one("while let Some(x) == f() { }", "P001 1:19 expected `=` and a value, found `==`");
    one("while let Some(x) = f();", "P001 1:24 expected `{`, found `;`");
    one("let x = y as f64;", "P007 1:11 there is no `as`: use `n.float()`");
    one("i++;", "P007 1:2 there is no `++`");
    one("i--;", "P007 1:2 there is no `--`");
    one("let x = c ? a : b;", "P007 1:13 there is no `c ? a : b`");
    one("let x = a if c else b;", "P007 1:11 there is no `a if c else b`");
    one("let x = [f(x) for x in xs];", "P007 1:15 there is no `[f(x) for x in xs]`");
    one("xs.map(lambda x: x + 1);", "P007 1:15 a function without name is written");
    one("let f = fn(x: Int) -> Int { x };", "P007 1:9 a function without name is written");
    one("if x in xs { }", "P007 1:6 there is no operator `in`");
    one("if x == None: { }", "P007 1:13 blocks stand in braces");
    one("if a { } elif b { }", "P007 1:10 expected `else if` fix: else if");
    one("if a = b { }", "P001 1:6 expected `==` to compare, found `=` fix: ==");
    one("a === b", "P007 1:3 expected `==` fix: ==");
    one("a < b < c", "P001 1:7 comparisons cannot be chained");
    one("t.json<Row>()", "P001 1:7 expected `::<`");
    one("2 ** 3", "P007 1:3 there is no `**`");
    one("xs |> len", "P007 1:4 there is no `|>`");
    one("a & b", "P007 1:3 there is no `&`: conditions are joined with `&&`, and bits with `x.bit_and(y)`");
    one("a | b", "P007 1:3 there is no `|`: conditions are joined with `||`, and bits with `x.bit_or(y)`");
    one("def f(x): x", "P007 1:1 a function begins with `fn`");
    one("class Row { x: Int }", "P001 1:19 a field in the body of a class has a value, as in `x: Int = 0`: one that the caller gives stands in the head of the class");
    one("class A(protected x: Int) { }", "P007 1:9 there is no `protected`: `private` is also for the classes that extend this one");
    one("class A() { protected x: Int = 1 }", "P007 1:13 there is no `protected`: `private` is also for the classes that extend this one");
    one("mod shapes { }", "P007 1:1 the files of a program share their names");
    one("fn f(self) { }", "P007 1:6 `self` is for functions that stand inside of a type");
    one("struct A { x: Int fn f(n: Int, self) { } }", "P001 1:32 `self` is the first parameter");
    one("struct A { x: Int fn f(self) { } y: Int }", "P009 1:34 the fields of a struct stand before its functions");
    one("struct A { @get(\"/\") fn f(self) { } }", "P009 1:12 annotations go before functions that stand outside of a type");
    one("interface A { x: Int }", "P009 1:15 an `interface` has functions only");
    one("interface A { fn f(self) let x = 1 }", "P001 1:26 expected `;`, or `{`");
    one("impl [Int] { fn f(self) { } }", "P007 1:6 methods belong to a struct or an enum of the program");
    one("dbg!(x)", "P007 1:1 there are no macros and no `dbg!`");
    one("println!(\"{}\")", "P001 1:11 there is no value for this hole");
    one("println!(\"a\", b)", "P001 1:15 the text has no `{}` for this value");
    one("fn f() { needs write(\"a\") }", "P009 1:10 `needs` stands outside");
    one("fn f<const N: Int>(x: Int) { }", "P007 1:6 only types can stand here");
    one("fn f<T = Int>(x: T) { }", "P007 1:8 a type parameter has no value of its own");
    one("fn f<>(x: Int) { }", "P001 1:6 expected the name of a type parameter, as in `<T>` fix: ");
    one("fn f<T: >(x: T) { }", "P001 1:9 expected what the type has to be able to do");
    one("fn f<T(x: T) { }", "P001 1:7 expected `,` or `>`, found `(`");
    one("fn f<T>(x: T) where U: Data { }", "P001 1:21 `U` is not one of the type parameters");
    one("f() = 1", "P008 1:1 this cannot be assigned");
    one("(a, 1) = b", "P008 1:5 this cannot be assigned");
    one("'a: { }\nf();", "P007 1:1 only `for`, `while` and `loop` have a label");
    one("'names: 1\nf();", "P003 1:1 this text is not closed, expected `'`");
    one("loop { continue 'a 5 }", "P001 1:20 expected `;`, found `5` fix: ;");
    one("loop { continue 'a' }", "P001 1:17 expected `;`, found a text fix: ;");
    one("a ^ b", "P007 1:3 there is no `^`: bits are joined with `x.bit_xor(y)`, and a power is `x.pow(n)`");
    one("~a", "P007 1:1 there is no `~`, use `x.bit_not()`");
    one("1 << 4", "P007 1:3 there is no `<<`, use `x.shl(n)`");
    one("a.b >> 4", "P007 1:5 there is no `>>`, use `x.shr(n)`");
    one("a >>> 4", "P007 1:3 there is no `>>`, use `x.shr(n)`");
    one("a <<= 4;", "P007 1:3 there is no `<<=`, use `x = x.shl(n)`");
    one("a >>= 4;", "P007 1:3 there is no `>>=`, use `x = x.shr(n)`");
    one("a &= 4;", "P007 1:3 there is no `&`");
    one("a < <= b", "P001 1:5 expected a value");
    one("a < < b", "P001 1:5 expected a value");
    one("a – b;", "P004 1:3 unexpected character `–` fix: -");
}

#[test]
fn reports_several_and_no_cascade() {
    let source =
        "let a = ;\nlet b = f(1 2);\nfn g(x) { 1 }\nlet c = 3;\nif c { let = 4; ok(); let d 5; }\nlet e = {x: 1 y: 2};\nlet f = 6;";
    let found = errors(source);
    let places: Vec<&str> = found.lines().map(|l| l.split(' ').nth(1).unwrap()).collect();
    assert_eq!(places, ["1:9", "2:13", "3:7", "5:12", "5:29", "6:15"], "{found}");
    // At most ten, in order
    let many = errors(&"let = 1;\n".repeat(50));
    assert_eq!(many.lines().count(), 10);
    assert!(many.lines().next().unwrap().starts_with("P001 1:5"));
    let many = errors(&"a $ b;\n".repeat(50));
    assert_eq!(many.lines().count(), 10);
}

#[test]
fn an_error_in_a_block_leaves_the_rest_alone() {
    one("fn f() {\n  let x = (1 + ;\n  g();\n}\nfn h() { }\nlet y = 1;", "P001 2:16 expected a value");
    one("xs.map(|x| { let y = ; y }).len();\nlet z = 1;", "P001 1:22 expected a value");
    one("while let Some(x) = {\n  g();\n}\nfn h() { }\nlet y = 1;", "P001");
    one("struct A { x: }\nfn f() { }", "P001 1:15 expected a type");
}

#[test]
fn fixes_repair() {
    let cases = [
        "let a = 1 let b = 2;",
        "let a = f(1, 2;\nlet b = 3;",
        "f(a b);",
        "if a = 1 { b }",
        "if a { } elif b { }",
        "t.json<Row>();",
        "let x: Vec<Int = 1;",
        "\"\\d+\";",
        "f\"a } b\";",
        "f\"{}\";",
        "Row { a = 1 };",
        "fn f() : Int { 1 }",
        "i++;",
        "i--;",
        "a !== b;",
        "let x = y as f64;",
        "}\na",
        "dbg!(x)",
        "let x = new Foo(1);",
        "let a = [1, 2",
        "if a b }",
        "if a { b else { c }",
    ];
    for source in cases {
        let text = repaired(source);
        assert!(parse(&text).is_ok(), "{source}\n{text}\n{:?}", parse(&text));
    }
}

#[test]
fn declarations_of_libraries() {
    one("extern { fn f(); }", "P001 1:8 expected the name of a library in quotes");
    one("extern fn f(x: i32) -> i32;", "P001 1:8 expected the name of a library in quotes");
    one("extern \"\" { }", "P001 1:8 this is not the name of a library");
    one("extern \"a\\0b\" { }", "P001 1:8 this is not the name of a library");
    one("extern \"C\" { fn f(); }", "P007 1:8 \"C\" is a way to call and no library");
    one("extern \"a\" { fn f() -> in bytes; }", "P007 1:24 memory of a library is no result");
    one("extern \"a\" { fn f(x: *const u8); }", "P007 1:22 a pointer is ptr");
    one("extern \"a\" { fn f(x: in u8); }", "P001 1:25 expected `bytes`, found `u8`");
    one("extern \"a\" { fn f(x: Bytes); }", "P001 1:22 Bytes is not a type of C here, there are i8, i16");
    one("extern \"a\" { fn f(i32); }", "P001 1:22 expected `:` and the type of `i32`");
    one("extern \"a\" { let x = 1; }", "P001 1:14 expected `fn` or `}`, found `let`");
    one("extern \"a\" { fn f() { } }", "P001 1:21 expected `;`, found `{`");
    one("extern \"a\" { fn f();", "P002");
    for (source, want) in [
        ("extern \"a\" { fn f(x: Int) -> usize; }", "extern \"a\" { fn f(x: i64) -> u64; }"),
        ("extern \"a\" { fn f(x: Str, y: i23) }", "extern \"a\" { fn f(x: cstr, y: i32) }"),
        ("extern \"a\" { fn f()\n fn g(); }", "extern \"a\" { fn f();\n fn g(); }"),
    ] {
        let mut text = source.to_string();
        while parse(&text).is_err() {
            text = repaired(&text);
        }
        assert_eq!(text, want);
    }
}
