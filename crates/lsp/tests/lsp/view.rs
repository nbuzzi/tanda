//! What is drawn over and beside the text.
use crate::client::{edited, Client, URI};
use serde_json::{json, Value};
use std::path::Path;

fn ask(c: &mut Client, method: &str) -> Value {
    let all = json!({"start": {"line": 0, "character": 0}, "end": {"line": 100_000, "character": 0}});
    c.ask(
        &format!("textDocument/{method}"),
        json!({"textDocument": {"uri": URI}, "range": all, "options": {"tabSize": 2, "insertSpaces": true}}),
    )
}

/// `name kind marks` of each coloured name
fn colours(text: &str) -> Vec<String> {
    let mut c = Client::new();
    c.open(text);
    let answer = ask(&mut c, "semanticTokens/full");
    let numbers: Vec<usize> = answer["data"].as_array().unwrap().iter().map(|n| n.as_u64().unwrap() as usize).collect();
    let kinds = ["variable", "parameter", "function", "method", "property", "struct", "enum", "enumMember"];
    let (mut line, mut column, mut out) = (0, 0, vec![]);
    for t in numbers.chunks(5) {
        column = if t[0] == 0 { column + t[1] } else { t[1] };
        line += t[0];
        let units: Vec<u16> = text.lines().nth(line).unwrap().encode_utf16().skip(column).take(t[2]).collect();
        assert!(t[2] > 0 && units.len() == t[2]);
        out.push(format!("{} {}{}", String::from_utf16(&units).unwrap(), kinds[t[3]], ["", " new", " fixed", " new fixed"][t[4]]));
    }
    out
}

#[test]
fn names_have_the_colour_of_what_they_are() {
    let text = "struct Row { size: Int }\nenum S { A, B(Row) }\nconst K: Int = 1;\nfn f(r: Row) -> S { S::B(r) }\n";
    assert_eq!(
        colours(text),
        [
            "Row struct new",
            "size property new",
            "S enum new",
            "A enumMember new",
            "B enumMember new",
            "Row struct",
            "K variable new fixed",
            "f function new",
            "r parameter new",
            "Row struct",
            "S enum",
            "S enum",
            "B enumMember",
            "r parameter",
        ]
    );
    assert_eq!(
        colours("let s = \"😀\"; let xs = [f\"{s}\"].map(|a| a.len()); let r = {xs, b: 1}; r.b"),
        [
            "s variable new",
            "xs variable new",
            "s variable",
            "map method",
            "a variable new",
            "a variable",
            "len method",
            "r variable new",
            "xs variable",
            "b property",
            "r variable",
            "b property",
        ]
    );
    // The same while a line is not finished
    assert_eq!(colours("let a = 1;\nlet b = a.;\nb"), ["a variable new", "b variable new", "a variable", "b variable"]);
}

fn hints(text: &str) -> Vec<String> {
    let mut c = Client::new();
    c.open(text);
    ask(&mut c, "inlayHint").as_array().unwrap().iter().map(|h| h["label"].as_str().unwrap().to_string()).collect()
}

#[test]
fn types_that_nobody_wrote() {
    assert_eq!(hints("let xs = [1, 2].map(|x| x * 2);"), [": [Int]", ": Int"]);
    assert_eq!(hints("let a = 1; let b: Int = [1].len(); let c = \"x\"; let d = f\"{a}\"; let e = -1.5;"), [""; 0]);
    assert_eq!(hints("for (i, w) in \"a b\".words().enumerate() { print(i, w) }"), [": Int", ": Str"]);
    assert_eq!(hints("let m = {\"a\": 1}; for (k, v) in m { print(k, v) }"), [": {Str: Int}", ": Str", ": Int"]);
    // With a mistake somewhere else, and with a line that is not finished
    assert_eq!(hints("let n = [1].len();\nnope;\nlet m = n + 1;"), [": Int", ": Int"]);
    assert_eq!(hints("let n = [1].len();\nlet z = n."), [": Int"]);
    let mut c = Client::new();
    c.open("let r = [{first: 1, second: \"x\", third: [1.5], fourth: true}];");
    let long = &ask(&mut c, "inlayHint")[0];
    assert!(long["label"].as_str().unwrap().ends_with('…') && long.get("textEdits").is_none(), "{long}");
    assert_eq!(long["tooltip"], "[{first: Int, second: Str, third: [Float], fourth: Bool}]");
}

#[test]
fn folds() {
    let mut c = Client::new();
    c.open("// one\n// two\nfn f(\n  a: Int,\n) {\n  g({\n    a: 1,\n  });\n}\nlet s = \"\"\"\n  x\n  \"\"\"; // no\n// alone\n/* a\nb */\nlet t = f\"\"\"\n {1}\n\"\"\";");
    let list = ask(&mut c, "foldingRange");
    let list: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["startLine"].as_u64().unwrap(), f["endLine"].as_u64().unwrap(), f["kind"].as_str()))
        .collect();
    let comment = Some("comment");
    assert_eq!(list, [(0, 1, comment), (2, 3, None), (4, 7, None), (5, 6, None), (9, 11, None), (13, 14, comment), (15, 17, None)]);
}

#[test]
fn formats_the_lines_that_change() {
    let mut c = Client::new();
    let text = "let a = 1;\r\nlet  b=2;\r\nlet c = 3;\r\n";
    c.open(text);
    let edits = ask(&mut c, "formatting");
    let place = json!({"start": {"line": 1, "character": 0}, "end": {"line": 2, "character": 0}});
    assert_eq!(edits, json!([{"range": place, "newText": "let b = 2;\r\n"}]));
    for text in ["let a = 1;\n", "", "let  a = ;"] {
        c.open(text);
        assert_eq!(ask(&mut c, "formatting"), json!([]), "{text}");
    }
    c.open("\n\n  a\n\n\n");
    assert_eq!(edited("\n\n  a\n\n\n", ask(&mut c, "formatting").as_array().unwrap()), "a\n");
}

#[test]
fn lists_tests_of_a_file_that_is_not_open() {
    let mut c = Client::new();
    let list = c.ask("tanda/tests", json!({"text": "let x = ;\ntest \"a b\" { assert true }\n"}));
    let place = json!({"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 26}});
    assert_eq!(list, json!([{"name": "a b", "range": place}]));
    assert_eq!(c.answer("tanda/tests", json!({}))["error"]["code"], -32602);
}

#[test]
fn buttons_and_repairs_speak_the_language_of_the_editor() {
    let mut c = Client::silent();
    c.ask("initialize", json!({"locale": "es-419", "capabilities": {}, "initializationOptions": {"lenses": true}}));
    c.open("let abc = 1;\nabd");
    let titles =
        |v: Value, at: &str| v.as_array().unwrap().iter().map(|l| l.pointer(at).unwrap().as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(titles(ask(&mut c, "codeLens"), "/command/title"), ["Ejecutar", "Ver el plan"]);
    assert_eq!(titles(ask(&mut c, "codeAction"), "/title"), ["Cambiar abd por abc"]);
}

/// In every program of the repository: the types that can be put in with a click are types, and right.
#[test]
fn every_hint_can_be_written() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut all = vec![];
    for dir in ["bench/speed/tanda", "crates/syntax/src/tests"] {
        all.extend(std::fs::read_dir(root.join(dir)).unwrap().flatten().map(|e| e.path()));
    }
    all.extend(std::fs::read_dir(root.join("bench/agents/tasks")).unwrap().flatten().map(|e| e.path().join("solve.tanda")));
    let mut texts: Vec<String> =
        all.iter().filter(|p| p.extension().is_some_and(|e| e == "tanda")).filter_map(|p| std::fs::read_to_string(p).ok()).collect();
    let site = std::fs::read_to_string(root.join("SPEC.md")).unwrap() + &std::fs::read_to_string(root.join("GUIDE.md")).unwrap();
    texts.extend(site.split("```").skip(1).step_by(2).filter_map(|b| b.strip_prefix("tanda\n").map(String::from)));
    let (mut programs, mut hints) = (0, 0);
    for text in texts {
        let text = text.replace("\r\n", "\n");
        let mut c = Client::new();
        c.open(&text);
        if !c.messages().is_empty() {
            continue;
        }
        let list = ask(&mut c, "inlayHint");
        let edits: Vec<Value> = list.as_array().unwrap().iter().filter_map(|h| h.get("textEdits").map(|e| e[0].clone())).collect();
        let new = edited(&text, &edits);
        c.open(&new);
        assert_eq!(c.messages(), Vec::<Value>::new(), "{new}");
        programs += 1;
        hints += edits.len();
    }
    println!("{programs} programs, {hints} types");
    assert!(programs > 20 && hints > 50, "{programs} {hints}");
}
