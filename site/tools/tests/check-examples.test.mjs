// npm test
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const run = (...args) =>
  spawnSync(process.execPath, [`${here}../check-examples.mjs`, `${here}fake-tanda.mjs`, ...args], { encoding: "utf8", env: { ...process.env, DOCS: `${here}docs`, FIXTURES: `${here}none` } });

test("a right page has no failures", () => {
  const { status, stdout } = run("--only", "good");
  assert.equal(stdout, "3 run, 2 refused as they should, 0 tested, 1 only checked, 1 fragments not run, 5 outputs compared, 0 not: 0 failures\n");
  assert.equal(status, 0);
});

test("programs ask the server of their page, and those of a branch only run with it", () => {
  const { status, stdout } = run("--only", "outside");
  assert.equal(stdout, "2 run, 1 refused as they should, 0 tested, 1 only checked, 0 fragments not run, 3 outputs compared, 1 not, 1 need another branch: 0 failures\n");
  assert.equal(status, 0);
  assert.equal(run("--only", "outside", "--branch", "sockets").stdout, "1 run, 0 refused as they should, 0 tested, 0 only checked, 0 fragments not run, 1 outputs compared, 3 not: 0 failures\n");
});

test("each mistake is found, with its file and line", () => {
  const { status, stdout } = run("--only", "bad");
  assert.equal(status, 1);
  assert.deepEqual([...stdout.matchAll(/^es\/bad\.mdx:(\d+)/gm)].map(([, line]) => Number(line)), [1, 5, 13, 17]);
  assert.match(stdout, /expected:\n\s+other\n\s+got:\n\s+hello/);
});

test("a program that is a server gets the requests of its page", () => {
  const { status, stdout } = run("--only", "served");
  assert.deepEqual([...stdout.matchAll(/^served\.mdx:(\d+)/gm)].map(([, line]) => Number(line)), [24, 33]);
  assert.match(stdout, /0 run, 2 served, .* 2 outputs compared/);
  assert.equal(status, 1);
});
