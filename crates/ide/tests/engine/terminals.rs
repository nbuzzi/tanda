use crate::runs::{alive, number};
use crate::{soon, Place, Window};
use serde_json::{json, Value as Json};

fn open(window: &Window) -> Json {
    // One that is on every computer of its kind, and says the same everywhere.
    let wanted = if cfg!(windows) { "cmd" } else { "sh" };
    let shells = window.ok("settings.get", json!({}))["shells"].clone();
    assert!(shells.as_array().unwrap().iter().any(|s| s["id"] == wanted), "{shells}");
    window.ok("settings.set", json!({"settings": {"shell": wanted}}));
    window.ok("terminal.open", json!({"columns": 100, "rows": 30}))["terminal"].clone()
}
fn write(window: &Window, terminal: &Json, text: &str) {
    window.ok("terminal.write", json!({"terminal": terminal, "text": text}));
}
/// Reads until this comes, and says that it was drawn.
fn until(window: &Window, terminal: &Json, wanted: &str) -> String {
    let mut all = String::new();
    while !all.contains(wanted) {
        let data =
            window.event_that("terminal.data", 30.0, |d| d["terminal"] == *terminal).unwrap_or_else(|| panic!("no {wanted:?} in {all:?}"));
        all.push_str(data["text"].as_str().unwrap());
        window.ok("terminal.taken", json!({"terminal": terminal, "bytes": data["bytes"]}));
    }
    all
}

#[test]
fn a_terminal_is_a_terminal() {
    let place = Place::with(&[("here.txt", "")]);
    let window = place.trusted();
    let terminal = open(&window);
    if cfg!(windows) {
        write(&window, &terminal, "dir /b & mode con & echo fin^ished\r");
        let all = until(&window, &terminal, "finished");
        assert!(all.contains("here.txt") && all.contains(" 100"), "{all}");
    } else {
        write(&window, &terminal, "ls; stty size; tty; echo $TERM\r");
        let all = until(&window, &terminal, "xterm-256color");
        assert!(all.contains("here.txt") && all.contains("30 100") && all.contains("/dev/"), "{all}");
        window.ok("terminal.resize", json!({"terminal": terminal, "columns": 81, "rows": 20}));
        write(&window, &terminal, "stty size\r");
        until(&window, &terminal, "20 81");
        // Ctrl+C reaches the program and not the shell.
        write(&window, &terminal, "sleep 50; echo it''went on\r");
        std::thread::sleep(std::time::Duration::from_millis(300));
        write(&window, &terminal, "\u{3}");
        write(&window, &terminal, "echo still''here\r");
        until(&window, &terminal, "stillhere");
    }
    window.ok("terminal.resize", json!({"terminal": terminal, "columns": 90, "rows": 25}));
    for (columns, rows) in [(0, 10), (10, 0), (5000, 10)] {
        assert_eq!(window.no("terminal.resize", json!({"terminal": terminal, "columns": columns, "rows": rows})), "E_INPUT");
    }
    write(&window, &terminal, "exit 7\r");
    assert_eq!(window.event("terminal.ended"), json!({"terminal": terminal, "code": 7}));
    assert_eq!(window.no("terminal.write", json!({"terminal": terminal, "text": "x"})), "E_NOT_FOUND");
}

#[test]
fn many_keys_keep_their_order() {
    let place = Place::new();
    let window = place.trusted();
    let terminal = open(&window);
    let text = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJ";
    write(&window, &terminal, "echo ");
    let ids: Vec<u64> = text.chars().map(|c| window.send("terminal.write", json!({"terminal": terminal, "text": c.to_string()}))).collect();
    ids.into_iter().for_each(|id| drop(window.answer(id).unwrap()));
    write(&window, &terminal, if cfg!(windows) { ">out.txt\r" } else { " >out.txt\r" });
    soon("the line was read", || std::fs::read_to_string(place.path("out.txt")).is_ok_and(|t| t.trim() == text));
}

#[test]
fn closing_ends_all_that_runs_in_it() {
    let place = Place::new();
    let window = place.trusted();
    let start = |terminal: &Json| {
        let _ = std::fs::remove_file(place.path("pid.txt"));
        let line = if cfg!(windows) {
            "powershell -NoProfile -Command \"$p = Start-Process ping -ArgumentList '-n 90 127.0.0.1' -WindowStyle Hidden -PassThru; Set-Content pid.txt $p.Id\"\r"
        } else {
            "nohup setsid sleep 90 >/dev/null 2>&1 & echo $! > pid.txt\r"
        };
        write(&window, terminal, line);
        soon("it runs", || number(&place.path("pid.txt")).is_some());
        let id = number(&place.path("pid.txt")).unwrap();
        assert!(alive(&id));
        id
    };
    let terminal = open(&window);
    let id = start(&terminal);
    window.ok("terminal.close", json!({"terminal": terminal}));
    assert_eq!(window.event("terminal.ended"), json!({"terminal": terminal, "code": null}));
    soon("it is gone", || !alive(&id));
    // The end of the shell, of the trust and of the engine do the same.
    let terminal = open(&window);
    let id = start(&terminal);
    write(&window, &terminal, "exit\r");
    window.event("terminal.ended");
    soon("it is gone", || !alive(&id));
    let terminal = open(&window);
    let id = start(&terminal);
    window.ok("trust.forget", json!({}));
    assert_eq!(window.event("terminal.ended")["terminal"], terminal);
    soon("it is gone", || !alive(&id));
    window.trust();
    let terminal = open(&window);
    let id = start(&terminal);
    window.session.end();
    soon("it is gone", || !alive(&id));
}

#[test]
fn a_flood_waits_until_it_is_drawn() {
    let place = Place::new();
    let window = place.trusted();
    let terminal = open(&window);
    let endless = if cfg!(windows) {
        "for /L %i in (0,0,1) do @echo 0123456789012345678901234567890123456789012345678901234567890123456789\r"
    } else {
        "yes 0123456789012345678901234567890123456789\r"
    };
    write(&window, &terminal, endless);
    let mut sum = 0;
    while let Some(data) = window.event_that("terminal.data", 3.0, |_| true) {
        sum += data["bytes"].as_u64().unwrap();
        assert!(sum < 1_048_576 + 65_536, "{sum}");
    }
    assert!(sum >= 1_048_576, "{sum}");
    window.ok("terminal.taken", json!({"terminal": terminal, "bytes": 500_000}));
    assert!(window.event_that("terminal.data", 10.0, |_| true).is_some());
    // It can be closed while it waits.
    window.ok("terminal.close", json!({"terminal": terminal}));
    assert_eq!(window.event("terminal.ended")["code"], Json::Null);
}

#[test]
fn there_are_at_most_eight() {
    let place = Place::with(&[("sub/x", "")]);
    let window = place.trusted();
    let first = open(&window);
    for _ in 1..8 {
        window.ok("terminal.open", json!({"columns": 80, "rows": 24, "path": "sub"}));
    }
    assert_eq!(window.no("terminal.open", json!({"columns": 80, "rows": 24})), "E_BUSY");
    window.ok("terminal.close", json!({"terminal": first}));
    window.event_that("terminal.ended", 30.0, |d| d["terminal"] == first).unwrap();
    for path in ["../", "no"] {
        assert!(["E_PATH", "E_NOT_FOUND"].contains(&&*window.no("terminal.open", json!({"columns": 80, "rows": 24, "path": path}))));
    }
    window.ok("folder.close", json!({}));
    assert_eq!(window.events("terminal.ended").len(), 7);
}
