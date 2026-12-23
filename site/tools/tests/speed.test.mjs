// There are no made-up measurements here: only what has to be refused, or shown without numbers.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const tool = fileURLToPath(new URL("../speed.mjs", import.meta.url));
function convert(results) {
  const folder = mkdtempSync(join(tmpdir(), "tanda-speed-"));
  try {
    writeFileSync(join(folder, "results.json"), JSON.stringify(results));
    const data = join(folder, "speed.json");
    const { status, stderr } = spawnSync(process.execPath, [tool, join(folder, "results.json")], { encoding: "utf8", env: { ...process.env, SPEED_DATA: data } });
    return { status, stderr, data: existsSync(data) ? JSON.parse(readFileSync(data, "utf8")) : undefined };
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

test("a preliminary measurement gives no numbers to the site", () => {
  const { status, data } = convert({ format: 1, preliminary: true, date: "2026-01-01", programs: [{ name: "start" }] });
  assert.equal(status, 0);
  assert.deepEqual(data, { state: "preliminary", date: "2026-01-01" });
});

test("what does not say that it is final is preliminary", () => {
  assert.equal(convert({ format: 1, date: "2026-01-01", programs: [] }).data.state, "preliminary");
});

test("another format is refused, and nothing is written", () => {
  const { status, stderr, data } = convert({ format: 2, preliminary: false });
  assert.equal(status, 1);
  assert.match(stderr, /reads format 1, not 2/);
  assert.equal(data, undefined);
});
