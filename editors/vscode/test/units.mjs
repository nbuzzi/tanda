// What can be tested without an editor. With TANDA=/path/of/tanda the snippets are checked by the real program too.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

const { find, flags, speed } = createRequire(import.meta.url)("../dist/program.js");
const { place, read } = createRequire(import.meta.url)("../dist/mistakes.js");
const dir = mkdtempSync(join(tmpdir(), "tanda-"));
try {
  const windows = process.platform === "win32";
  const file = join(dir, windows ? "tanda.exe" : "tanda");
  assert.notEqual(find("", dir), file);
  writeFileSync(file, "");
  chmodSync(file, 0o755);
  assert.equal(find("", ["relative", "", join(dir, "none"), dir].join(delimiter)), file);
  assert.equal(find(file, ""), file);
  // Never a program of the open folder
  for (const no of ["tanda", "./tanda", join(dir, "none"), dir]) assert.equal(find(no, dir), undefined, no);
} finally {
  rmSync(dir, { recursive: true });
}

const none = { exec: [], net: [], env: [], read: [], write: [], readOnly: false };
assert.deepEqual(flags(none), []);
assert.deepEqual(flags({ ...none, exec: ["git", "cargo"], env: ["*"], read: ["../x"], readOnly: true }), [
  "--allow-exec=git,cargo",
  "--allow-env",
  "--allow-read=../x",
  "--read-only",
]);
for (const wrong of ["", " ", "a,b", 5]) assert.throws(() => flags({ ...none, exec: [wrong] }), /not one name/);
assert.throws(() => flags({ ...none, write: [""] }), /empty folder/);

// Each option only where `tanda` takes it: it refuses the others.
const fast = { native: true, workers: 4 };
assert.deepEqual(speed("run", fast), ["--native", "--workers=4"]);
assert.deepEqual(speed("watch", fast), ["--native"]);
assert.deepEqual(speed("test", fast), ["--native"]);
assert.deepEqual(speed("plan", fast), []);
assert.deepEqual(speed("run", { native: false, workers: 0 }), []);
for (const wrong of [-1, 1.5, 65, "4"]) assert.throws(() => speed("run", { native: false, workers: wrong }), /from 1 to 64/);
if (process.env.TANDA) {
  const project = mkdtempSync(join(tmpdir(), "tanda-"));
  try {
    const file = join(project, "a.tanda");
    writeFileSync(file, 'test "one" { assert true; }\nprint(1);\n');
    const words = { run: [], plan: ["plan"], test: ["test"] };
    for (const [how, before] of Object.entries(words)) execFileSync(process.env.TANDA, [...speed(how, fast), `--root=${project}`, ...before, file], { stdio: "pipe" });
  } finally {
    rmSync(project, { recursive: true });
  }
}

assert.deepEqual(read('{"ok":true}'), []);
for (const none of ["", "tanda: no such file", "null", "{}", "[1]"]) assert.equal(read(none), undefined, none);
const [mistake] = read('{"ok":false,"errors":[{"code":"C010","line":3,"column":7,"msg":"no","fix":null,"file":"a.tanda.html"}]}');
assert.deepEqual(mistake, { code: "C010", line: 3, column: 7, msg: "no", file: "a.tanda.html", fix: undefined });
// Columns count letters, and an editor counts the halves of 😀.
assert.deepEqual(place("<i>😀 {prnt(1)}</i>", 7), [7, 11]);
assert.deepEqual(place("<Card title>", 1), [0, 5]);
assert.deepEqual(place("@iff x {", 1), [0, 4]);
assert.deepEqual(place("ab", 9), [2, 2]);

const filled = ({ body }) => [body].flat().join("\n").replace(/\$\{\d+:([^}]*)\}/g, "$1").replace(/\$\d+/g, "");
const snippets = JSON.parse(readFileSync(new URL("../snippets.json", import.meta.url), "utf8"));
for (const [name, snippet] of process.env.TANDA ? Object.entries(snippets) : []) {
  assert.equal(execFileSync(process.env.TANDA, ["check", "-e", filled(snippet)], { encoding: "utf8" }).trim(), "ok", name);
}
if (process.env.TANDA) {
  const project = mkdtempSync(join(tmpdir(), "tanda-"));
  try {
    const layout = "@view layout(title: Str, children: HtmlNode, aside: Option<HtmlNode> = None)\n<b>{title}</b>{children}{aside}";
    writeFileSync(join(project, "layout.tanda.html"), layout);
    const parts = JSON.parse(readFileSync(new URL("../views-snippets.json", import.meta.url), "utf8"));
    for (const [name, snippet] of Object.entries(parts)) {
      const text = filled(snippet);
      const head = `@use "layout.tanda.html"\n@view a(ready: Bool, items: [Str], value: Option<Str>, title: Str)\n`;
      const around = { "@view": "", "@use": "", "@section": `${head}@layout layout(title: title)\n` }[snippet.prefix] ?? head;
      const file = join(project, "a.tanda.html");
      writeFileSync(file, around + text + (snippet.prefix === "@use" ? "\n@view a()\n<p>a</p>" : ""));
      assert.equal(execFileSync(process.env.TANDA, ["check", `--root=${project}`, file], { encoding: "utf8" }).trim(), "ok", name);
    }
  } finally {
    rmSync(project, { recursive: true });
  }
}
console.log(process.env.TANDA ? "ok" : "ok, without the snippets: TANDA is not set");
