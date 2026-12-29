// What tools/benchmarks.py puts into the website, and what the website says about it.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const tool = fileURLToPath(new URL("../benchmarks.py", import.meta.url));
const python = process.platform === "win32" ? "python" : "python3";

test("the website says in how many runs the language was used", async () => {
  const row = (arm, tools) => ({ task: "01-one-setting", arm, rep: 1, seconds: 1, tokens: { input: 1, cache_write: 1, cache_read: 1, output: 1 }, cost: 0.1, turns: 1, tools, tool_errors: 0, refused: 0, success: true });
  const config = { model: "m", agent: "a", system: "s", tanda: { version: "0", sha256: "0" } };
  const folder = mkdtempSync(join(tmpdir(), "tanda-bench-"));
  try {
    const results = join(folder, "r.jsonl");
    const data = join(folder, "data.json");
    writeFileSync(results, [{ config }, row("normal", { Read: 1 }), row("tanda", { Read: 1 })].map((line) => JSON.stringify(line) + "\n").join(""));
    writeFileSync(data, JSON.stringify({ plan: {}, runs: [] }));
    const { status, stderr } = spawnSync(python, [tool, "--data", data, results], { encoding: "utf8" });
    assert.equal(status, 0, stderr);
    const [run] = JSON.parse(readFileSync(data, "utf8")).runs;
    assert.deepEqual(run.used, { used: 0, runs: 1 });
    process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
    const { verdict } = await import("../../src/lib/measured.mjs");
    assert.match(verdict(run, "en")[1], /used the language in 0 of the 1 runs/);
    assert.match(verdict(run, "es")[1], /usó el lenguaje en 0 de las 1 corridas/);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});
