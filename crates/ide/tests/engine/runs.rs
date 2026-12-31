use crate::attacks::link;
use crate::{soon, Fault, Place, Window};
use serde_json::{json, Value as Json};
use std::path::Path;

fn program(tag: &str, text: &str) -> Json {
    json!({"tag": tag, "path": "clean.tanda", "text": text})
}

/// Runs it and gives this answer to every question.
fn run(window: &Window, method: &str, text: &str, answer: &str) -> (Result<Json, Fault>, Option<Json>) {
    let id = window.send(method, program("r", text));
    let question = window.event_that("permissions.asked", 0.0, |_| true).or_else(|| {
        // Either a question comes, or the answer.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while std::time::Instant::now() < until {
            if let Some(question) = window.event_that("permissions.asked", 0.05, |_| true) {
                return Some(question);
            }
            if window.answers.borrow().iter().any(|a| a["id"] == id) {
                return None;
            }
        }
        panic!("neither a question nor an answer");
    });
    if let Some(question) = &question {
        window.ok("permissions.answer", json!({"token": question["token"], "answer": answer}));
    }
    (window.answer(id), question)
}

/// A program that waits, or starts another one that writes its number and waits.
fn waiting(place: &Place) -> (&'static str, String) {
    if cfg!(windows) {
        let script = "$p = Start-Process ping -ArgumentList '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru; Set-Content pid.txt $p.Id; Start-Sleep 60";
        place.put("wait.ps1", script);
        ("powershell", r#"["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "wait.ps1"]"#.into())
    } else {
        ("sh", r#"["-c", "setsid sleep 60 & echo $! > pid.txt; wait"]"#.into())
    }
}

pub fn alive(id: &str) -> bool {
    if cfg!(target_os = "linux") {
        return std::fs::read_to_string(format!("/proc/{id}/stat")).is_ok_and(|s| !s.contains(") Z"));
    }
    let (name, args) = if cfg!(windows) { ("tasklist", vec!["/NH", "/FI"]) } else { ("ps", vec!["-o", "stat=", "-p"]) };
    let filter = if cfg!(windows) { format!("PID eq {id}") } else { id.into() };
    let out = std::process::Command::new(name).args(args).arg(filter).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if cfg!(windows) {
        text.contains(id)
    } else {
        !text.is_empty() && !text.starts_with('Z')
    }
}

pub fn number(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    Some(text.trim().trim_start_matches('\u{feff}').to_string()).filter(|t| !t.is_empty())
}

#[test]
fn plan_run_and_undo() {
    let place = Place::with(&[("a.json", "[1]\n"), ("old.csv", "x\n")]);
    let window = place.trusted();
    let text = r#"
needs write
write("a.json", "[2]\n");
write("new/b.txt", "b\n");
rename("old.csv", "moved.csv");
print("one");
print("two");
{"n": 3}
"#;
    let (plan, question) = run(&window, "program.plan", text, "once");
    let question = question.unwrap();
    assert_eq!((&question["tag"], &question["path"]), (&json!("r"), &json!("clean.tanda")));
    assert_eq!(question["permissions"][0]["words"]["es"], "Puede cambiar, crear y borrar cualquier archivo de esta carpeta.");
    assert_eq!((&question["permissions"][0]["reach"], &question["permissions"][0]["names"]), (&json!("folder"), &json!([])));
    let plan = plan.unwrap();
    assert_eq!((&plan["ok"], &plan["value"], &plan["printed"]), (&json!(true), &json!("{\"n\":3}"), &json!("one\ntwo\n")), "{plan}");
    assert_eq!(place.text("a.json"), "[1]\n");
    let kinds = |answer: &Json| -> Vec<String> {
        let mut all: Vec<String> =
            answer["changes"].as_array().unwrap().iter().map(|c| format!("{} {} {}", c["kind"], c["from"], c["path"])).collect();
        all.sort();
        all
    };
    let expect = ["\"create\" null \"new/b.txt\"", "\"edit\" null \"a.json\"", "\"move\" \"old.csv\" \"moved.csv\""];
    assert_eq!(kinds(&plan), expect);
    let edit = plan["changes"].as_array().unwrap().iter().find(|c| c["kind"] == "edit").unwrap().clone();
    assert!(edit["diff"].as_str().unwrap().contains("-[1]\n+[2]\n") && edit["added"] == 1 && edit["removed"] == 1, "{edit}");
    let lines: Vec<Json> = window.events("program.printed").iter().flat_map(|e| e["lines"].as_array().unwrap().clone()).collect();
    assert_eq!(lines, ["one", "two"]);

    let (done, question) = run(&window, "program.run", text, "folder");
    assert!(question.is_some());
    assert_eq!(kinds(&done.unwrap()), expect);
    assert_eq!((place.text("a.json"), place.text("moved.csv")), ("[2]\n".into(), "x\n".into()));
    assert!(window.event_that("files.changed", 5.0, |d| d["paths"].as_array().is_some_and(|p| p.contains(&json!("new/b.txt")))).is_some());
    let back = window.ok("program.undo", json!({}));
    for path in ["a.json", "new/b.txt", "old.csv", "moved.csv"] {
        assert!(back["changes"].as_array().unwrap().iter().any(|c| c["path"] == path), "{back}");
    }
    assert_eq!((place.text("a.json"), place.path("moved.csv").exists()), ("[1]\n".into(), false));
    assert_eq!(window.no("program.undo", json!({})), "E_NOT_FOUND");
    // It is remembered now, for each program here.
    let (done, question) = run(&window, "program.run", text, "no");
    assert!(done.is_ok() && question.is_none());
    place.put("a.json", "mine");
    assert_eq!(window.no("program.undo", json!({})), "E_CHANGED");
    assert_eq!(place.text("a.json"), "mine");
}

#[test]
fn a_program_that_is_wrong_or_fails_is_an_answer() {
    let place = Place::with(&[("a.json", "[1]\n")]);
    let window = place.trusted();
    let refused = window.ok("program.run", program("r", "let x: Int = 1;\nx.nothing()"));
    assert_eq!((&refused["ok"], &refused["problems"][0]["line"]), (&json!(false), &json!(2)), "{refused}");
    assert!(refused["problems"][0]["code"].as_str().unwrap().starts_with('C'));
    assert_eq!(window.ok("program.plan", program("r", "let ="))["problems"][0]["code"].as_str().unwrap().chars().next(), Some('P'));
    let (failed, _) = run(&window, "program.run", "needs write\nwrite(\"a.json\", \"[2]\");\nfail(\"no\")", "folder");
    let failed = failed.unwrap();
    assert_eq!((&failed["ok"], &failed["problems"][0]["code"], &failed["problems"][0]["line"]), (&json!(false), &json!("R008"), &json!(3)));
    assert_eq!((place.text("a.json"), &failed["changes"]), ("[1]\n".into(), &json!([])));
    // It does not do what it did not declare, also when it is allowed here.
    let undeclared = window.ok("program.run", program("r", "exists(\"a.json\")"));
    assert_eq!(undeclared["value"], "true");
    // The path is not known before it runs, or the check would say it already.
    let text = "needs write(\"sub\")\nlet to = [\"a\", \"json\"].join(\".\");\nwrite(to, \"[2]\")";
    let (outside, question) = run(&window, "program.run", text, "once");
    assert!(question.is_none(), "the whole folder was allowed before");
    assert_eq!(outside.unwrap()["problems"][0]["code"], "R011");
    assert_eq!(place.text("a.json"), "[1]\n");
}

#[test]
fn only_what_is_missing_is_asked() {
    let place = Place::with(&[("a", "1")]);
    let window = place.trusted();
    let out = Place::with(&[("x.txt", "far")]);
    let far = out.path("x.txt").to_string_lossy().replace('\\', "/");
    let text = format!("needs write(\"sub\"), read({far:?}), net(\"example.invalid\"), env(\"TANDA_TEST_A\", \"TANDA_TEST_B\"), exec(\"git\")\nread({far:?})");
    let (end, question) = run(&window, "program.run", &text, "no");
    assert_eq!(end.unwrap_err().0, "E_DENIED");
    let asked = question.unwrap()["permissions"].clone();
    let short: Vec<String> =
        asked.as_array().unwrap().iter().map(|p| format!("{} {}", p["kind"].as_str().unwrap(), p["reach"].as_str().unwrap())).collect();
    assert_eq!(short, ["write folder", "read outside", "exec all", "net outside", "env outside"]);
    assert_eq!(asked[4]["names"], json!(["TANDA_TEST_A", "TANDA_TEST_B"]));
    assert_eq!(window.ok("permissions.list", json!({}))["permissions"], json!([]));

    let (end, _) = run(&window, "program.run", &text, "folder");
    assert_eq!(end.unwrap()["value"], "far");
    let kept = window.ok("permissions.list", json!({}))["permissions"].as_array().unwrap().clone();
    assert_eq!(kept.len(), 6);
    let git = kept.iter().find(|p| p["kind"] == "exec").unwrap();
    window.ok("permissions.forget", json!({"id": git["id"]}));
    let (_, question) = run(&window, "program.run", &text, "once");
    assert_eq!(question.unwrap()["permissions"].as_array().unwrap().len(), 1);
    // A plan starts nothing, so it does not ask for that.
    let (plan, question) = run(&window, "program.plan", "needs exec(\"npm\")\nexec(\"npm\", [\"x\"]).out", "no");
    assert!(question.is_none());
    assert_eq!(plan.unwrap()["problems"][0]["code"], "R011");
    window.ok("permissions.forget", json!({}));
    assert_eq!(window.ok("permissions.list", json!({}))["permissions"], json!([]));
}

#[test]
fn a_link_out_of_the_folder_is_asked_as_what_it_is() {
    let outside = Place::new();
    let place = Place::new();
    link(outside.folder.path(), &place.path("logs"));
    let window = place.trusted();
    let (_, _) = run(&window, "program.run", "needs write\n1", "folder");
    let (end, question) = run(&window, "program.run", "needs write(\"logs\")\nwrite(\"logs/a\", \"x\")", "no");
    let asked = question.expect("the folder was allowed, and this is outside of it")["permissions"][0].clone();
    assert_eq!((&asked["reach"], end.unwrap_err().0), (&json!("outside"), "E_DENIED".into()));
    assert!(!outside.path("a").exists());
}

#[test]
fn an_answer_counts_once_and_with_the_right_token() {
    let place = Place::new();
    let window = place.trusted();
    let id = window.send("program.run", program("r", "needs write\n1"));
    let token = window.event("permissions.asked")["token"].clone();
    for wrong in [json!("x"), json!(""), json!("0".repeat(64))] {
        assert_eq!(window.no("permissions.answer", json!({"token": wrong, "answer": "once"})), "E_TOKEN");
    }
    assert_eq!(window.no("permissions.answer", json!({"token": token, "answer": "yes"})), "E_INPUT");
    // The one of trust is another kind.
    let trust = window.ok("trust.ask", json!({}))["token"].clone();
    assert_eq!(window.no("permissions.answer", json!({"token": trust, "answer": "once"})), "E_TOKEN");
    assert_eq!(window.no("program.run", program("r2", "1")), "E_BUSY");
    assert_eq!(window.no("program.undo", json!({})), "E_BUSY");
    window.ok("permissions.answer", json!({"token": token, "answer": "once"}));
    assert_eq!(window.answer(id).unwrap()["value"], "1");
    assert_eq!(window.no("permissions.answer", json!({"token": token, "answer": "once"})), "E_TOKEN");

    let id = window.send("program.run", program("r3", "needs write\n1"));
    let token = window.event("permissions.asked")["token"].clone();
    window.cancel(id);
    assert_eq!(window.answer(id), Err(("E_CANCELLED".into(), json!({"ran": []}))));
    assert_eq!(window.event("permissions.closed"), json!({"tag": "r3"}));
    assert_eq!(window.no("permissions.answer", json!({"token": token, "answer": "folder"})), "E_TOKEN");
    assert_eq!(window.ok("program.run", program("r4", "2"))["value"], "2");
}

#[test]
fn tests_say_their_line_and_change_nothing() {
    let place = Place::with(&[("a", "1")]);
    let window = place.trusted();
    let text = "needs write\n\ntest \"good\" { write(\"a\", \"2\"); print(\"in\"); assert read(\"a\") == \"2\" }\n\ntest \"bad\" {\n  assert read(\"a\") == \"2\"\n}\n";
    let (end, _) = run(&window, "program.test", text, "once");
    let end = end.unwrap();
    assert_eq!(end["problems"], json!([]));
    assert_eq!(end["tests"][0], json!({"name": "good", "line": 3, "ok": true, "printed": "in\n", "problem": null}));
    let bad = &end["tests"][1];
    assert_eq!(
        (&bad["line"], &bad["ok"], &bad["problem"]["code"], &bad["problem"]["line"]),
        (&json!(5), &json!(false), &json!("R005"), &json!(6))
    );
    let told = window.events("program.tested");
    assert_eq!((told.len(), &told[1]["test"]), (2, bad));
    assert_eq!(place.text("a"), "1");
    assert!(window.ok("program.test", program("r", "let ="))["problems"][0]["code"].is_string());
}

#[test]
fn a_run_can_be_stopped() {
    let place = Place::with(&[("a", "1")]);
    let window = place.trusted();
    let id = window.send("program.run", program("r", "let mut n = 0;\nprint(\"begin\");\nwhile true { n = (n + 1) % 7; }\nn"));
    assert_eq!(window.event("program.printed")["lines"], json!(["begin"]));
    let began = std::time::Instant::now();
    window.cancel(id);
    assert_eq!(window.answer(id), Err(("E_CANCELLED".into(), json!({"ran": []}))));
    assert!(began.elapsed().as_secs() < 5);

    // With a program that started another one, and a change that was already on the disk
    let (name, args) = waiting(&place);
    let text = format!("needs write, exec(\"{name}\")\nwrite(\"a\", \"2\");\nexec(\"{name}\", {args});");
    let id = window.send("program.run", program("r", &text));
    let token = window.event("permissions.asked")["token"].clone();
    window.ok("permissions.answer", json!({"token": token, "answer": "folder"}));
    soon("the second program runs", || number(&place.path("pid.txt")).is_some());
    let second = number(&place.path("pid.txt")).unwrap();
    assert!(alive(&second) && place.text("a") == "2");
    window.cancel(id);
    assert_eq!(window.answer(id), Err(("E_CANCELLED".into(), json!({"ran": [name]}))));
    assert_eq!(place.text("a"), "1");
    soon("the second program is gone", || !alive(&second));

    // The same by closing the folder
    std::fs::remove_file(place.path("pid.txt")).unwrap();
    let id = window.send("program.run", program("r", &text));
    soon("the second program runs", || number(&place.path("pid.txt")).is_some());
    let second = number(&place.path("pid.txt")).unwrap();
    window.ok("folder.close", json!({}));
    assert_eq!(window.answer(id).unwrap_err().0, "E_CANCELLED");
    assert_eq!(place.text("a"), "1");
    soon("the second program is gone", || !alive(&second));
}

#[test]
fn what_a_program_leaves_running_ends_with_it() {
    let place = Place::new();
    let window = place.trusted();
    let text = if cfg!(windows) {
        place.put(
            "leave.ps1",
            "$p = Start-Process ping -ArgumentList '-n 60 127.0.0.1' -WindowStyle Hidden -PassThru; Set-Content pid.txt $p.Id",
        );
        "needs exec(\"powershell\")\nexec(\"powershell\", [\"-NoProfile\", \"-ExecutionPolicy\", \"Bypass\", \"-File\", \"leave.ps1\"]).code"
    } else {
        "needs exec(\"sh\")\nexec(\"sh\", [\"-c\", \"setsid sleep 60 >/dev/null 2>&1 & echo $! > pid.txt\"]).code"
    };
    let (end, _) = run(&window, "program.run", text, "once");
    let end = end.unwrap();
    assert_eq!((&end["value"], end["ran"].as_array().unwrap().len()), (&json!("0"), 1), "{end}");
    let left = number(&place.path("pid.txt")).unwrap();
    soon("it is gone", || !alive(&left));
}

#[test]
fn what_is_printed_has_a_limit() {
    let place = Place::new();
    let window = place.trusted();
    let line = "x".repeat(1000);
    let end = window.ok("program.run", program("r", &format!("for i in 0..5000 {{ print(\"{line}\"); }}")));
    let printed = end["printed"].as_str().unwrap();
    assert!(printed.len() <= 1_048_576 + 100 && printed.len() > 1_000_000);
    assert!(printed.lines().last().unwrap().contains("not shown"));
    let told: usize = window
        .events("program.printed")
        .iter()
        .flat_map(|e| e["lines"].as_array().unwrap().clone())
        .map(|l| l.as_str().unwrap().len() + 1)
        .sum();
    assert_eq!(told, printed.len());
}

#[test]
fn large_changes_have_no_diff() {
    let place = Place::new();
    let window = place.trusted();
    let text = "needs write\nlet big = [\"é line of text\\n\"].map(|t| t.repeat(300000)).join(\"\");\nwrite(\"big.txt\", big);\nwrite(\"small.txt\", \"s\\n\");";
    let (end, _) = run(&window, "program.plan", text, "once");
    let end = end.unwrap();
    assert_eq!(end["problems"], json!([]));
    let of = |name: &str| end["changes"].as_array().unwrap().iter().find(|c| c["path"] == name).cloned().unwrap();
    assert_eq!((&of("big.txt")["diff"], &of("big.txt")["added"]), (&Json::Null, &json!(300_000)));
    assert!(of("small.txt")["diff"].as_str().unwrap().contains("+s"));
}

// ---- programs of several files ----

const VIEW: &str = "@view hello(name: Str)\n<p>{name}</p>\n";

fn of(path: &str, text: &str) -> Json {
    json!({"tag": "m", "path": path, "text": text})
}

#[test]
fn a_program_runs_and_is_tested_with_the_files_that_it_uses() {
    let place = Place::with(&[("lib/twice.tanda", "fn twice(n: Int) -> Int { n * 2 }\n"), ("views/hello.tanda.html", VIEW)]);
    let window = place.trusted();
    // The paths begin at the file that has the `use`.
    let text = "use \"../lib/twice.tanda\";\nuse \"../views/hello.tanda.html\";\ntest \"it\" { assert twice(2) == 4; }\nrender_html(hello(\"a\")) + str(twice(21))\n";
    let ended = window.ok("program.run", of("app/main.tanda", text));
    assert_eq!((&ended["ok"], &ended["value"]), (&json!(true), &json!("<p>a</p>42")), "{ended}");
    let tested = window.ok("program.test", of("app/main.tanda", text));
    assert_eq!((&tested["tests"][0]["ok"], &tested["tests"][0]["line"]), (&json!(true), &json!(3)), "{tested}");
    // A mistake in a used file says which file, and the line there.
    place.put("lib/twice.tanda", "// wrong\nfn twice(n: Int) -> Int { nope }\n");
    let problem = window.ok("program.run", of("app/main.tanda", text))["problems"][0].clone();
    assert_eq!((&problem["code"], &problem["file"], &problem["line"]), (&json!("C010"), &json!("lib/twice.tanda"), &json!(2)), "{problem}");
    // So does one that happens while it runs.
    place.put("lib/twice.tanda", "fn twice(n: Int) -> Int {\n  n / 0\n}\n");
    let problem = window.ok("program.run", of("app/main.tanda", text))["problems"][0].clone();
    assert_eq!((&problem["file"], &problem["line"]), (&json!("lib/twice.tanda"), &json!(2)), "{problem}");
}

#[test]
fn a_file_is_checked_with_the_files_that_it_uses_before_anybody_trusts_the_folder() {
    let place = Place::with(&[("item.tanda", "struct Item { name: Str }\n"), ("views/list.tanda.html", "saved text, not looked at")]);
    let window = place.window();
    let check = |path: &str, text: &str| window.ok("language.check", json!({"path": path, "text": text}))["problems"].clone();
    let view = "@use \"../item.tanda\"\n@view row(item: Item)\n<li>{item.name}</li>\n";
    assert_eq!(check("views/list.tanda.html", view), json!([]));
    // The text of the editor counts.
    let wrong = check("views/list.tanda.html", &view.replace("item.name", "item.nme"));
    assert_eq!(
        (&wrong[0]["code"], &wrong[0]["line"], &wrong[0]["column"], &wrong[0]["file"]),
        (&json!("C020"), &json!(3), &json!(11), &Json::Null),
        "{wrong}"
    );
    let main = "use \"item.tanda\";\nprint(Item { name: \"a\" }.name);\n";
    assert_eq!(check("main.tanda", main), json!([]));
    assert_eq!(check("new/unsaved.tanda", "use \"../item.tanda\";\nItem { name: \"a\" }\n"), json!([]));
    place.put("item.tanda", "struct Item { name: Nope }\n");
    let other = check("views/list.tanda.html", view);
    assert_eq!((&other[0]["file"], &other[0]["line"]), (&json!("item.tanda"), &json!(1)), "{other}");
    // Nothing outside of the folder is read, and only programs and views are checked.
    let out = check("main.tanda", "use \"../secret.tanda\";\n1\n");
    assert_eq!(out[0]["code"], json!("P010"), "{out}");
    for (path, text) in [("notes.txt", "1"), ("", "1"), ("../main.tanda", "1")] {
        let code = window.no("language.check", json!({"path": path, "text": text}));
        assert!(["E_INPUT", "E_OUTSIDE", "E_PATH"].contains(&&*code), "{path}: {code}");
    }
}

#[test]
fn the_debugger_steps_over_the_files_that_are_used() {
    let lib = "fn twice(n: Int) -> Int {\n  let m = n * 2;\n  m\n}\n\n\n\n\n\n";
    let place = Place::with(&[("twice.tanda", lib)]);
    let window = place.trusted();
    let text = "use \"twice.tanda\";\nlet a = twice(1);\nprint(a);\n";
    // Line 3 is the last line of the program, where the stops of the other file would have landed.
    window.ok("debug.start", json!({"tag": "d", "path": "main.tanda", "text": text, "breakpoints": [3]}));
    let stopped = window.event("debug.stopped");
    assert_eq!(stopped["line"], json!(3), "{stopped}");
    // It did not stop inside of `twice`, and the variable of line 2 is there.
    assert!(stopped["frames"].as_array().unwrap().len() == 1 && stopped["frames"].to_string().contains("\"a\""), "{stopped}");
    window.ok("debug.continue", json!({}));
    let ended = window.event("debug.ended");
    assert_eq!((&ended["ok"], &ended["printed"]), (&json!(true), &json!("2\n")), "{ended}");
}

#[test]
fn a_server_of_the_ide_answers_side_by_side_when_the_setting_says_so() {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::{Duration, Instant};
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let place = Place::new();
    let window = place.trusted();
    let text = format!("needs listen(\"{port}\")\n@get(\"/slow\")\nfn slow() -> Str {{ wait(3.0); \"done\" }}\nweb_serve(\"{port}\");\n");
    let both = |workers: u64| {
        window.ok("settings.set", json!({"settings": {"workers": workers}}));
        let id = window.send("program.run", of("server.tanda", &text));
        if let Some(question) = window.event_that("permissions.asked", 2.0, |_| true) {
            window.ok("permissions.answer", json!({"token": question["token"], "answer": "folder"}));
        }
        soon("the server listens", || TcpStream::connect(("127.0.0.1", port)).is_ok());
        std::thread::sleep(Duration::from_millis(100));
        let ask = move || {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.write_all(b"GET /slow HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            assert!(answer.ends_with("\"done\""), "{answer}");
        };
        let began = Instant::now();
        let other = std::thread::spawn(ask);
        ask();
        other.join().unwrap();
        let took = began.elapsed();
        window.cancel(id);
        let _ = window.answer(id);
        soon("the server is gone", || TcpStream::connect(("127.0.0.1", port)).is_err());
        took
    };
    let one = both(1);
    assert!(one >= Duration::from_millis(5900), "{one:?}");
    let four = both(4);
    // Far from both 3 s and 6 s: a full run of the tests leaves a computer late by more than a second.
    assert!(four < Duration::from_millis(5500), "{four:?}");
    assert_eq!(window.no("settings.set", json!({"settings": {"workers": 65}})), "E_INPUT");
}

#[test]
fn without_a_tanda_to_run_native_code_the_interpreter_runs_and_says_so() {
    let place = Place::new();
    let window = place.trusted();
    window.ok("settings.set", json!({"settings": {"native": true}}));
    let ran = window.ok("program.run", of("main.tanda", "print(1 + 1);\n"));
    assert_eq!(ran["ok"], true, "{ran}");
    let printed = ran["printed"].as_str().unwrap();
    assert!(printed.ends_with("2\n") && ran.get("native").is_none(), "{ran}");
    // On other processors there is no native code to speak of.
    assert_eq!(printed.contains("native code could not be started"), cfg!(target_arch = "x86_64"), "{ran}");
}

#[test]
fn stop_reaches_the_interpreter_after_a_tanda_that_could_not_run_native_code() {
    let place = Place::new();
    // This program of tests refuses the word, as a `tanda` of before would.
    let window = Window::with(place.home.path(), Some(std::env::current_exe().unwrap()));
    window.open(place.folder.path());
    window.trust();
    window.ok("settings.set", json!({"settings": {"native": true}}));
    let id = window.send("program.run", of("main.tanda", "print(\"waiting\");\nwait(50.0);\n"));
    assert!(window.event_that("program.printed", 20.0, |data| data["lines"].to_string().contains("waiting")).is_some());
    let began = std::time::Instant::now();
    window.cancel(id);
    assert_eq!(window.answer(id).unwrap_err().0, "E_CANCELLED");
    // Much sooner than the limit of time of a run, which is 60 s.
    assert!(began.elapsed() < std::time::Duration::from_secs(20), "{:?}", began.elapsed());
}

/// The other process is gone without a word after it was told to stop: that was the stop, and no mistake of the program.
#[cfg(all(unix, target_arch = "x86_64"))]
#[test]
fn a_stop_that_ends_the_other_process_before_it_answers_is_a_stop() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    // It takes the program, waits for the stop and says nothing.
    let tanda = place.home.path().join("tanda");
    let got = place.home.path().join("got");
    let script =
        format!("#!/bin/sh\necho '{{\"ready\":\"{}\"}}'\nread order\n: > '{}'\nread stop\n", env!("CARGO_PKG_VERSION"), got.display());
    std::fs::write(&tanda, script).unwrap();
    std::fs::set_permissions(&tanda, std::fs::Permissions::from_mode(0o755)).unwrap();
    let window = Window::with(place.home.path(), Some(tanda));
    window.open(place.folder.path());
    window.trust();
    window.ok("settings.set", json!({"settings": {"native": true}}));
    let id = window.send("program.run", of("main.tanda", "1\n"));
    soon("it has the program", || got.exists());
    window.cancel(id);
    assert_eq!(window.answer(id).unwrap_err().0, "E_CANCELLED");
}
