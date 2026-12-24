// The real `tanda ide-server`, as a program without Rust uses it. TANDA is its path; without it, the one of a debug build.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { connect } from "../src/wire.js";

const built = fileURLToPath(new URL(`../../../../target/debug/tanda${process.platform === "win32" ? ".exe" : ""}`, import.meta.url));
const tanda = process.env.TANDA ?? built;
const skip = existsSync(tanda) ? false : "no tanda: cargo build -p tanda-cli";

/** @param {string} [home] where it keeps its settings @param {string} [folder] */
async function start(home, folder) {
  const env = home ? { ...process.env, APPDATA: home, XDG_CONFIG_HOME: home, HOME: home } : process.env;
  const server = spawn(tanda, ["ide-server"], { stdio: ["pipe", "pipe", "inherit"], env });
  const lines = createInterface({ input: server.stdout });
  const first = new Promise((resolve) => lines.once("line", resolve));
  server.stdin.write('{"id":9000000000,"method":"hello","params":{"protocols":[1]}}\n');
  const about = JSON.parse(String(await first)).result;
  // As the window does it: the page cannot name a folder.
  if (folder) {
    const opened = new Promise((resolve) => lines.on("line", (line) => JSON.parse(line).id === 9000000001 && resolve(lines.removeAllListeners("line"))));
    server.stdin.write(`${JSON.stringify({ id: 9000000001, method: "folder.open", params: { path: folder } })}\n`);
    await opened;
  }
  const host = connect({
    about,
    send: (line) => void server.stdin.write(line + "\n"),
    receive: (line, ended) => void lines.on("line", line).once("close", ended),
    choose: async () => null,
  });
  return { server, host };
}

test("the host works over the wire", { skip }, async () => {
  const { server, host } = await start();
  assert.ok(host.about.methods.includes("texts.get"));
  assert.equal((await host.texts.get({ language: "es" })).texts["error.E_CANCELLED"], "Detenido.");
  // Each answer finds its own call.
  const all = await Promise.all(Array.from({ length: 50 }, (_, i) => host.texts.get({ language: i % 2 ? "en" : "es" })));
  assert.ok(all.every((answer, i) => answer.language === (i % 2 ? "en" : "es")));
  await assert.rejects(host.texts.get({ language: /** @type {any} */ ("fr") }), (/** @type {any} */ e) => e.name === "HostError" && e.code === "E_INPUT");
  await assert.rejects(host.texts.get({ language: "en" }, { signal: AbortSignal.abort() }), (/** @type {any} */ e) => e.code === "E_CANCELLED");
  const code = new Promise((resolve) => server.once("exit", resolve));
  server.stdin.end();
  await host.ended;
  assert.equal(await code, 0);
  await assert.rejects(host.texts.get({ language: "en" }), (/** @type {any} */ e) => e.code === "E_ENDED");
});

test("the server ends when its parent is killed", { skip }, async () => {
  const program = `
    const server = require("node:child_process").spawn(process.argv[1], ["ide-server"], { stdio: ["pipe", "pipe", "inherit"] });
    server.stdout.once("data", () => console.log(server.pid));
    server.stdin.write('{"id":1,"method":"hello","params":{"protocols":[1]}}\\n');
    setInterval(() => {}, 1000);`;
  const parent = spawn(process.execPath, ["-e", program, tanda], { stdio: ["ignore", "pipe", "inherit"] });
  const pid = Number(await new Promise((resolve) => createInterface({ input: parent.stdout }).once("line", resolve)));
  const alive = () => {
    try {
      return process.kill(pid, 0);
    } catch {
      return false;
    }
  };
  assert.ok(alive());
  parent.kill("SIGKILL");
  const until = Date.now() + 10_000;
  while (alive() && Date.now() < until) await new Promise((resolve) => setTimeout(resolve, 50));
  assert.equal(alive(), false);
});

test("a program is asked about, planned, run and taken back", { skip }, async () => {
  const [home, folder] = [mkdtempSync(join(tmpdir(), "tanda-home-")), mkdtempSync(join(tmpdir(), "tanda-shop-"))];
  writeFileSync(join(folder, "prices.json"), '{"tea":3}\n');
  const { server, host } = await start(home, folder);
  try {
    assert.equal((await host.folder.current({})).folder?.trusted, false);
    const { token } = await host.trust.ask({});
    await host.trust.answer({ token, trust: true });
    host.on("permissions.asked", (question) => void host.permissions.answer({ token: question.token, answer: "folder" }));
    const program = { tag: "r1", path: "raise.tanda", text: 'needs write\nlet mut p = read("prices.json").json();\np.tea = 4;\nwrite("prices.json", p.to_json() + "\\n");' };
    const plan = await host.program.plan(program);
    assert.equal(plan.ok, true);
    assert.match(plan.changes[0].diff ?? "", /\+\{"tea":4\}/);
    assert.equal(readFileSync(join(folder, "prices.json"), "utf8"), '{"tea":3}\n');
    await host.program.run(program);
    assert.equal(readFileSync(join(folder, "prices.json"), "utf8"), '{"tea":4}\n');
    await host.program.undo({});
    assert.equal((await host.files.read({ path: "prices.json" })).text, '{"tea":3}\n');
    await assert.rejects(host.files.read({ path: "../prices.json" }), (/** @type {any} */ e) => e.code === "E_PATH");
  } finally {
    const code = new Promise((resolve) => server.once("exit", resolve));
    server.stdin.end();
    await code;
    for (const path of [home, folder]) rmSync(path, { recursive: true, force: true });
  }
});
