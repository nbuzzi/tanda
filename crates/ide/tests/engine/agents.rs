//! What the agents of the person get, and the language server.
use crate::{soon, Place, Window};
use serde_json::{json, Value as Json};
use tanda_ide::window_of;

#[test]
fn settings_for_an_agent_are_shown_before_they_are_written() {
    let place = Place::with(&[(".mcp.json", "{\"mcpServers\": {\"other\": {\"command\": \"x\"}}}\n")]);
    let window = place.window();
    assert_eq!(window.no("agents.show", json!({"agent": "claude"})), "E_TRUST");
    window.trust();
    let list = window.ok("agents.list", json!({}));
    assert_eq!((&list["agents"][0]["id"], &list["agents"][0]["ready"], &list["sharing"]), (&json!("claude"), &json!(false), &json!(false)));
    let shown = window.ok("agents.show", json!({"agent": "claude"}));
    assert!(shown["diff"].as_str().unwrap().contains("+") && shown["words"]["es"].as_str().unwrap().contains("Claude Code"));
    assert!(!place.text(".mcp.json").contains("tanda"));
    assert_eq!(window.no("agents.write", json!({"token": "x"})), "E_TOKEN");
    // Not when it changed after it was shown
    place.put(".mcp.json", "{}");
    assert_eq!(window.no("agents.write", json!({"token": shown["token"]})), "E_CHANGED");
    let token = window.ok("agents.show", json!({"agent": "claude"}))["token"].clone();
    assert_eq!(window.ok("agents.write", json!({"token": token}))["path"], ".mcp.json");
    let written: Json = serde_json::from_str(&place.text(".mcp.json")).unwrap();
    assert_eq!(written["mcpServers"]["tanda"]["args"], json!(["mcp", "--ide"]));
    let token = window.ok("agents.show", json!({"agent": "codex"}))["token"].clone();
    window.ok("agents.write", json!({"token": token}));
    assert!(place.text(".codex/config.toml").contains("[mcp_servers.tanda]"));
    let list = window.ok("agents.list", json!({}));
    let ready: Vec<bool> = list["agents"].as_array().unwrap().iter().map(|a| a["ready"] == true).collect();
    assert_eq!((ready, &list["sharing"]), (vec![true, true, false, false], &json!(true)));
    assert_eq!(window.no("agents.show", json!({"agent": "nobody"})), "E_INPUT");
}

#[test]
fn an_agent_sees_what_is_open_only_when_the_person_wants() {
    let place = Place::new();
    let window = place.trusted();
    let see = || window_of(place.folder.path(), Some(place.home.path().into()));
    window.ok("agents.look", json!({"path": "src/a.tanda", "line": 3, "column": 5, "selected": "read(x)", "unsaved": true}));
    window.ok("program.run", json!({"tag": "r", "path": "a.tanda", "text": "print(\"hi\"); 5"}));
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert!(see().unwrap_err().contains("no window"));
    assert!(!place.home.path().join("windows").exists());

    window.ok("settings.set", json!({"settings": {"agents": true}}));
    let all = see().unwrap();
    assert_eq!(all["open"], json!({"path": "src/a.tanda", "line": 3, "column": 5, "selected": "read(x)", "unsaved": true}));
    assert_eq!((&all["run"]["value"], &all["run"]["printed"], &all["run"]["plan"]), (&json!("5"), &json!("hi\n"), &json!(false)));
    window.ok("program.test", json!({"tag": "r", "path": "a.tanda", "text": "test \"t\" { assert 1 == 2 }"}));
    soon("the tests are there", || see().unwrap()["tests"]["tests"][0]["ok"] == false);
    // No secret of a question is in it.
    let id = window.send("program.run", json!({"tag": "r", "path": "a.tanda", "text": "needs write\n1"}));
    let token = window.event("permissions.asked")["token"].as_str().unwrap().to_string();
    std::thread::sleep(std::time::Duration::from_millis(600));
    let mut todo = vec![place.home.path().to_path_buf()];
    while let Some(path) = todo.pop() {
        if path.is_dir() {
            todo.extend(std::fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
        } else if let Ok(bytes) = std::fs::read(&path) {
            assert!(!String::from_utf8_lossy(&bytes).contains(&token), "{path:?}");
        }
    }
    window.cancel(id);
    let _ = window.answer(id);

    let other = Place::new();
    assert!(window_of(other.folder.path(), Some(place.home.path().into())).is_err());
    window.ok("settings.set", json!({"settings": {"agents": false}}));
    assert!(see().is_err());
    window.ok("settings.set", json!({"settings": {"agents": true}}));
    assert!(see().is_ok());
    window.session.end();
    assert!(see().is_err());
}

fn message(window: &Window, json: Json) {
    let mut message = json;
    message["jsonrpc"] = "2.0".into();
    window.ok("language.send", json!({"message": message}));
}

#[test]
fn the_language_server_answers_and_starts_again() {
    let place = Place::new();
    let window = place.window();
    window.ok("settings.set", json!({"settings": {"agents": true}}));
    assert_eq!(window.no("language.send", json!({"message": {}})), "E_ENDED");
    for _ in 0..2 {
        window.ok("language.start", json!({}));
        message(&window, json!({"id": 1, "method": "initialize", "params": {"capabilities": {}}}));
        let answer = window.event_that("language.message", 20.0, |d| d["message"]["id"] == 1).unwrap();
        assert!(answer["message"]["result"]["capabilities"].is_object());
        message(&window, json!({"method": "initialized", "params": {}}));
        let text = "let a = 1;\na.nothing()";
        let document = json!({"uri": "file:///src/a%20b.tanda", "languageId": "tanda", "version": 1, "text": text});
        message(&window, json!({"method": "textDocument/didOpen", "params": {"textDocument": document}}));
        let told = window.event_that("language.message", 20.0, |d| d["message"]["method"] == "textDocument/publishDiagnostics").unwrap();
        assert_eq!(told["message"]["params"]["diagnostics"][0]["range"]["start"]["line"], 1);
    }
    let see = || window_of(place.folder.path(), Some(place.home.path().into())).unwrap();
    soon("the errors are there", || see()["errors"][0]["path"] == "src/a b.tanda" && see()["errors"][0]["line"] == 2);
    // It ends by itself: that is told, and it can be started again.
    message(&window, json!({"id": 2, "method": "shutdown"}));
    message(&window, json!({"method": "exit"}));
    window.event("language.ended");
    assert_eq!(window.no("language.send", json!({"message": {}})), "E_ENDED");
    window.ok("language.start", json!({}));
    window.ok("language.stop", json!({}));
    assert!(window.events("language.ended").is_empty());
}
