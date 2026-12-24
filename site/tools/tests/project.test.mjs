import assert from "node:assert/strict";
import { test } from "node:test";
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

test("names of files are as in crates/web", () => {
  assert.deepEqual(["a//b/./c", "a/../b", "../a", "/a", " ", "a\\b", ".."].map(plain), ["a/b/c", "b", undefined, undefined, undefined, undefined, undefined]);
  assert.deepEqual(["x", "a", "a/b", "d", "", "program.tanda"].map((name) => wrongName(name, ["a", "d/e"])), [undefined, "taken", "folder", "folder", "bad", "taken"]);
});
