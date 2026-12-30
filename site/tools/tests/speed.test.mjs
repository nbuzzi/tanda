// The numbers here are made up on purpose and go nowhere: only what has to be taken, refused or said is tested.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const tool = fileURLToPath(new URL("../speed.mjs", import.meta.url));
function convert(results, name = "results.json") {
  const folder = mkdtempSync(join(tmpdir(), "tanda-speed-"));
  try {
    const data = join(folder, "data");
    writeFileSync(join(folder, name), typeof results === "string" ? results : JSON.stringify(results));
    const { status, stderr } = spawnSync(process.execPath, [tool, join(folder, name), "here"], { encoding: "utf8", env: { ...process.env, SPEED_DATA: data } });
    return { status, stderr, data: status === 0 ? JSON.parse(readFileSync(join(data, "here.json"), "utf8")) : undefined };
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}
const cell = (median) => ({ runs: 5, wall_ms: { median, min: median, q1: median, q3: median, max: median }, peak_mb: 3 });
const good = () => ({
  format: 1,
  preliminary: true,
  quiet: true,
  date: "2026-01-01",
  system: { processor: "One", cores: 1, memory_gb: 1, os: "Linux" },
  load: { others_before: 0, others_during: 0 },
  versions: { tanda: "tanda 1", go: "go 1" },
  settings: { runs: 5 },
  programs: [{ name: "start", group: "work", about: "start and print one word", languages: { tanda: cell(2), go: cell(1) } }],
});

test("a measurement is taken as it is, also with a language that is new and when Tanda is slower", () => {
  const { status, stderr, data } = convert(good());
  assert.equal(status, 0, stderr);
  assert.deepEqual(data, good());
});

test("what cannot be shown with its conditions is refused, and nothing is written", () => {
  for (const [change, why] of [
    [(all) => (all.format = 2), /reads format 1, not 2/],
    [(all) => delete all.date, /no date/],
    [(all) => delete all.system.processor, /no processor/],
    [(all) => delete all.quiet, /was quiet/],
    [(all) => delete all.versions.go, /go has no version/],
    [(all) => (all.programs[0].languages.cobol = cell(1)), /does not know the language cobol/],
    [(all) => (all.programs[0].about = "something else"), /change both texts/],
    [(all) => (all.programs[0].name = "new"), /no Spanish text for new/],
    [(all) => (all.programs[0].languages.go.wall_ms.median = "fast"), /not a number/],
    [(all) => delete all.programs[0].languages.go, /does not compare/],
  ]) {
    const all = good();
    change(all);
    const { status, stderr } = convert(all);
    assert.equal(status, 1);
    assert.match(stderr, why);
  }
});

test("a table that was made by hand says so, and has only what it has", () => {
  const text = `Windows 10, Some processor, 2 cores, 4 GB. Python 3.1.2, Node.js 22.1.0, rustc 1.2.3. Commit abc1234. 2026-01-01. Median / smallest of 7 runs. Other programs used 1.0 % of the processor before and 12.5 % after.
| | tanda | tanda --native | python |
|---|---|---|---|
| start | 2.0 / 1.0 | 3.0 / 2.0 | 9.0 / 8.0 |
`;
  const { status, stderr, data } = convert(text, "results.md");
  assert.equal(status, 0, stderr);
  assert.equal(data.by_hand, true);
  assert.equal(data.quiet, false);
  assert.deepEqual(data.programs[0].languages["tanda-native"], { runs: 7, wall_ms: { median: 3, min: 2 } });
});

test("what is on the site can be shown in both languages, with its date and machine", async () => {
  process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
  const { speedText } = await import("../../src/lib/speed.mjs");
  for (const file of readdirSync("src/data/speed")) {
    const { date, system } = JSON.parse(readFileSync(`src/data/speed/${file}`, "utf8"));
    for (const lang of ["en", "es"]) {
      const text = speedText(file.replace(".json", ""), lang);
      assert.ok(text.includes(date) && text.includes(system.processor), `${file} ${lang}`);
      assert.doesNotMatch(text, /undefined|NaN/);
    }
  }
});

test("a small difference names no winner", async () => {
  process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
  const { compare } = await import("../../src/lib/speed.mjs");
  const time = (median, near = 0) => ({ wall_ms: { median, q1: median - near, q3: median + near } });
  assert.equal(compare(time(100), time(104)).word, "same");
  assert.equal(compare(time(100), time(106)).word, "faster");
  assert.equal(compare(time(120, 11), time(100, 10)).word, "same");
  assert.equal(compare({ wall_ms: { median: 110 } }, { wall_ms: { median: 100 } }).word, "slower");
});

test("the time of a first run has to be a number", () => {
  const all = good();
  all.programs[0].languages.tanda.first_ms = { median: "slow" };
  const { status, stderr } = convert(all);
  assert.equal(status, 1);
  assert.match(stderr, /first_ms.median is slow, and not a number/);
});

test("the measurement on Linux shows every way of running, and what a first run with LLVM costs", async () => {
  process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
  const { modes, modesText } = await import("../../src/lib/speed.mjs");
  const found = modes("linux", "en");
  assert.deepEqual(found.tandas, ["tanda", "tanda-native", "tanda-llvm", "tanda-llvm-release"]);
  assert.deepEqual(found.cold, ["tanda-llvm", "tanda-llvm-release"]);
  for (const lang of ["en", "es"]) {
    const text = modesText("linux", lang);
    for (const flag of ["tanda --native", "tanda --llvm", "tanda --llvm --release"]) assert.ok(text.includes(flag), `${lang} ${flag}`);
    assert.doesNotMatch(text, /undefined|NaN/);
  }
});
