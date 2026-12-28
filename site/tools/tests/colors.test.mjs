// The editor of the playground colors every program as the pages do. Needs npm ci, for Shiki.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { createHighlighterCore } from "shiki/core";
import { createJavaScriptRegexEngine } from "shiki/engine/javascript";
import { blocks } from "../../src/lib/programs.mjs";
import { START, colors } from "../../src/playground/colors.mjs";
import { light } from "../../src/styles/code-themes.mjs";

const site = fileURLToPath(new URL("../../", import.meta.url));
const grammar = JSON.parse(readFileSync(join(site, "grammar/tanda.tmLanguage.json"), "utf8"));
const shiki = await createHighlighterCore({ langs: [grammar], themes: [structuredClone(light)], engine: createJavaScriptRegexEngine() });

/** The color of each letter that is not a space. */
const letters = (line, parts) => {
  let from = 0;
  return parts.flatMap(([end, color]) => [...line.slice(from, (from = end))].map((letter) => (/\s/.test(letter) ? "" : `${letter} ${color}`)));
};

function same(text, name) {
  const lines = shiki.codeToTokensBase(text, { lang: "tanda", theme: "tanda-light" });
  let open = START;
  text.split("\n").forEach((line, i) => {
    const mine = colors(line, open);
    open = mine.open;
    let end = 0;
    const theirs = letters(line, lines[i].map((token) => [(end += token.content.length), token.color.toLowerCase()]));
    const ink = (n) => (n < 0 ? light.colors["editor.foreground"] : light.tokenColors[n].settings.foreground).toLowerCase();
    assert.deepEqual(letters(line, mine.parts.map(([end, n]) => [end, ink(n)])), theirs, `${name} line ${i + 1}: ${line}`);
  });
}

test("every program of the pages has the same colors as with Shiki", () => {
  const docs = join(site, "src/content/docs");
  let count = 0;
  for (const file of readdirSync(docs, { recursive: true }).filter((name) => /\.mdx?$/.test(name))) {
    for (const { lang, text, line } of blocks(readFileSync(join(docs, file), "utf8"))) {
      if (lang !== "tanda") continue;
      same(text, `${file}:${line}`);
      count++;
    }
  }
  assert.ok(count > 400, count);
});

test("so has text that is broken or strange", () => {
  const all = ['let a = "open', "/* one /* two */ still\nmore */ let b = 1", 'f"{a:.2} {{x}} {b["k"]}', 'r#"a "quoted" b"# + r"x"', "needs write(\"a\", // no\nlet x = 'a", 'f"""\n  {a}\n  """ + """\nx {y}\n"""', "# note\n#\"x", "}}}])", ""];
  for (const text of all) same(text, JSON.stringify(text));
});

test("a long line costs no time", () => {
  const start = performance.now();
  for (const text of ["\"".repeat(5000), "f\"{".repeat(1600), "a".repeat(1_000_000), "/*".repeat(2500)]) colors(text, START);
  assert.ok(performance.now() - start < 2000);
});
