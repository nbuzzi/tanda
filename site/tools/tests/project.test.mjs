import assert from "node:assert/strict";
import { test } from "node:test";
import { clip } from "../../src/playground/clip.mjs";
import { pack, plain, readProject, unpack, wrongName } from "../../src/playground/project.mjs";

test("a project comes back from an address as it was", async () => {
  const project = { source: "print(\"ñ 😀\")\n", files: [{ path: "a/b.csv", text: "x\r\ny" }, { path: "c.png", base64: "AP8=" }], args: "a\nb", stdin: "1" };
  const text = await pack(project);
  assert.match(text, /^[\w-]+$/);
  assert.deepEqual(await unpack(text), project);
});

test("an address that is broken, too large or something else is refused", async () => {
  const good = await pack({ source: "1", files: [] });
  const large = await pack({ source: "x".repeat(8 << 20), files: [] }).catch(() => "");
  for (const text of ["", "x", "%%%", good.slice(0, -3), large, await pack({ files: [] }), await pack([1]), await pack({ source: "", files: [{ path: "../a", text: "" }] })]) {
    assert.equal(await unpack(text), undefined);
  }
  assert.equal(readProject(null), undefined);
});

test("names of files are as in crates/playground", () => {
  assert.deepEqual(["a//b/./c", "a/../b", "../a", "/a", " ", "a\\b", ".."].map(plain), ["a/b/c", "b", undefined, undefined, undefined, undefined, undefined]);
  assert.deepEqual(["x", "a", "a/b", "d", "", "program.tanda"].map((name) => wrongName(name, ["a", "d/e"])), [undefined, "taken", "folder", "folder", "bad", "taken"]);
});

test("a project with very many files is read at once, and one with a wrong name is still refused", () => {
  const files = Array.from({ length: 100_000 }, (_, i) => ({ path: `x/${i}.txt`, text: "a" }));
  const start = performance.now();
  assert.equal(readProject({ source: "", files }).files.length, 100_000);
  assert.ok(performance.now() - start < 3000);
  for (const [a, b] of [["a", "a"], ["a", "a/b"], ["a/b", "a"]]) {
    assert.equal(readProject({ source: "", files: [{ path: a, text: "" }, { path: b, text: "" }] }), undefined, `${a} and ${b}`);
  }
});

test("a text that is too long to show is cut, and says how much is missing", () => {
  assert.deepEqual(clip("a\nb"), { shown: "a\nb", left: 0 });
  const line = clip("x".repeat(3_000_000));
  assert.ok(line.shown.length < 5000);
  assert.ok(line.left > 2_900_000);
  const lines = clip("abc\n".repeat(1_000_000), 1000);
  assert.ok(lines.shown.length <= 1100);
  assert.ok(lines.left > 0);
});
