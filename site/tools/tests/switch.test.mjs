// The switch in src/brand.mjs: what visitors get before and after the day on which there is something to download.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { source } from "../../src/lib/source.mjs";
import { settle } from "../../src/lib/switch.mjs";

test("parts of a page are there or not", () => {
  const page = 'a\n<When open>\nnow\n</When>\n<When closed>\nsoon\n</When>\nb <When open>x</When><When closed>y</When> <Repo path="tree/main/bench">`bench`</Repo>\n```\n<When open>\n```';
  assert.equal(settle(page, true), "a\nnow\nb x [`bench`](https://github.com/nbuzzi/tanda/tree/main/bench)\n```\n<When open>\n```");
  assert.equal(settle(page, false), "a\nsoon\nb y `bench`\n```\n<When open>\n```");
  assert.throws(() => settle("<When open>\nx", true), /has no end/);
});

test("a page shows a part of a file as it stands there", () => {
  const files = { "a.tanda": '// no\n@page("/")\n@guard("in")\nfn home() -> Int {\n  if a {\n  }\n}\n\nfn missing() -> Int { 1 }\nstruct A {}\n', "b.tanda.html": "@view one(a: Str)\n<p>\n\n</p>\n\n@* two *@\n@view two()\nx\n" };
  const read = (name) => files[name];
  assert.equal(source("a.tanda", "home, missing", read), '```tanda fragment title="a.tanda"\n@page("/")\n@guard("in")\nfn home() -> Int {\n  if a {\n  }\n}\n\nfn missing() -> Int { 1 }\n```');
  assert.equal(source("b.tanda.html", "one", read), '```html title="b.tanda.html"\n@view one(a: Str)\n<p>\n\n</p>\n```');
  assert.throws(() => source("a.tanda", "gone", read), /there is no gone/);
  assert.match(settle('<Source file="examples/tickets/app.tanda" part="home" />', true), /^```tanda fragment title="app.tanda"\n@page/);
});

test("parts of a page depend on what works", () => {
  const page = '<p>x</p>\n<When before="a">\nsoon\n</When>\n<When after="a">\nnow\n</When>\nb<When before="b">, not yet</When><When after="b">, today</When>';
  assert.equal(settle(page, false, (id) => (id === "a" ? "works" : "testing")), "<p>x</p>\nnow\nb, not yet");
  assert.equal(settle(page, false, (id) => (id === "a" ? "planned" : "works")), "<p>x</p>\nsoon\nb, today");
  assert.throws(() => settle('<When before="nothing">x</When>'), /nothing/);
});

const docs = fileURLToPath(new URL("../../src/content/docs", import.meta.url));
test("before that day no page sends a visitor to the repository", () => {
  for (const file of readdirSync(docs, { recursive: true }).filter((name) => /\.mdx?$/.test(name))) {
    assert.doesNotMatch(settle(readFileSync(join(docs, file), "utf8"), false), /github\.com\/nbuzzi|git clone|cargo (install|build)/, file);
  }
});

test("a page takes the state of a part from src/data/features.json, and does not say it itself", () => {
  for (const file of readdirSync(docs, { recursive: true }).filter((name) => /\.mdx?$/.test(name) && !/(status|roadmap|index)\.mdx$/.test(name))) {
    assert.doesNotMatch(readFileSync(join(docs, file), "utf8"), /<State state=|being tested|en prueba/, file);
  }
});
