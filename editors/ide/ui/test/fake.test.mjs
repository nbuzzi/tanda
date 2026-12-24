// The fake host keeps the rules, or a screen that passes with it would fail with the real one.
import assert from "node:assert/strict";
import { test } from "node:test";
import protocol from "../../../../crates/ide/protocol.json" with { type: "json" };
import { fakeHost } from "../src/fake-host.js";

/** @param {string} code */
const code = (code) => (/** @type {any} */ error) => error.code === code;
/** @type {import("../src/host").Permission} */
const git = { kind: "exec", names: ["git"], reach: "all", words: { en: "Start git.", es: "Iniciar git." } };
const files = { "clean.tanda": "1", "data/orders.json": "[1]\n", "data/a.csv": "id\n1\n2\n3\n4\n5\n", "logo.png": new Uint8Array(3), ".env": "KEY=1" };

test("nothing that needs trust works without it, and a token works once", async () => {
  const { host } = fakeHost({ files });
  for (const [name, { trust }] of Object.entries(protocol.methods)) {
    const [group, call] = name.split(".");
    if (trust) await assert.rejects(/** @type {any} */ (host)[group][call]({}), code("E_TRUST"), name);
  }
  const { token } = await host.trust.ask({});
  await assert.rejects(host.trust.answer({ token: "x", trust: true }), code("E_TOKEN"));
  assert.equal((await host.trust.answer({ token, trust: true })).folder.trusted, true);
  await assert.rejects(host.trust.answer({ token, trust: true }), code("E_TOKEN"));
});

test("a run asks, changes files, and is taken back", async () => {
  const script = { needs: [git], printed: ["hello"], value: "3", writes: { "data/orders.json": "[2]\n", "new.txt": "x\n", "data/a.csv": null } };
  const { host, control } = fakeHost({ files, trusted: true, programs: { "clean.tanda": script } });
  const program = { tag: "r1", path: "clean.tanda", text: "1" };
  let asked = 0;
  /** @type {"no" | "once" | "folder"} */
  let answer = "no";
  host.on("permissions.asked", ({ token, tag, permissions }) => {
    asked++;
    assert.deepEqual([tag, permissions], ["r1", [git]]);
    host.permissions.answer({ token, answer });
  });
  await assert.rejects(host.program.run(program), code("E_DENIED"));
  answer = "once";
  const plan = await host.program.plan(program);
  assert.deepEqual(plan.changes.map((c) => [c.kind, c.added, c.removed]), [["edit", 1, 1], ["create", 1, 0], ["delete", 0, 6]]);
  assert.equal(plan.changes[0].diff, "--- a/data/orders.json\n+++ b/data/orders.json\n@@ -1,1 +1,1 @@\n-[1]\n+[2]\n");
  assert.equal(control.text("data/orders.json"), "[1]\n");
  answer = "folder";
  assert.equal((await host.program.run(program)).printed, "hello\n");
  assert.equal(control.text("data/orders.json"), "[2]\n");
  assert.equal((await host.program.undo({})).changes.length, 3);
  assert.deepEqual([control.text("data/orders.json"), control.text("new.txt"), control.text("data/a.csv")], ["[1]\n", undefined, files["data/a.csv"]]);
  await assert.rejects(host.program.undo({}), code("E_NOT_FOUND"));
  await host.program.run(program);
  assert.equal(asked, 3);
  control.change("new.txt", "mine");
  await assert.rejects(host.program.undo({}), code("E_CHANGED"));
  await host.permissions.forget({});
  assert.deepEqual((await host.permissions.list({})).permissions, []);
});

test("a run can be stopped, also while it asks", async () => {
  const programs = { "clean.tanda": { milliseconds: 60_000, writes: { a: "1" } }, "ask.tanda": { needs: [git] } };
  const { host, control } = fakeHost({ files, trusted: true, programs });
  const stop = new AbortController();
  const run = host.program.run({ tag: "a", path: "clean.tanda", text: "" }, { signal: stop.signal });
  await assert.rejects(host.program.run({ tag: "b", path: "clean.tanda", text: "" }), code("E_BUSY"));
  assert.equal(control.running(), 1);
  stop.abort();
  await assert.rejects(run, code("E_CANCELLED"));
  assert.deepEqual([control.text("a"), control.running()], [undefined, 0]);

  const closed = new Promise((resolve) => host.on("permissions.closed", resolve));
  const other = new AbortController();
  host.on("permissions.asked", () => other.abort());
  await assert.rejects(host.program.run({ tag: "c", path: "ask.tanda", text: "" }, { signal: other.signal }), code("E_CANCELLED"));
  assert.deepEqual(await closed, { tag: "c" });
});

test("files: versions, links, names, removing and bringing back", async () => {
  const { host, control } = fakeHost({ files, links: { away: null, near: "data", gone: "nowhere" } });
  const { entries } = await host.files.list({ path: "" });
  assert.deepEqual(entries.map((e) => [e.name, e.kind, e.to]), [
    ["data", "folder", undefined], [".env", "file", undefined], ["away", "link", "outside"], ["clean.tanda", "file", undefined],
    ["gone", "link", "nothing"], ["logo.png", "file", undefined], ["near", "link", "folder"],
  ]);
  const file = await host.files.read({ path: "near/orders.json" });
  control.change("data/orders.json", "[9]");
  await assert.rejects(host.files.write({ ...file, text: "x" }), code("E_CHANGED"));
  await assert.rejects(host.files.write({ path: "clean.tanda", text: "x", version: null }), code("E_EXISTS"));
  for (const path of ["../x", "/x", "a//b", "a/./b"]) await assert.rejects(host.files.read({ path }), code("E_PATH"));
  await assert.rejects(host.files.read({ path: "away/key" }), code("E_OUTSIDE"));
  await assert.rejects(host.files.read({ path: "logo.png" }), code("E_NOT_TEXT"));
  const { restore } = await host.files.remove({ path: "data" });
  await assert.rejects(host.files.list({ path: "data" }), code("E_NOT_FOUND"));
  assert.deepEqual(await host.files.restore({ restore: String(restore) }), { path: "data" });
  await host.files.rename({ from: "data", to: "old/data" });
  assert.equal(control.text("old/data/orders.json"), "[9]");
});

test("search, terminal, settings, and an engine that ends", async () => {
  const { host, control } = fakeHost({ files, trusted: true, missing: ["program.undo"] });
  /** @type {any[]} */
  const found = [];
  host.on("search.found", (event) => found.push(...event.found));
  assert.deepEqual(await host.search.run({ tag: "s", text: "1", include: ["data/**"] }), { files: 2, hits: 2, more: false });
  assert.deepEqual(found[1], { path: "data/orders.json", line: 1, text: "[1]", marks: [[1, 2]] });
  await assert.rejects(host.search.run({ tag: "s", text: "(", regex: true }), (/** @type {any} */ e) => e.data.reason === "pattern");
  const { terminal } = await host.terminal.open({ columns: 80, rows: 24 });
  const end = new Promise((resolve) => host.on("terminal.ended", resolve));
  await host.terminal.write({ terminal, text: "exit\r" });
  assert.deepEqual(await end, { terminal, code: 0 });
  await assert.rejects(host.settings.set({ settings: { shell: "/tmp/evil" } }), code("E_INPUT"));
  assert.equal(host.about.methods.includes("program.undo"), false);
  await assert.rejects(host.program.undo({}), code("E_NOT_BUILT"));
  control.end();
  await host.ended;
  await assert.rejects(host.settings.get({}), code("E_ENDED"));
});

test("the settings of an agent are shown, and then written once", async () => {
  const { host, control } = fakeHost({ trusted: true });
  assert.equal((await host.agents.list({})).agents[0].ready, false);
  const old = await host.agents.show({ agent: "claude" });
  assert.match(old.diff, /\+.*--ide/);
  control.change(".mcp.json", "{}");
  await assert.rejects(host.agents.write({ token: old.token }), code("E_CHANGED"));
  const { token } = await host.agents.show({ agent: "claude" });
  await host.agents.write({ token });
  await assert.rejects(host.agents.write({ token }), code("E_TOKEN"));
  assert.deepEqual(await host.agents.list({}), { agents: [{ id: "claude", name: "Claude Code", path: ".mcp.json", ready: true }], sharing: true });
  await host.agents.look({ path: "a.tanda", line: 1, column: 1 });
});
