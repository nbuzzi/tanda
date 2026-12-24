// What can be tested without an editor. With TANDA=/path/of/tanda the programs that the extension brings are checked by the real one too.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

const load = createRequire(import.meta.url);
const { find, flags, examine, answer } = load("../dist/program.js");
const { first } = load("../dist/first.js");
const text = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const json = (path) => JSON.parse(text(path));
const windows = process.platform === "win32";
const tanda = process.env.TANDA;

const dir = mkdtempSync(join(tmpdir(), "tanda ñ "));
try {
  const file = join(dir, windows ? "tanda.exe" : "tanda");
  assert.notEqual(find("", dir), file);
  writeFileSync(file, "");
  chmodSync(file, 0o755);
  assert.equal(find("", ["relative", "", join(dir, "none"), dir].join(delimiter)), file);
  assert.equal(find("", `"${dir}"`), file);
  assert.equal(find(file, ""), file);
  assert.equal(find(`"${file}"`, ""), file);
  // Never a program of the open folder
  for (const no of ["tanda", "./tanda", join(dir, "none"), dir]) assert.equal(find(no, dir), undefined, no);

  // An empty file and another program are not Tanda.
  assert.equal((await examine(file)).is, "broken");
  const node = await examine(process.execPath);
  assert.ok(node.is === "broken" && node.why === process.version, JSON.stringify(node));
  if (!windows) {
    writeFileSync(file, '#!/bin/sh\n[ "$1" = --version ] && echo tanda 0.1.9 || echo "tanda FILE   run a program"\n');
    assert.deepEqual(await examine(file), { is: "old", version: "0.1.9" });
  }

  if (tanda) {
    const state = await examine(tanda);
    assert.ok(state.is === "good" && /^\d+\.\d+\.\d+/.test(state.version), JSON.stringify(state));
    const run = (...args) => spawnSync(tanda, args, { encoding: "utf8", cwd: dir });
    const good = (name, code) => assert.equal(run("check", "-e", code).stdout.trim(), "ok", `${name}: ${run("check", "-e", code).stderr}`);
    for (const [name, { body }] of Object.entries(json("snippets.json"))) {
      const names = {};
      const filled = [body].flat().join("\n").replace(/\$\{(\d+):((?:[^{}]|\{[^{}]*\})*)\}/g, (_, n, value) => (names[n] = value));
      good(name, filled.replace(/\$(\d+)/g, (_, n) => names[n] ?? ""));
    }
    for (const name of readdirSync(new URL("../walkthrough", import.meta.url))) {
      for (const [, code] of text(`walkthrough/${name}`).matchAll(/```tanda\n([^]*?)```/g)) good(name, code);
    }

    // The first program can do all that its comments and the first steps say.
    const project = join(dir, "my project");
    mkdirSync(project);
    for (const spanish of [false, true]) {
      const program = join(project, "first.tanda");
      writeFileSync(program, first(spanish));
      const root = `--root=${project}`;
      assert.equal(run("fmt", "--check", program).status, 0);
      assert.match(run(root, "test", program).stdout, /^1 passed, 0 failed/);
      assert.equal(run(root, "plan", program).status, 0);
      assert.ok(!existsSync(join(project, "totals.json")));
      assert.equal(run(root, program).status, 0);
      assert.deepEqual(json2(join(project, "totals.json")), [{ city: "Rosario", total: 165 }, { city: "Montevideo", total: 80 }]);
      assert.equal(run(root, "undo").status, 0);
      assert.ok(!existsSync(join(project, "totals.json")));
    }

    // The errors as the problem matchers read them
    const [refused, failed] = json("package.json").contributes.problemMatchers.map((m) => new RegExp(m.pattern.regexp));
    const wrong = join(project, "wrong.tanda");
    writeFileSync(wrong, 'let a = 1;\nnope\n');
    const one = refused.exec(run("--file-names", wrong).stderr.split(/\r?\n/)[0]);
    assert.deepEqual(one?.slice(1, 5), [wrong, "2", "1", "C010"]);
    writeFileSync(wrong, 'test "a" { assert 1 == 2 }\n[1][5]\n');
    const line = run("--file-names", wrong).stderr.split(/\r?\n/)[0];
    assert.deepEqual(failed.exec(line)?.slice(1, 5), [wrong, "2", "1", "R002"]);
    assert.equal(refused.exec(line), null);
    assert.equal(run("--file-names", "test", wrong).stdout.split(/\r?\n/).filter((l) => failed.test(l)).length, 1);

    const tests = answer(run("--json", "test", wrong).stdout).tests;
    assert.deepEqual([tests[0].name, tests[0].ok, tests[0].error.code, tests[0].error.line], ["a", false, "R005", 1]);
    assert.equal(answer(run("--json", "test", "-e", "nope").stdout).errors[0].code, "C010");
  }
} finally {
  rmSync(dir, { recursive: true });
}
function json2(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}
for (const no of ["", "x", "{}", "[]"]) assert.equal(answer(no), undefined);

const none = { exec: [], net: [], env: [], read: [], write: [], readOnly: false };
assert.deepEqual(flags(none), []);
assert.deepEqual(flags({ ...none, exec: ["git", "node"], env: ["*"], read: ["../x"], readOnly: true }), [
  "--allow-exec=git,node",
  "--allow-env",
  "--allow-read=../x",
  "--read-only",
]);
for (const wrong of ["", " ", "a,b", 5]) assert.throws(() => flags({ ...none, exec: [wrong] }), /tanda\.permissions\.exec/);
assert.throws(() => flags({ ...none, write: [""] }), /tanda\.permissions\.write/);

// Both languages have every text, and no text is left over.
const [english, spanish] = [json("package.nls.json"), json("package.nls.es.json")];
const used = [...new Set([...text("package.json").matchAll(/"%([\w.]+)%"/g)].map((m) => m[1]))].sort();
assert.deepEqual(Object.keys(english).sort(), used);
assert.deepEqual(Object.keys(spanish).sort(), used);
const links = (s) => [...s.matchAll(/\]\((command:[^)]*)\)|`(#?[\w.*]+#?)`/g)].map((m) => m[1] ?? m[2]);
for (const key of used) assert.deepEqual(links(spanish[key]), links(english[key]), key);
const code = readdirSync(new URL("../src", import.meta.url)).map((f) => text(`src/${f}`)).join("\n");
const said = [...new Set([...code.matchAll(/\bt\(\s*"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]))].sort();
const bundle = json("l10n/bundle.l10n.es.json");
assert.deepEqual(Object.keys(bundle).sort(), said);
for (const [a, b] of Object.entries(bundle)) assert.deepEqual(b.match(/\{\d\}/g)?.sort(), a.match(/\{\d\}/g)?.sort(), a);
const bodies = (path) => Object.values(json(path)).map((s) => [s.prefix, s.body]);
assert.deepEqual(bodies("snippets.es.json"), bodies("snippets.json"));
for (const { media } of json("package.json").contributes.walkthroughs[0].steps) {
  for (const path of [media.markdown, media.markdown.replace(".md", ".nls.es.md")]) assert.ok(text(path).length > 50, path);
}
console.log(tanda ? "ok" : "ok, without the programs: TANDA is not set");
