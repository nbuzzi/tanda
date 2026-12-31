use crate::client::{cursor, edited, Client, CURSOR, URI};
use serde_json::{json, Value};

const ROWS: &str = "struct Row { name: Str, size: Int }\nenum Shape { Circle(Float), Square(Int, Int), Empty }\nconst LIMIT = 10;\n\
                    // The large ones\nfn big(rows: [Row], min: Int) -> [Row] { rows.filter(|r| r.size >= min) }\n\
                    fn area(s: Shape) -> Float { 0.0 }\nlet rows = read(\"a.csv\").csv::<Row>();\n";

fn labels(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap()).collect()
}

/// Everything that is proposed at the cursor of a program that begins with `ROWS`
#[track_caller]
fn proposed(program: &str, there: &[&str], missing: &[&str]) -> Value {
    let mut c = Client::new();
    let list = c.at("textDocument/completion", &format!("{ROWS}{program}"));
    let all = labels(&list);
    for want in there {
        assert!(all.contains(want), "{program}: {want} is not in {all:?}");
    }
    for no in missing {
        assert!(!all.contains(no), "{program}: {no} is in {all:?}");
    }
    list
}

fn codes(messages: &[Value]) -> Vec<&str> {
    messages.iter().map(|m| m["code"].as_str().unwrap()).collect()
}

// ---- messages ----

#[test]
fn messages_of_the_parser_and_the_checker() {
    let mut c = Client::new();
    c.open("let x = 1;\nlet y = x.size;\nlet z = nope;");
    let list = c.messages();
    assert_eq!(codes(&list), ["C020", "C010"]);
    assert_eq!(list[0]["range"], json!({"start": {"line": 1, "character": 10}, "end": {"line": 1, "character": 14}}));
    assert_eq!(list[0]["source"], "tanda");
    c.change(json!([{"text": "let x = ;"}]));
    assert_eq!(codes(&c.messages()), ["P001"]);
    c.change(json!([{"text": "let x = 1;"}]));
    assert!(c.messages().is_empty());
}

#[test]
fn more_messages_than_the_checker_says_at_once() {
    let mut c = Client::new();
    let one: String = (0..25).map(|i| format!("print(nope{i});\n")).collect();
    let funcs: String = (0..25).map(|i| format!("fn f{i}() {{ print(gone{i}); }}\n")).collect();
    c.open(&(one + &funcs));
    assert_eq!(c.messages().len(), 50);
}

#[test]
fn an_unfinished_line_does_not_hide_the_mistakes_of_other_functions() {
    let mut c = Client::new();
    c.open("fn a() -> Int { nope }\nfn b(x: Int) -> Int {\n  let y = x +;\n  y\n}\nlet z = b(1);\n");
    assert_eq!(codes(&c.messages()), ["C010", "P001"]);
    // Something was left out, so a name may only seem to be missing.
    c.change(json!([{"text": "fn a() -> Int { b(2) }\nfn b(x: Int) = = {\n x }\n"}]));
    assert!(codes(&c.messages()).iter().all(|code| code.starts_with('P')));
}

#[test]
fn repairs() {
    for (program, title, repaired) in [
        (
            "struct R { size: Int }\nlet r = R { size: 1 };\nr.sise¦",
            "Replace sise with size",
            "struct R { size: Int }\nlet r = R { size: 1 };\nr.size",
        ),
        ("let x = 1;\nx¦ = 2;", "Insert mut", "let mut x = 1;\nx = 2;"),
        ("print(\"é😀\") ¦print(2)", "Insert ;", "print(\"é😀\"); print(2)"),
        ("¦write(\"a/b\", \"\")", "Insert needs write(\"a/b\")", "needs write(\"a/b\")\nwrite(\"a/b\", \"\")"),
    ] {
        let mut c = Client::new();
        let (text, at) = cursor(program);
        c.open(&text);
        let range = json!({"start": at, "end": at});
        let list = c.ask("textDocument/codeAction", json!({"textDocument": {"uri": URI}, "range": range, "context": {"diagnostics": []}}));
        let action = list.as_array().unwrap().iter().find(|a| a["title"].as_str().unwrap().starts_with(title));
        let action = action.unwrap_or_else(|| panic!("{program}: {list}"));
        assert_eq!(action["diagnostics"][0]["source"], "tanda");
        assert_eq!(edited(&text, action["edit"]["changes"][URI].as_array().unwrap()), repaired, "{program}");
    }
}

// ---- completion ----

#[test]
fn members_by_type() {
    proposed("rows.¦", &["filter", "len", "push", "csv", "big", "to_json"], &["name", "upper", "read"]);
    proposed("rows[0].¦", &["name", "size", "to_json"], &["filter", "len"]);
    proposed("rows[0].na¦me", &["name", "size"], &[]);
    proposed("rows[0].name.¦", &["upper", "lines", "read"], &["filter", "size"]);
    proposed("rows[0].size.¦", &["abs", "float", "sqrt"], &["len"]);
    proposed("rows.first().¦", &["is_some", "or"], &["name"]);
    proposed("rows.first()?.¦", &["name"], &["is_some"]);
    proposed("(1, \"a\").¦", &["0", "1"], &["2"]);
    proposed("rows.map(|r| r.¦)", &["name", "size"], &["filter"]);
    proposed("rows.group_by(|r| r.name).pairs().map(|(k, v)| v[0].¦", &["name", "size"], &[]);
    proposed("rows.map(|r| r.name).¦", &["join", "sort"], &["flatten"]);
    proposed("exec(\"git\", []).¦", &["code", "out", "err"], &[]);
    proposed("stat(\"a\").¦", &["path", "modified"], &[]);
    proposed("\"a\".json().a.¦", &["str", "int", "to"], &["len"]);
}

#[test]
fn members_while_the_text_is_incomplete() {
    for end in ["", "\nlet y = 2;", "\nfn other() -> Int { 1 }", ";\nnope(", "\n}", "\nlet s = \"abc", "\nif x {", "\n@ @"] {
        proposed(&format!("let a = rows[0].¦{end}"), &["name", "size"], &[]);
        proposed(&format!("for r in rows {{\n  print(r.¦{end}"), &["name", "size"], &[]);
        proposed(&format!("if rows.¦{end}"), &["len", "is_empty"], &[]);
        proposed(&format!("print(big(rows, 1).map(|r| r.¦{end}"), &["name", "size"], &[]);
    }
    // Mistakes before the cursor
    proposed("let bad = nope(1); let worse = rows.nope(); let x: Int = \"a\";\nrows.¦", &["filter"], &[]);
    proposed("let n: Int = rows.first(\n  rows[0].¦", &["name"], &[]);
    proposed("match rows.¦", &["len"], &[]);
    proposed("fn f(rs: [Row]) -> Int {\n  let n = rs.len()\n  rs.¦\n}\nlet q = ;", &["filter", "big"], &[]);
}

#[test]
fn a_type_that_is_not_known_gives_every_method() {
    let list = proposed("nope.¦", &["filter", "upper", "or"], &[]);
    let all = labels(&list);
    assert_eq!(all.iter().filter(|l| **l == "len").count(), 1);
}

#[test]
fn names_in_scope() {
    proposed("let a = 1;\n¦\nlet after = 2;", &["a", "rows", "big", "LIMIT", "read", "Row", "Shape::Circle", "let", "if"], &["after", "r"]);
    proposed("fn g(x: Int) -> Int { let y = x; ¦ }", &["x", "y", "LIMIT"], &["rows"]);
    proposed("rows.map(|r| ¦)", &["r", "rows"], &["let"]);
    proposed("for (i, r) in rows.enumerate() { print(¦) }", &["i", "r"], &[]);
    proposed("{ let inner = 1; }\n¦", &["rows"], &["inner"]);
    proposed("let s = f\"{¦}\";", &["rows"], &["let"]);
    proposed("fn g(x: Int) -> Int ensures ¦ > 0 { x }", &["result", "x"], &[]);
    let list = proposed("let r = rows[0];\n¦", &[], &[]);
    let row = list.as_array().unwrap().iter().find(|i| i["label"] == "r").unwrap();
    assert_eq!(row["detail"], "Row", "{row}");
}

#[test]
fn other_places() {
    proposed("needs ¦", &["read", "write", "exec", "net", "listen", "env", "lib"], &["rows"]);
    proposed("needs read, wr¦", &["write"], &["rows"]);
    proposed("let x: ¦", &["Int", "Str", "Row", "Shape", "Option"], &["rows"]);
    proposed("fn g(x: ¦) { }", &["Int", "Row"], &["rows"]);
    proposed("fn g() -> ¦", &["Int", "Row"], &["rows"]);
    proposed("\"a\".json::<¦>()", &["Int", "Row"], &["rows"]);
    proposed("Shape::¦", &["Circle", "Square", "Empty"], &["Shape::Circle"]);
    proposed("Row { ¦ }", &["name", "size"], &["rows"]);
    proposed("Row { name: \"a\", ¦ }", &["size"], &["name"]);
    proposed("match Shape::Empty { ¦ }", &["Shape::Circle", "_"], &["Some", "rows"]);
    proposed("match rows.first() { ¦ }", &["Some", "None"], &["Shape::Circle"]);
    proposed("match Shape::Empty { Shape::¦ => 1 }", &["Circle"], &[]);
}

#[test]
fn nothing_where_nothing_can_be_proposed() {
    for program in
        ["\"rows.¦\"", "// rows.¦", "let ¦", "fn ¦", "struct S { ¦ }", "let x = 12¦", "f\"rows.¦ {1}\"", "/* ¦ */", "rows.map(|¦| 1)"]
    {
        let list = proposed(program, &[], &[]);
        assert_eq!(list, json!([]), "{program}");
    }
    // `:` asks for a proposal only when it is the second one.
    let mut c = Client::new();
    let (text, at) = cursor("let x:¦");
    c.open(&text);
    let context = json!({"triggerKind": 2, "triggerCharacter": ":"});
    assert_eq!(c.ask("textDocument/completion", json!({"textDocument": {"uri": URI}, "position": at, "context": context})), json!([]));
}

#[test]
fn proposals_say_what_they_are() {
    let mut c = Client::new();
    let list = c.at("textDocument/completion", &format!("{ROWS}rows.fi¦"));
    let item = |name: &str| list.as_array().unwrap().iter().find(|i| i["label"] == name).unwrap().clone();
    let filter = item("filter");
    assert_eq!(filter["detail"], "filter(fn(Row) -> Bool) -> [Row]");
    assert_eq!(filter["textEdit"]["newText"], "filter(|${1:x}| $2)$0");
    assert_eq!(filter["insertTextFormat"], 2);
    assert_eq!(filter["textEdit"]["range"]["start"]["character"], 5);
    assert!(item("push")["documentation"]["value"].as_str().unwrap().contains("let mut"));
    assert_eq!(item("len")["textEdit"]["newText"], "len()");
    // The parenthesis is already there.
    let list = c.at("textDocument/completion", &format!("{ROWS}rows.fi¦(|r| true)"));
    let filter = list.as_array().unwrap().iter().find(|i| i["label"] == "filter").unwrap();
    assert_eq!(filter["textEdit"]["newText"], "filter");
}

#[test]
fn an_editor_without_snippets_gets_plain_text() {
    let mut c = Client::silent();
    c.ask("initialize", json!({"capabilities": {}}));
    let list = c.at("textDocument/completion", &format!("{ROWS}¦"));
    for item in list.as_array().unwrap() {
        assert!(item.get("insertTextFormat").is_none() && !item["textEdit"]["newText"].as_str().unwrap().contains('$'), "{item}");
    }
}

// ---- help ----

#[track_caller]
fn hover(program: &str, parts: &[&str]) {
    let mut c = Client::new();
    let answer = c.at("textDocument/hover", &format!("{ROWS}{program}"));
    let text = answer["contents"]["value"].as_str().unwrap_or("");
    for part in parts {
        assert!(text.contains(part), "{program}: {part:?} is not in {text:?}");
    }
    assert!(!parts.is_empty() || answer.is_null(), "{program}: {text}");
}

#[test]
fn hovers() {
    hover("ro¦ws", &["let rows: [Row]", "size: Int"]);
    hover("b¦ig(rows, 1)", &["fn big(rows: [Row], min: Int) -> [Row]", "The large ones"]);
    hover("rows.fil¦ter(|r| true)", &["[Row].filter(fn(Row) -> Bool) -> [Row]", "Gives `[Row]`"]);
    hover("rows.map(|¦r| 1)", &["let r: Row"]);
    hover("rows[0].si¦ze", &["Row.size: Int"]);
    hover("stat(\"a\").modi¦fied", &["modified: Int"]);
    hover("re¦ad(\"a\")", &["read(Str) -> Str", "text of a file"]);
    hover("wri¦te(\"a\", \"b\")", &["needs write"]);
    hover("let on¦e = rows[0];", &["let one: Row"]);
    hover("let on¦e = rows[0]; one", &["let one: Row"]);
    hover("let on¦e = rows[0]; let two = nope;", &["let one: Row"]);
    hover("LI¦MIT", &["const LIMIT = 10"]);
    hover("Shape::Squ¦are(1, 2)", &["Shape::Square(Int, Int)"]);
    hover("let x: Sh¦ape = Shape::Empty;", &["enum Shape { Circle(Float), Square(Int, Int), Empty }"]);
    hover("let x: Js¦on = 1;", &["only known when the program runs"]);
    hover("let x: Fi¦le = stat(\"a\");", &["path: Str"]);
    hover("ma¦tch 1 { _ => 1 }", &["Every case"]);
    hover("needs ex¦ec(\"git\")", &["Programs that it starts"]);
    hover("rows.siz¦e()", &["`size` is `len` here"]);
    hover("if let Some(ro¦w) = rows.first() { }", &["let row: Row"]);
    hover("let Some(ro¦w) = rows.first() else { return };", &["row: Row"]);
    hover("// ro¦ws", &[]);
    hover("\"ro¦ws\"", &[]);
    hover("1¦2", &[]);
}

#[test]
fn hovers_in_programs_with_mistakes() {
    hover("let a = nope(rows);\nlet b = rows.nope;\nlet c = ro¦ws;", &["[Row]"]);
    hover("let a = rows.fil¦ter(|r| r.siez > 1);", &["[Row].filter"]);
    hover("let a = \"ñ😀\"; ro¦ws.\nlet z = ;", &["[Row]"]);
    hover("fn f() -> Int { rows }\nro¦ws", &["[Row]"]);
}

#[test]
fn signatures() {
    for (program, label, argument) in [
        ("big(¦", "big(rows: [Row], min: Int) -> [Row]", 0),
        ("big(rows, ¦)", "big(rows: [Row], min: Int) -> [Row]", 1),
        ("rows.big(¦)", "big(min: Int) -> [Row]", 0),
        ("rows.fold(0, ¦)", "fold(U, fn(U, Row) -> U) -> U", 1),
        ("rows.fold(0, |a, b| ¦)", "fold(U, fn(U, Row) -> U) -> U", 1),
        ("write(\"a, (\", f\"{rows.len()}, ¦", "write(Str, Str)", 1),
        ("Shape::Square(1, ¦)", "Shape::Square(Int, Int) -> Shape", 1),
        ("big(rows.filter(|r| true), ¦)", "big(rows: [Row], min: Int) -> [Row]", 1),
        ("\"a\".json::<[Row]>(¦)", "json() -> T", 0),
        ("big([rows[0], ¦], 1)", "big(rows: [Row], min: Int) -> [Row]", 0),
    ] {
        let mut c = Client::new();
        let answer = c.at("textDocument/signatureHelp", &format!("{ROWS}{program}"));
        assert_eq!(
            (&answer["signatures"][0]["label"], &answer["activeParameter"]),
            (&json!(label), &json!(argument)),
            "{program}: {answer}"
        );
        for p in answer["signatures"][0]["parameters"].as_array().unwrap() {
            assert!(p["label"][1].as_u64().unwrap() <= label.len() as u64);
        }
    }
    for program in ["¦", "big(rows, 1)¦", "(1, ¦)", "fn f(¦", "rows.map(|r| { ¦ })", "nope(¦)"] {
        assert!(Client::new().at("textDocument/signatureHelp", &format!("{ROWS}{program}")).is_null(), "{program}");
    }
}

// ---- names ----

/// The words of the program at the places of the answer
fn words(text: &str, places: &Value) -> Vec<(u64, String)> {
    let cut = |p: &Value| {
        let r = &p["range"];
        let line: Vec<u16> = text.split('\n').nth(r["start"]["line"].as_u64().unwrap() as usize).unwrap().encode_utf16().collect();
        let (a, b) = (r["start"]["character"].as_u64().unwrap() as usize, r["end"]["character"].as_u64().unwrap() as usize);
        (r["start"]["line"].as_u64().unwrap(), String::from_utf16(&line[a..b]).unwrap())
    };
    places.as_array().unwrap().iter().map(cut).collect()
}

#[test]
fn definitions() {
    for (program, line, word) in [
        ("ro¦ws", 6, "rows"),
        ("bi¦g(rows, 1)", 4, "big"),
        ("rows.bi¦g(1)", 4, "big"),
        ("rows[0].si¦ze", 0, "size"),
        ("rows.map(|x| x.na¦me)", 0, "name"),
        ("rows.map(|{name, size}| na¦me)", 7, "name"),
        ("Shape::Emp¦ty", 1, "Empty"),
        ("Ro¦w { name: \"\", size: 1 }", 0, "Row"),
        ("Row { name: \"\", si¦ze: 1 }", 0, "size"),
        ("let x: [Ro¦w] = [];", 0, "Row"),
        ("LIM¦IT", 2, "LIMIT"),
        ("let rows = 1; ro¦ws", 7, "rows"),
        ("print(f\"ñ {ro¦ws.len()}\")", 6, "rows"),
        ("match Shape::Empty { Circle(r) => ¦r, _ => 0.0 }", 7, "r"),
        ("match Shape::Empty { Cir¦cle(r) => r, _ => 0.0 }", 1, "Circle"),
        ("rows.nope(; ro¦ws", 6, "rows"),
    ] {
        let mut c = Client::new();
        let all = format!("{ROWS}{program}");
        let answer = c.at("textDocument/definition", &all);
        assert_eq!(words(&cursor(&all).0, &answer), [(line, word.to_string())], "{program}");
    }
    assert_eq!(Client::new().at("textDocument/definition", "re¦ad(\"a\")"), json!([]));
}

#[test]
fn references_of_a_field_need_types() {
    let program = format!("{ROWS}struct Other {{ size: Int }}\nlet o = Other {{ size: 1 }};\nlet a = rows[0].si¦ze + o.size;\nlet {{name, size}} = rows[0];\nlet n: Row = {{ name, size }};");
    let mut c = Client::new();
    let (text, at) = cursor(&program);
    c.open(&text);
    let mut ask = |with: bool| {
        c.ask("textDocument/references", json!({"textDocument": {"uri": URI}, "position": at, "context": {"includeDeclaration": with}}))
    };
    let lines: Vec<u64> = words(&text, &ask(true)).iter().map(|w| w.0).collect();
    assert_eq!(lines, [0, 4, 9, 10, 11]);
    assert_eq!(words(&text, &ask(false)).len(), 4);
}

#[track_caller]
fn rename(program: &str, new: &str) -> Result<String, String> {
    let mut c = Client::new();
    let (text, at) = cursor(program);
    c.open(&text);
    let answer = c.answer("textDocument/rename", json!({"textDocument": {"uri": URI}, "position": at, "newName": new}));
    match answer.get("error") {
        Some(e) => Err(e["message"].as_str().unwrap().into()),
        None => Ok(edited(&text, answer["result"]["changes"][URI].as_array().unwrap())),
    }
}

#[test]
fn renames() {
    for (program, new, after) in [
        ("let a¦ = 1;\nlet b = f\"é😀{a}\" + str(a);", "count", "let count = 1;\nlet b = f\"é😀{count}\" + str(count);"),
        ("let a = 1;\n{ let a = 2; print(a¦); }\na", "b", "let a = 1;\n{ let b = 2; print(b); }\na"),
        ("fn f(x: Int) -> Int { x }\nf¦(1) + 2.f()", "g", "fn g(x: Int) -> Int { x }\ng(1) + 2.g()"),
        (
            "struct R { a: Int }\nlet a = 1;\nlet r = R { a };\nlet {a: b} = r;\nr.a¦",
            "z",
            "struct R { z: Int }\nlet a = 1;\nlet r = R { z: a };\nlet {z: b} = r;\nr.z",
        ),
        ("struct R { a: Int }\nlet a¦ = 1;\nlet r = R { a };", "z", "struct R { a: Int }\nlet z = 1;\nlet r = R { a: z };"),
        (
            "enum E { A, B(Int) }\nlet x = E::A¦;\nmatch x { E::A => 1, B(n) => n }",
            "First",
            "enum E { First, B(Int) }\nlet x = E::First;\nmatch x { E::First => 1, B(n) => n }",
        ),
        (
            "struct R { a: Int }\nfn f(r: [R¦]) -> Option<R> { r.first() }",
            "Row",
            "struct Row { a: Int }\nfn f(r: [Row]) -> Option<Row> { r.first() }",
        ),
        ("let Some(x¦) = [1].first() else { return };\nx", "y", "let Some(y) = [1].first() else { return };\ny"),
    ] {
        assert_eq!(rename(program, new).as_deref(), Ok(after), "{program}");
    }
}

#[test]
fn refuses_a_name_that_would_mean_something_else() {
    for (program, new, why) in [
        ("let a¦ = 1;\nlet b = 2;\na + b", "b", "another b"),
        ("let a = 1;\nlet b¦ = 2;\na + b", "a", "another a"),
        ("let a¦ = 1;\na", "let", "refused"),
        ("let a¦ = 1;\na", "2x", "cannot be a name"),
        ("let a¦ = 1;\na", "ñ", "cannot be a name"),
        ("struct R { a¦: Int, b: Int }", "b", "refused"),
        ("let a¦ = 1;\nlet x = ;", "b", "repair it first"),
        ("re¦ad(\"a\")", "b", "no name"),
        ("fn m¦ain() { print(1) }", "start", "run by itself"),
    ] {
        let message = rename(program, new).unwrap_err();
        assert!(message.contains(why), "{program}: {message}");
    }
}

#[test]
fn prepares_a_rename() {
    let answer = Client::new().at("textDocument/prepareRename", "let ab¦c = 1;");
    assert_eq!(answer, json!({"range": {"start": {"line": 0, "character": 4}, "end": {"line": 0, "character": 7}}, "placeholder": "abc"}));
    assert!(Client::new().at("textDocument/prepareRename", "re¦ad(\"a\")").is_null());
}

#[test]
fn highlights() {
    let answer = Client::new().at("textDocument/documentHighlight", "let a¦ = 1;\na + a");
    assert_eq!(answer.as_array().unwrap().len(), 3);
}

// ---- outline and buttons ----

#[test]
fn symbols() {
    let mut c = Client::new();
    c.open(&format!("{ROWS}test \"it works\" {{ let inside = 1; }}\nlet x = ;"));
    let list = c.ask("textDocument/documentSymbol", json!({"textDocument": {"uri": URI}}));
    let names: Vec<&str> = list.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Row", "Shape", "LIMIT", "big", "area", "rows", "it works", "x"]);
    assert_eq!(list[0]["children"][1]["name"], "size");
    assert_eq!(list[0]["range"], json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 35}}));
    assert_eq!(list[3]["detail"], "(rows: [Row], min: Int) -> [Row]");
}

#[test]
fn buttons() {
    let lenses = |text: &str| {
        let mut c = Client::new();
        c.open(text);
        let list = c.ask("textDocument/codeLens", json!({"textDocument": {"uri": URI}}));
        let one = |l: &Value| format!("{} {}", l["range"]["start"]["line"], l["command"]["command"].as_str().unwrap());
        list.as_array().unwrap().iter().map(one).collect::<Vec<_>>()
    };
    assert_eq!(lenses("// a\nstruct R { a: Int }\nlet x = 1;\ntest \"a\" { }"), ["2 tanda.run", "2 tanda.plan", "3 tanda.test"]);
    assert_eq!(lenses("fn main() { }"), ["0 tanda.run", "0 tanda.plan"]);
    assert_eq!(lenses("fn f() { }"), [""; 0]);
}

#[test]
fn newer_language_completions() {
    proposed("¦", &["save", "loop", "break", "continue", "extern", "use"], &[]);
    proposed("Ptr::¦", &["NULL"], &[]);
    proposed("let x: ¦", &["Ptr", "Tcp", "Listener", "Udp"], &[]);
    proposed("while let Some(r) = rows.first() { r.¦ }", &["name", "size"], &["filter"]);
}

#[test]
fn type_parameters() {
    let data = "fn top<T: Ordered>(xs: [T]) -> Option<T> { let best = xs.max(); best }\nstruct Page<T> { items: [T] }\n";
    let hover = |text: &str, parts: &[&str]| {
        let found = Client::new().at("textDocument/hover", &format!("{data}{text}"))["contents"]["value"].to_string();
        for part in parts {
            assert!(found.contains(part), "{text}: {found} lacks {part}");
        }
    };
    hover("t¦op([1])", &["fn top<T: Ordered>(xs: [T]) -> Option<T>"]);
    hover("let p: Pa¦ge<Int> = Page { items: [] };", &["struct Page<T> { items: [T] }"]);
    hover("let x¦ = Page { items: [1] };", &["let x: Page<Int>"]);
    // Inside of the function the type is the parameter, also when it is used with others.
    hover("fn all<T>(xs: [T]) -> Int { let fir¦st = xs.get(0); xs.len() }\nall([1]); all([\"a\"]);", &["let first: Option<T>"]);
    // Also while something else is wrong
    hover("fn all<T>(xs: [T]) -> Int { let fir¦st = xs.get(0); nope }\nall([1])", &["let first: Option<T>"]);
    proposed("fn one<T>(xs: [T]) -> [T] { xs }\nrows.¦", &["one", "filter"], &["area"]);
    proposed("fn one<Item: ¦>(xs: [Item]) -> Int { 1 }", &["Ordered", "Number", "Key", "Data", "Row"], &["Int"]);
    proposed("fn one<Item>(xs: ¦) -> Int { 1 }", &["Item", "Int", "Row"], &[]);
}

// ---- annotations ----

/// The functions that annotations name in a text
const HOOKS: &str = "fn signed(req: HttpRequest) -> Option<HttpResponse> { None }\n\
                     fn log(req: HttpRequest, next: fn(HttpRequest) -> HttpResponse) -> HttpResponse { next(req) }\n";

#[test]
fn a_function_that_an_annotation_names_is_found_and_renamed_with_it() {
    let route = "@guard(\"signed\")\n@middleware(\"log\")\n@get(\"/a\")\nfn one() -> Str { \"a\" }\n";
    for (name, new) in [("signed", "may"), ("log", "trace")] {
        let program = format!("{HOOKS}{route}").replacen(&format!("\"{name}\""), &format!("\"{CURSOR}{name}\""), 1);
        let places = Client::new().at("textDocument/definition", &program);
        assert_eq!(places.as_array().map(Vec::len), Some(1), "{name}: {places}");
        let (text, _) = cursor(&program);
        let renamed = text.replace(&format!("fn {name}("), &format!("fn {new}(")).replace(&format!("\"{name}\""), &format!("\"{new}\""));
        assert_eq!(rename(&program, new), Ok(renamed.clone()));
        // And from the function itself
        let from_fn = text.replacen(&format!("fn {name}("), &format!("fn {CURSOR}{name}("), 1);
        assert_eq!(rename(&from_fn, new), Ok(renamed));
    }
    // On a place with a prefix, too
    let program = format!("{HOOKS}@controller(\"/api\")\n@guard(\"sig{CURSOR}ned\")\nstruct Api {{}}\n");
    let found = Client::new().at("textDocument/hover", &program);
    assert!(found["contents"]["value"].as_str().is_some_and(|t| t.contains("fn signed(req: HttpRequest)")), "{found}");
    // A text that only looks like a name stays a text.
    let program = format!("{HOOKS}@get(\"/signed\")\nfn one() -> Str {{ \"sig{CURSOR}ned\" }}\n");
    assert_eq!(Client::new().at("textDocument/definition", &program), json!([]));
}

#[test]
fn after_an_at_sign_stand_the_annotations() {
    for program in ["@¦\nfn one() -> Int { 1 }\n", "@gu¦\nfn one() -> Int { 1 }\n", "@¦", "@controller(\"/a\")\n@¦\nstruct A {}\n"] {
        let list = Client::new().at("textDocument/completion", program);
        let all = labels(&list);
        for want in ["get", "post", "ws", "page", "action", "guard", "middleware", "controller", "limit", "singleton"] {
            assert!(all.contains(&want), "{program}: {want} is not in {all:?}");
        }
        for no in ["read", "max", "let", "one"] {
            assert!(!all.contains(&no), "{program}: {no} is in {all:?}");
        }
    }
    // They are exactly those that the checker knows.
    let mut c = Client::new();
    c.open("@zzzzzz\nfn f() {}\n");
    let message = c.messages()[0]["message"].as_str().unwrap().to_string();
    let known = message.split("known annotations: ").nth(1).expect(&message).split(['\n', '(', ';']).next().unwrap();
    let mut known: Vec<&str> = known.split(", ").map(str::trim).collect();
    let list = Client::new().at("textDocument/completion", "@¦");
    let mut offered = labels(&list);
    known.sort();
    offered.sort();
    assert_eq!(offered, known);
}

#[test]
fn before_a_field_stand_its_rules() {
    for program in ["struct A { @¦ a: Int }", "struct A: B { a: [Int], @min(1) @m¦ b: Int }\nfn f() {}", "struct A<T> {\n  /// { \n  @¦"]
    {
        let list = Client::new().at("textDocument/completion", program);
        assert_eq!(labels(&list), ["min", "max", "pattern", "filled", "email", "url"], "{program}");
    }
    let list = Client::new().at("textDocument/completion", "struct A { a: Int }\n@¦\nfn f() {}");
    assert!(labels(&list).contains(&"check") && !labels(&list).contains(&"min"));
    let found = Client::new().at("textDocument/hover", "struct A { @ma¦x(3) a: Int }\n");
    assert!(found["contents"]["value"].as_str().is_some_and(|t| t.contains("@max(100)")), "{found}");
}

#[test]
fn an_annotation_is_not_the_function_with_its_name() {
    let found = Client::new().at("textDocument/hover", "@ge¦t(\"/a\")\nfn one() -> Str { \"a\" }\n");
    let text = found["contents"]["value"].as_str().unwrap();
    assert!(text.contains("@get(\"/path\")") && !text.contains("Resp"), "{text}");
}

#[test]
fn inside_the_quotes_of_an_annotation_stand_the_names_that_it_takes() {
    let route = "@get(\"/a\")\nfn one() -> Str { \"a\" }\n";
    for annotation in ["@guard(\"¦\")", "@middleware(\"lo¦\")", "@interceptor(\"¦\")", "@filter(\"¦\")"] {
        let list = Client::new().at("textDocument/completion", &format!("{HOOKS}{annotation}\n{route}"));
        let mut all = labels(&list);
        all.sort();
        assert_eq!(all, ["log", "signed"], "{annotation}");
    }
    // Without the last quote the line below is not read, so more names may stand there.
    let list = Client::new().at("textDocument/completion", &format!("{HOOKS}@guard(\"¦\n{route}"));
    assert!(["log", "signed"].iter().all(|name| labels(&list).contains(name)), "{list}");
    // What is written takes the place of the word at the cursor, and nothing of the quotes.
    let program = format!("{HOOKS}@guard(\"si{CURSOR}\")\n{route}");
    let list = Client::new().at("textDocument/completion", &program);
    let (text, _) = cursor(&program);
    let item = list.as_array().unwrap().iter().find(|i| i["label"] == "signed").unwrap().clone();
    assert!(edited(&text, &[item["textEdit"].clone()]).contains("@guard(\"signed\")\n"), "{item}");
    let list = Client::new().at("textDocument/completion", &format!("@limit(\"¦\", \"2 s\")\n{route}"));
    assert_eq!(labels(&list), ["body", "time", "file", "parts", "part header"]);
    // The texts that are told to a guard, a path, and a text of the program are no names.
    for program in ["@guard(\"signed\", \"¦\")", "@get(\"¦\")", "let a = guard(\"¦\");", "let a = \"@guard(¦\";"] {
        let list = Client::new().at("textDocument/completion", &format!("{HOOKS}{program}\n{route}"));
        assert_eq!(list, json!([]), "{program}");
    }
}

const CLASSES: &str = "\
interface Priced { fn price(self) -> Int; }
class Product(name: Str, cents: Int): Priced {
  private seen: Int = 0
  fn price(self) -> Int { self.cents }
  fn label(self) -> Str { f\"{self.name}: {self.price()}\" }
}
class Discounted(name: Str, cents: Int, percent: Int): Product(name, cents) requires percent <= 100 {
  override fn price(self) -> Int { super.price() * (100 - self.percent) / 100 }
}
";

#[test]
fn classes() {
    let at = |program: &str, parts: &[&str]| {
        let mut c = Client::new();
        let answer = c.at("textDocument/hover", &format!("{CLASSES}{program}"));
        let text = answer["contents"]["value"].as_str().unwrap_or("").to_string();
        for part in parts {
            assert!(text.contains(part), "{program}: {part:?} is not in {text:?}");
        }
    };
    at("Produ¦ct(\"a\", 1)", &["class Product(name: Str, cents: Int): Priced"]);
    at("fn f(p: Produ¦ct) { }", &["class Product("]);
    at("let p = Product(\"a\", 1); p.na¦me", &["Product.name: Str"]);
    at("let p: Product = Discounted(\"a\", 1, 2); p.pri¦ce()", &["fn Product::price(self) -> Int"]);
    at("let d = Discounted(\"a\", 1, 2); d.lab¦el()", &["fn Product::label(self) -> Str"]);
    for (program, new, after) in [
        // All that replace a method have its name
        ("Product(\"a\", 1).pri¦ce()", "cost", "Product(\"a\", 1).cost()"),
        ("fn f(p: Produ¦ct) { }", "Item", "fn f(p: Item) { }"),
    ] {
        let found = rename(&format!("{CLASSES}{program}"), new).unwrap();
        assert!(found.ends_with(after), "{program}: {found}");
        let mut c = Client::new();
        c.open(&found);
        assert_eq!(c.messages(), Vec::<Value>::new(), "{found}");
    }
    proposed(&format!("{CLASSES}let p = Product(\"a\", 1); p.¦"), &["price", "label", "name", "cents"], &[]);
    proposed(&format!("{CLASSES}let p: Product = Discounted(\"a\", 1, 2); p.¦"), &["price", "label"], &[]);
    proposed(&format!("{CLASSES}let p = ¦"), &["Product", "Discounted"], &[]);
    let mut c = Client::new();
    c.open(CLASSES);
    assert_eq!(c.messages(), Vec::<Value>::new());
    let list = c.ask("textDocument/documentSymbol", json!({"textDocument": {"uri": URI}}));
    let names: Vec<&str> = list.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Priced", "Product", "Discounted"]);
}
