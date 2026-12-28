import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const source = readFileSync(new URL("../../../crates/std/src/ssr.rs", import.meta.url), "utf8");
const script = source.match(/const PROGRESSIVE_JS: &str = r#"([\s\S]*?)"#;/)[1];

test("SSR passes the selected submit button to FormData and the action", () => {
  const listeners = new Map();
  const island = {};
  const attrs = new Map([["data-tanda-action", "/save"], ["data-tanda-event", "submit"]]);
  const form = { getAttribute: (key) => attrs.get(key), closest: () => island };
  const submitter = { name: "intent", value: "publish" };
  let sent;
  let prevented = false;

  runInNewContext(script, {
    document: { addEventListener: (type, listener) => listeners.set(type, listener) },
    FormData: class {
      constructor(element, selected) {
        assert.equal(element, form);
        assert.equal(selected, submitter);
      }
      forEach(visit) {
        visit("Hello", "title");
        visit(submitter.value, submitter.name);
      }
    },
    fetch(url, options) {
      sent = { url, method: options.method, payload: JSON.parse(options.body) };
      return new Promise(() => {});
    },
  });

  listeners.get("submit")({
    target: { closest: () => form },
    submitter,
    preventDefault: () => { prevented = true; },
  });

  assert.equal(prevented, true);
  assert.deepEqual(sent, { url: "/save", method: "POST", payload: { title: "Hello", intent: "publish" } });
});
