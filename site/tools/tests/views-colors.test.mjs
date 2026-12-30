// The colors of views, on the pages and in VS Code. Needs npm ci, for Shiki.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import css from "shiki/langs/css.mjs";
import js from "shiki/langs/javascript.mjs";
import { createHighlighterCore } from "shiki/core";
import { createJavaScriptRegexEngine } from "shiki/engine/javascript";
import { blocks } from "../../src/lib/programs.mjs";
import { light } from "../../src/styles/code-themes.mjs";

const site = fileURLToPath(new URL("../../", import.meta.url));
const read = (name) => JSON.parse(readFileSync(join(site, `grammar/${name}.tmLanguage.json`), "utf8"));
const shiki = await createHighlighterCore({ langs: [css, js, read("tanda"), read("tanda-html")], themes: [structuredClone(light)], engine: createJavaScriptRegexEngine() });

// No time limit: a line that ran out of it, as the first one does while the expressions are compiled, has its parts cut off.
/** [text, names] of each part. */
const parts = (text) =>
  shiki.codeToTokensBase(text, { lang: "tanda-html", theme: "tanda-light", includeExplanation: true, tokenizeTimeLimit: 0 }).flatMap((line) =>
    line.flatMap((token) => token.explanation.map(({ content, scopes }) => [content.trim(), scopes.map((s) => s.scopeName).join(" ")])),
  );

/** Is a part with this text called so? */
const is = (text, part, name) => {
  const found = parts(text).filter(([content]) => content === part);
  assert.ok(found.length && found.every(([, names]) => names.includes(name)), `${part} in ${text}: ${JSON.stringify(found)}`);
};
/** What stands behind a piece is markup again. */
const ends = (text) => assert.deepEqual(parts(`${text}<hr>`).at(-2), ["hr", "text.html.tanda entity.name.tag.html"], text);

test("each part of a view has its name", () => {
  is("@view page(a: [Str] = [\"x\"])", "page", "entity.name.function");
  is("@view page(a: Str)", "Str", "support.type");
  is("@use \"a.tanda.html\"", "\"a.tanda.html\"", "string");
  is("@* <b> {x} *@", "<b> {x}", "comment");
  is("<Card title=\"a {b}\">", "Card", "entity.name.type");
  is("<Card title=\"a {b}\">", "b", "meta.interpolation");
  is("<input value={value}>", "input", "entity.name.tag");
  is("@if let Some(x) = y {", "let", "storage");
  is("} @else if a > 2 {", "2", "constant.numeric");
  is("@cache \"menu\", 60 {", "60", "constant.numeric");
  is("{price:.2}", ":.2", "constant.other.format");
  is("@match a {\n  Some(x) => { <b>hi</b> }\n}", "Some", "entity.name.type");
  is("<style>p { color: red }</style>", "color", "support.type.property-name.css");
  is("<script>const a = 1;</script>", "const", "storage.type.js");
  is("<script type=\"application/json\">@{names}</script>", "names", "meta.interpolation");
});

test("and ends where it should", () => {
  for (const text of [
    "{f({a: 1})}", "{if a { \"}\" } else { \"{\" }}", "{\"{\"}", "<p title=\"{a[\"b\"]}\">", "<a href='x>y'>", "@let a = |x| { x + 1 };", "@if f((1)) { a }",
    "@later { a } @else { b }", "@for (a, b) in c.d() { }", "@view a(b: Fn(Int) -> Str)\n", "@layout l(title: f\"a {b}\")\n", "ana@example.com ", "a @@if ",
    "<script>const a = { b: 1 }; if (a < 2) { }\n</script>", "<style>@media print { p { a: b } }</style>", "<!-- <b> {x -->", "<!doctype html>", "&amp; a & b ",
    "@page(\"/a\", \"A\")\n", "<br/>", "<input disabled={a > b}>", "a => b ",
  ]) ends(text);
});

test("every view of the pages has colors to its end", () => {
  const docs = join(site, "src/content/docs");
  let count = 0;
  for (const file of readdirSync(docs, { recursive: true }).filter((name) => /\.mdx?$/.test(name))) {
    for (const { lang, meta, text, line } of blocks(readFileSync(join(docs, file), "utf8"))) {
      if (lang !== "html" || !/title="[^"]*\.tanda\.html"/.test(meta)) continue;
      const last = parts(`${text}\n<hr>`).at(-2);
      assert.deepEqual(last, ["hr", "text.html.tanda entity.name.tag.html"], `${file}:${line}`);
      count++;
    }
  }
  assert.ok(count >= 20, count);
});
