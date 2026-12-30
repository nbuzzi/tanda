// The parts that need no browser: differences, colors, and that both languages say the same.
import assert from "node:assert/strict";
import { test } from "node:test";
import { hunks, patched, rows } from "../src/diff.ts";
import { fakeHost } from "../src/fake-host.js";
import { colors, languageOf } from "../src/languages.ts";
import { words } from "../src/words.ts";

/** What the fake engine, which writes as Git does, says about two texts. @param {string} before @param {string} after */
async function difference(before, after) {
  const { host } = fakeHost({ files: { "a.txt": before, "p.tanda": "" }, trusted: true, programs: { "p.tanda": { writes: { "a.txt": after } } } });
  const { changes } = await host.program.plan({ tag: "1", path: "p.tanda", text: "" });
  return hunks(changes[0]?.diff ?? "");
}

test("a difference makes the new text from the old one, also with other ends of lines", async () => {
  const texts = ["", "a", "a\n", "a\nb\n", "a\r\nb\r\nc\r\n", "a\nb\nc", "x\nb\nc\n", "1\n2\n3\n4\n5\n6\n7\n8\n9\n", "1\n2\n3\n4\n5\n6\nseven\n8\n9", "-- x\n++ y\n@@ -1 +1 @@\n"];
  for (const before of texts) {
    for (const after of texts) assert.equal(patched(before, await difference(before, after)), after, JSON.stringify([before, after]));
  }
});

test("a difference is not written into a text that is another one", async () => {
  const change = await difference("a\nb\nc\n", "a\nB\nc\n");
  assert.equal(patched("a\nb\nother\n", change), null);
  assert.equal(patched("", change), null);
});

test("two sides show whole words and numbers", async () => {
  const [row] = rows((await difference('  "port": 8080,\n', '  "port": 9000,\n'))[0]);
  assert.deepEqual([row.old?.marks, row.now?.marks], [[[10, 14]], [[10, 14]]]);
});

test("colors", () => {
  const inks = (/** @type {string} */ text, /** @type {string} */ path) => colors(text, path).map(([from, to, ink]) => [text.slice(from, to), ink]);
  const tanda = inks('needs write("a")\nlet x = f"{y} b"; // c', "a.tanda");
  for (const one of [["let", "ink-key"], ["// c", "ink-quiet"]]) assert.ok(tanda.some(([text, ink]) => text === one[0] && ink === one[1]), JSON.stringify(tanda));
  const marked = inks('use "b.tanda";\n@get("/a")\ntrait Store {}\nlet use = "@x";', "a.tanda");
  for (const one of [["use", "ink-key"], ["@get", "ink-touch"], ["trait", "ink-key"]]) assert.ok(marked.some(([text, ink]) => text === one[0] && ink === one[1]), JSON.stringify(marked));
  assert.equal(marked.filter(([text, ink]) => ink === "ink-touch" || (text === "use" && ink === "ink-key")).length, 2, JSON.stringify(marked));
  assert.ok(inks('{"a": 1}', "a.json").length > 1);
  assert.equal(languageOf("a.unknown"), null);
  assert.deepEqual(colors("a", "a.unknown"), []);
});

test("English and Spanish have the same texts", () => {
  /** @param {any} a @param {any} b @param {string} at */
  const same = (a, b, at) => {
    assert.equal(typeof a, typeof b, at);
    if (typeof a === "string") assert.ok(a.trim() && b.trim(), at);
    if (typeof a === "function") assert.equal(a.length, b.length, at);
    if (a && typeof a === "object") {
      if (at !== "words.phrases") assert.deepEqual(Object.keys(a), Object.keys(b), at);
      if (at !== "words.phrases") for (const key of Object.keys(a)) same(a[key], b[key], `${at}.${key}`);
    }
  };
  same(words.en, words.es, "words");
});
