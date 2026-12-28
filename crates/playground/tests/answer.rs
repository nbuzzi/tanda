//! What a page gets for a request. That programs end as with the command is tested by `site/tools/tests/wasm.test.mjs`.
use serde_json::{json, Value as Json};

fn ask(request: Json) -> Json {
    serde_json::from_str(&tanda_playground::answer(&request.to_string())).unwrap()
}

fn run(source: &str) -> Json {
    ask(json!({"do": "run", "source": source, "files": [{"path": "data/a.txt", "text": "one\n"}, {"path": "b.png", "base64": "AP8="}]}))
}

#[test]
fn a_run_gives_output_changes_and_all_files() {
    let answer = run("needs write\nprint(\"hi\")\nwrite(\"new.txt\", read(\"data/a.txt\"))\nremove(\"b.png\")\nfor i in 0..3 { }\nread(\"new.txt\").len()");
    assert_eq!(answer["ok"], true, "{answer}");
    assert!(answer["out"].as_str().unwrap().starts_with("hi\n4"), "{answer}");
    assert!(answer["out"].as_str().unwrap().contains("+ new.txt") && !answer["said"].as_str().unwrap().contains("new.txt"), "{answer}");
    assert!(answer["steps"].as_u64().unwrap() > 0);
    let changes: Vec<_> =
        answer["changes"].as_array().unwrap().iter().map(|c| (c["path"].as_str().unwrap(), c["kind"].as_str().unwrap())).collect();
    assert_eq!(changes, [("b.png", "delete"), ("new.txt", "create")]);
    assert_eq!(answer["files"], json!([{"path": "data/a.txt", "text": "one\n"}, {"path": "new.txt", "text": "one\n"}]));
}

#[test]
fn a_plan_and_a_failed_run_give_no_files() {
    let source = "needs write\nwrite(\"new.txt\", \"1\")";
    let plan = ask(json!({"do": "plan", "source": source, "files": []}));
    assert_eq!((&plan["ok"], &plan["files"]), (&json!(true), &Json::Null));
    assert!(plan["changes"][0]["diff"].as_str().unwrap().contains("+1"), "{plan}");
    let failed = run(&format!("{source}\nfail(\"no\")"));
    assert_eq!((&failed["ok"], &failed["files"], &failed["changes"]), (&json!(false), &Json::Null, &Json::Null));
}

#[test]
fn a_program_uses_other_files_of_the_page() {
    let files = json!([{"path": "lib/a.tanda", "text": "fn twice(n: Int) -> Int { n * 2 }"}, {"path": "lib/b.tanda", "text": "fn bad() -> Int { \"\" }"}]);
    let run = |source: &str| ask(json!({"do": "run", "source": source, "files": files}));
    assert_eq!(run("use \"lib/a.tanda\";\nlet t = clock();\nassert clock() >= t;\ntwice(4)")["said"], "8");
    let lost = run("use \"lib/aa.tanda\";\n1");
    assert_eq!((&lost["problems"][0]["code"], &lost["problems"][0]["fix"]["text"]), (&json!("P010"), &json!("\"lib/a.tanda\"")), "{lost}");
    let other = run("1;\nuse \"lib/b.tanda\";\n1");
    let problem = &other["problems"][0];
    assert_eq!((&problem["file"], &problem["line"], problem["from"].as_u64()), (&json!("lib/b.tanda"), &json!(1), Some(7)), "{other}");
}

#[test]
fn places_count_as_in_javascript() {
    let answer = ask(json!({"do": "check", "source": "let a = \"😀é\"; pront(a)"}));
    let problem = &answer["problems"][0];
    // The first one is two units, and é is one.
    assert_eq!((problem["from"].as_u64(), problem["fix"]["text"].as_str()), (Some(15), Some("print")), "{answer}");
    let fixed = ask(json!({"do": "fix", "source": "let a = \"😀é\"; pront(a)"}));
    assert_eq!(fixed["source"], "let a = \"😀é\"; print(a)");
}

#[test]
fn what_a_browser_does_not_have_is_named() {
    for (source, kind) in [
        ("needs exec\nexec(\"ls\", [])", "exec"),
        ("needs net\nget(\"https://example.com\").status", "net"),
        ("needs net\nrequest(\"PUT\", \"https://example.com\", \"\", {}).status", "net"),
        ("needs lib(\"m\")\nextern \"m\" { fn cos(x: f64) -> f64; }\ncos(0.0)", "lib"),
        ("needs listen(\"8080\")\nlisten(\"8080\").port()", "listen"),
        ("needs window\ngl_open(\"a\", 10, 10).gl_is_open()", "window"),
        ("needs read\nread(\"../x\")", "path"),
    ] {
        let answer = run(source);
        assert_eq!((answer["problems"][0]["code"].as_str(), &answer["refused"]), (Some("R011"), &json!([kind])), "{answer}");
    }
    let answer = run("needs env\nenv(\"HOME\")");
    assert_eq!((&answer["ok"], &answer["refused"]), (&json!(true), &json!(["env"])), "{answer}");
}

#[test]
fn tests_do_not_change_the_files_of_each_other() {
    let source = "needs write\ntest \"a\" { append(\"data/a.txt\", \"x\"); assert read(\"data/a.txt\") == \"one\\nx\" }\ntest \"b\" { assert read(\"data/a.txt\") == \"x\" }";
    let answer = ask(json!({"do": "test", "source": source, "files": [{"path": "data/a.txt", "text": "one\n"}]}));
    assert_eq!(answer["ok"], false);
    let passed: Vec<_> = answer["tests"].as_array().unwrap().iter().map(|t| t["error"].is_null()).collect();
    assert_eq!(passed, [true, false], "{answer}");
}

#[test]
fn a_wrong_request_is_answered() {
    for request in ["", "{}", "[]", r#"{"source": "1"}"#, r#"{"source": "1", "do": "x"}"#] {
        assert_eq!(serde_json::from_str::<Json>(&tanda_playground::answer(request)).unwrap()["ok"], false);
    }
    for files in
        [json!([{"path": "../a", "text": ""}]), json!([{"path": "a", "text": ""}, {"path": "a/b", "text": ""}]), json!([{"path": "a"}])]
    {
        assert_eq!(ask(json!({"do": "run", "source": "1", "files": files}))["ok"], false);
    }
}

#[test]
fn a_program_gets_arguments_and_input() {
    let source = "(args(), stdin())";
    let answer = ask(json!({"do": "run", "source": source, "files": [], "args": ["a", "b c"], "stdin": "x\n"}));
    assert_eq!(answer["ok"], true, "{answer}");
    assert!(answer["out"].as_str().unwrap().contains("b c"), "{answer}");
    assert_eq!(ask(json!({"do": "run", "source": source, "files": []}))["problems"][0]["code"], "R010");
}

#[test]
fn what_was_saved_stays_after_an_error() {
    let source =
        "needs write\nwrite(\"a\", \"1\");\nsave();\nlet t = try { write(\"b\", \"2\"); fail(\"x\") };\nwrite(\"c\", \"3\");\nfail(\"no\")";
    let answer = ask(json!({"do": "run", "source": source, "files": []}));
    assert_eq!((&answer["ok"], &answer["files"]), (&json!(false), &json!([{"path": "a", "text": "1"}])), "{answer}");
}
