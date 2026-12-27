// The examples of the first screen do what they promise, with the real `tanda`: each one plans, passes its tests, runs, and changes files.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { examples } from "../src/examples.ts";

const built = fileURLToPath(new URL(`../../../../target/debug/tanda${process.platform === "win32" ? ".exe" : ""}`, import.meta.url));
const tanda = process.env.TANDA ?? built;
const skip = existsSync(tanda) ? false : "there is no tanda: cargo build -p tanda-cli, or TANDA=path";

for (const [language, all] of Object.entries(examples)) {
  for (const { id, files } of all) {
    test(`example ${id} in ${language}`, { skip }, () => {
      const folder = mkdtempSync(join(tmpdir(), "tanda-example-"));
      try {
        for (const [path, text] of files) {
          mkdirSync(dirname(join(folder, path)), { recursive: true });
          writeFileSync(join(folder, path), text);
        }
        const run = (/** @type {string[]} */ ...args) => execFileSync(tanda, args, { cwd: folder, encoding: "utf8" });
        const program = files[0][0];
        const plan = run("plan", program);
        assert.match(plan, /^[-+]/m);
        assert.equal(readFileSync(join(folder, files[1][0]), "utf8"), files[1][1], "a plan writes nothing");
        run("test", program);
        run(program);
        assert.notEqual(readFileSync(join(folder, files[1][0]), "utf8"), files[1][1]);
        if (process.env.SHOW) console.log(plan);
      } finally {
        rmSync(folder, { recursive: true, force: true });
      }
    });
  }
}
