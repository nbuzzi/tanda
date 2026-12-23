// What can be tested without an editor. With TANDA=/path/of/tanda the snippets are checked by the real program too.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";

const { find, flags } = createRequire(import.meta.url)("../dist/program.js");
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

const snippets = JSON.parse(readFileSync(new URL("../snippets.json", import.meta.url), "utf8"));
for (const [name, { body }] of process.env.TANDA ? Object.entries(snippets) : []) {
  const text = [body].flat().join("\n").replace(/\$\{\d+:([^}]*)\}/g, "$1").replace(/\$\d+/g, "");
  assert.equal(execFileSync(process.env.TANDA, ["check", "-e", text], { encoding: "utf8" }).trim(), "ok", name);
}
console.log(process.env.TANDA ? "ok" : "ok, without the snippets: TANDA is not set");
