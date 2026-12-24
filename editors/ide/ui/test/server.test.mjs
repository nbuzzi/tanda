// The real `tanda ide-server`, as a program without Rust uses it. TANDA is its path; without it, the one of a debug build.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { connect } from "../src/wire.js";

const built = fileURLToPath(new URL(`../../../../target/debug/tanda${process.platform === "win32" ? ".exe" : ""}`, import.meta.url));
const tanda = process.env.TANDA ?? built;
const skip = existsSync(tanda) ? false : "no tanda: cargo build -p tanda-cli";

async function start() {
  const server = spawn(tanda, ["ide-server"], { stdio: ["pipe", "pipe", "inherit"] });
  const lines = createInterface({ input: server.stdout });
  const first = new Promise((resolve) => lines.once("line", resolve));
  server.stdin.write('{"id":9000000000,"method":"hello","params":{"protocols":[1]}}\n');
  const about = JSON.parse(String(await first)).result;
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
