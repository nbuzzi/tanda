use crate::client::{Client, URI};
use serde_json::json;
use std::io::Write;

#[test]
fn begins_and_ends_as_the_protocol_says() {
    let mut c = Client::silent();
    assert_eq!(c.answer("textDocument/hover", json!({}))["error"]["code"], -32002);
    let answer = c.ask("initialize", json!({"capabilities": {}}));
    let can = &answer["capabilities"];
    assert_eq!((&can["positionEncoding"], &can["textDocumentSync"]["change"]), (&json!("utf-16"), &json!(2)));
    // An editor that did not ask for the buttons does not get commands that it does not know.
    assert!(can.get("codeLensProvider").is_none());
    assert_eq!(c.answer("textDocument/codeLens", json!({"textDocument": {"uri": URI}}))["error"]["code"], -32602);
    c.ask("shutdown", json!(null));
    assert_eq!(c.answer("textDocument/hover", json!({}))["error"]["code"], -32600);
    c.tell("exit", json!(null));
    assert_eq!(c.end(), 0);
}

#[test]
fn an_end_without_shutdown_is_an_error() {
    let mut c = Client::new();
    c.tell("exit", json!(null));
    assert_eq!(c.end(), 1);
    assert_eq!(Client::new().end(), 1);
}

#[test]
fn goes_on_after_nonsense() {
    let mut c = Client::new();
    c.raw("{ not json");
    assert_eq!(c.receive()["error"]["code"], -32700);
    c.raw("{\"id\": 77}");
    assert_eq!(c.receive()["error"]["code"], -32600);
    c.raw("[1, 2]");
    assert_eq!(c.receive()["error"]["code"], -32600);
    c.tell("nobody/knows/this", json!({}));
    c.tell("textDocument/didChange", json!({"textDocument": {"uri": "file:///never-opened"}, "contentChanges": [{"text": "x"}]}));
    c.tell("textDocument/didOpen", json!(5));
    assert_eq!(c.answer("nobody/knows/this", json!({}))["error"]["code"], -32601);
    assert_eq!(c.answer("textDocument/hover", json!({"textDocument": {"uri": URI}}))["error"]["code"], -32602);
    c.open("let x = 1;");
    assert_eq!(c.answer("textDocument/hover", json!({"textDocument": {"uri": URI}}))["error"]["code"], -32602);
    assert_eq!(c.answer("textDocument/semanticTokens/range", json!({"textDocument": {"uri": URI}}))["error"]["code"], -32601);
    assert!(c.messages().is_empty());
}

#[test]
fn a_wrong_header_ends_the_server_with_an_error() {
    let mut c = Client::new();
    c.to.as_mut().unwrap().write_all(b"Content-Length: many\r\n\r\n").unwrap();
    c.to = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| c.end()));
    assert!(result.is_err());
}

#[test]
fn a_change_of_a_part_counts_in_utf_16() {
    let mut c = Client::new();
    c.open("let a = \"ñ😀\"; let b = 1;\r\nb");
    assert!(c.messages().is_empty());
    let range = |l1: u32, c1: u32, l2: u32, c2: u32| json!({"start": {"line": l1, "character": c1}, "end": {"line": l2, "character": c2}});
    // `b` in the first line, then `b` in the second one
    c.change(json!([{"range": range(0, 19, 0, 20), "text": "nombre"}, {"range": range(1, 0, 1, 1), "text": "nombre"}]));
    assert!(c.messages().is_empty());
    let hover = c.ask("textDocument/hover", json!({"textDocument": {"uri": URI}, "position": {"line": 1, "character": 2}}));
    assert!(hover["contents"]["value"].as_str().unwrap().contains("nombre: Int"), "{hover}");
    // Without a range it is the whole text.
    c.change(json!([{"text": "\"😀\" + nope"}]));
    assert_eq!(c.messages()[0]["range"], range(0, 7, 0, 11));
}

#[test]
fn fast_typing_gets_one_answer() {
    let mut c = Client::new();
    c.open("");
    c.messages();
    for i in 0..30 {
        c.change(json!([{"text": format!("nope{i}")}]));
    }
    assert!(c.messages()[0]["message"].as_str().unwrap().contains("nope29"));
    assert!(c.notices.len() < 10, "{} answers", c.notices.len());
}

#[test]
fn closing_takes_the_messages_away() {
    let mut c = Client::new();
    c.open("nope");
    assert_eq!(c.messages().len(), 1);
    c.tell("textDocument/didClose", json!({"textDocument": {"uri": URI}}));
    assert_eq!(c.receive()["params"], json!({"uri": URI, "diagnostics": []}));
    assert_eq!(c.answer("textDocument/documentSymbol", json!({"textDocument": {"uri": URI}}))["error"]["code"], -32602);
}

#[test]
fn a_cancelled_request_says_so() {
    let mut c = Client::new();
    c.open("let x = 1;");
    // In one piece, so that the second one is there when the first one is read.
    let one = json!({"jsonrpc": "2.0", "id": "a", "method": "textDocument/hover", "params": {"textDocument": {"uri": URI}, "position": {"line": 0, "character": 4}}});
    let two = json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": "a"}});
    c.raw(&one.to_string());
    c.raw(&two.to_string());
    loop {
        let m = c.receive();
        if m["id"] == "a" {
            // It may have been answered before the second message came.
            assert!(m["error"]["code"] == -32800 || m["result"].is_object(), "{m}");
            break;
        }
    }
}
