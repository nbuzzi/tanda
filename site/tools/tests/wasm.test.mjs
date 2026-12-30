// The language as WebAssembly says the same as the command, and nothing that a program does can end more than its own run.
// Needs src/playground/tanda.wasm (node tools/wasm.mjs) and the command: TANDA=PATH, or target/debug/tanda.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { Worker } from "node:worker_threads";
import { engine } from "../../src/playground/engine.mjs";
import { programs } from "../../src/lib/programs.mjs";

const site = fileURLToPath(new URL("../../", import.meta.url));
const root = join(site, "..");
const module = new WebAssembly.Module(readFileSync(join(site, "src/playground/tanda.wasm")));
const ask = engine(module);
const exe = process.env.TANDA ?? join(process.env.CARGO_TARGET_DIR ?? join(root, "target"), "debug", process.platform === "win32" ? "tanda.exe" : "tanda");
assert.ok(existsSync(exe), `${exe} is not there: cargo build -p tanda-cli`);
const run = (source, more = {}) => ask({ do: "run", source, files: [], ...more });
const tidy = (text) => text.replace(/\r\n/g, "\n").trimEnd();
const code = (answer) => (answer.ok ? 0 : answer.problems.some(({ code }) => /^[PC]/.test(code)) ? 2 : 1);

/** Runs a program with the command and as WebAssembly, and compares what they say and the files that they leave. */
function same(mode, source, files, at) {
  const folder = mkdtempSync(join(tmpdir(), "tanda-web-"));
  try {
    for (const { path, text } of files) {
      mkdirSync(dirname(join(folder, path)), { recursive: true });
      writeFileSync(join(folder, path), text);
    }
    const native = spawnSync(exe, [mode, "-", "--all"].filter((arg) => arg !== "run"), { cwd: folder, input: source, encoding: "utf8" });
    const web = ask({ do: mode, source, files });
    assert.equal(tidy(web.out), tidy(native.stdout), at);
    assert.equal(tidy(web.error), tidy(native.stderr), at);
    assert.equal(code(web), native.status, at);
    const there = readdirSync(folder, { recursive: true, withFileTypes: true }).filter((item) => item.isFile() && !/[\\/]\.tanda([\\/]|$)/.test(item.parentPath));
    const left = there.map((item) => join(item.parentPath, item.name));
    const now = web.files ?? files;
    assert.equal(now.length, left.length, at);
    for (const { path, text, base64 } of now) {
      const disk = readFileSync(join(folder, path));
      if (text !== undefined) assert.equal(text, disk.toString("utf8"), `${at} ${path}`);
      else assert.ok(Buffer.from(base64, "base64").equals(disk), `${at} ${path} has other bytes`);
    }
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

test("every program of the pages that runs in a browser says the same as with the command", { timeout: 600_000 }, () => {
  const docs = join(site, "src/content/docs");
  let count = 0;
  for (const file of readdirSync(docs, { recursive: true }).filter((name) => /\.mdx?$/.test(name))) {
    for (const { line, mode, source, files } of programs(readFileSync(join(docs, file), "utf8"), join(site, "tools/fixtures", basename(file).replace(/\.mdx?$/, "")))) {
      same(mode, source, files, `${file}:${line}`);
      count++;
    }
  }
  console.log(`${count} programs compared`);
  assert.ok(count > 300);
});

test("the cases of the command have the same answer", () => {
  const folder = join(root, "crates/cli/tests/binary");
  // The project of those tests, as it is written there.
  const main = readFileSync(join(folder, "main.rs"), "utf8");
  const table = main.slice(main.indexOf("const FILES"), main.indexOf("];", main.indexOf("const FILES")));
  const files = [...table.matchAll(/\("([^"]+)", (?:r#"(.*?)"#|"((?:[^"\\]|\\.)*)")\)/g)].map(([, path, raw, text]) => ({ path, text: raw ?? JSON.parse(`"${text}"`) }));
  assert.equal(files.length, 9);
  files.push({ path: "binary.dat", base64: Buffer.from([0, 159, 146, 150]).toString("base64") });
  const other = [];
  let count = 0;
  // A page has no databases.
  for (const name of readdirSync(join(folder, "cases")).filter((name) => name !== "databases.txt")) {
    const text = readFileSync(join(folder, "cases", name), "utf8").replace(/\r\n/g, "\n");
    for (const part of text.replace(/^=== /, "").split("\n=== ")) {
      const [, head, rest] = part.match(/^(.*)\n([\s\S]*)$/);
      const [title, options = ""] = head.split(" | ");
      const at = rest.search(/\n--- \d\n/);
      const words = options.split(" ").filter(Boolean);
      const request = { do: "run", source: rest.slice(0, at).trimEnd(), files, cut: true };
      if (words.some((word) => word.startsWith("--allow") || word === "--json" || word === "--read-only")) continue;
      if (words.includes("--plan")) request.do = "plan";
      if (words[0] === "test") request.do = "test";
      if (words.includes("--all")) request.cut = false;
      for (const limit of ["seconds", "steps"]) if (words.includes(`--${limit}`)) request[limit] = Number(words[words.indexOf(`--${limit}`) + 1]);
      const web = ask(request);
      count++;
      const said = `--- ${code(web)}\n${[web.out, web.error].filter(Boolean).map((text) => text.replace(/\n$/, "")).join("\n")}`.trimEnd();
      if (said !== rest.slice(at + 1).trimEnd()) other.push(`${name}: ${title}\n${rest.slice(at + 1).trimEnd()}\nweb: ${said}`);
    }
  }
  console.log(`${count} cases compared`);
  assert.ok(count > 150);
  // A page has other words for what it can never allow.
  const absent = /^(fails.txt: R011 (a program that the user did not allow|a library that the user did not allow|the network)|effects.txt: (a window|a picture|a sound|a test plays|a tone) [^\n]*|databases.txt: [^\n]*)\n[\s\S]*web: --- 1\n(FAILED [^\n]*\n)?R011 .* does not work here/;
  const said = other.filter((text) => !absent.test(text));
  assert.deepEqual(said, []);
});

/** Numbers that look like chance and are the same each time. */
function chance(seed) {
  return (below) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return Math.floor((seed / 2 ** 32) * below);
  };
}

test("random changes of files end as on a disk", { timeout: 600_000 }, () => {
  // No .gitignore at the top: the command reads it from the disk when only a folder is listed, and does not see what the program wrote into it.
  const names = ["a.txt", "b.txt", "d", "d/a.txt", "d/e", "d/e/c.csv", "d-1/x", "new/deep/f.txt", "d/.gitignore"];
  const texts = ["", "one\\n", "one\\ntwo\\n", "a.txt\\n", "/d/e/\\n!c.csv\\n", "x\\r\\ny\\r\\n", "*.csv\\n"];
  const rounds = Number(process.env.ROUNDS ?? 150);
  for (let seed = 1; seed <= rounds; seed++) {
    const next = chance(seed * 7919);
    const one = (list) => list[next(list.length)];
    const name = () => JSON.stringify(one(names));
    const text = () => `"${one(texts)}"`;
    const step = () =>
      one([
        () => `write(${name()}, ${text()})`,
        () => `append(${name()}, ${text()})`,
        () => `edit(${name()}, "one", "1")`,
        () => `edit_all(${name()}, "o", "0")`,
        () => `remove(${name()})`,
        () => `remove_all(${name()})`,
        () => `rename(${name()}, ${name()})`,
        () => `rename(${name()}, ${name()})`,
        () => `copy(${name()}, ${name()})`,
        () => `{ write(${name()}, ${text()}); rename(${name()}, ${name()}); fail("back") }`,
        () => `read(${name()})`,
        () => `(exists(${name()}), stat(${name()}).size, stat(${name()}).dir)`,
        () => `files(${one(['"**"', '"*"', '"d/*"', '"d"', '"**/*.{csv,txt}"', '"d/**"', '"."', '"d*/*"'])}).map(|f| (f.path, f.size))`,
        () => `search("**", "o").map(|h| (h.path, h.line, h.text))`,
      ])();
    const source = `needs write\n${Array.from({ length: 4 + next(14) }, () => `print(try { ${step()} });`).join("\n")}\n`;
    const files = [["a.txt", "one\ntwo\n"], ["b.txt", "b\n"], ["d/a.txt", "one\n"], ["d/e/c.csv", "x,y\n1,2\n"]].map(([path, text]) => ({ path, text }));
    const mode = next(4) ? "run" : "plan";
    same(mode, source, files, `seed ${seed}\n${source}`);
  }
});

test("nothing that a program does ends more than its own run", { timeout: 300_000 }, () => {
  const deep = (open, close, n) => open.repeat(n) + "1" + close.repeat(n);
  const bad = {
    "an endless loop": ["loop { }", { seconds: 1 }],
    "an endless loop, by steps": ["loop { }", { steps: 1_000_000 }],
    "an endless loop that prints": ['loop { print("x".repeat(1000)) }', { seconds: 1 }],
    "endless recursion": ["fn f(n: Int) -> Int { f(n + 1) + 1 }\nf(0)"],
    "endless recursion through map": ["fn f(n: Int) -> Int { [n].map(|x| f(x + 1))[0] + 1 }\nf(0)"],
    "endless recursion through sort_by": ["fn f(n: Int) -> Int { [2, 1].sort_by(|x| f(x + n)).len() }\nf(0)"],
    "endless recursion through par_map": ["fn f(n: Int) -> Int { [n].par_map(|x| f(x + 1))[0] + 1 }\nf(0)"],
    "a list without end": ["let mut a = [0]; loop { a.push(1) }"],
    "a text without end": ['let mut a = "ab"; loop { a = a + a }'],
    "many large texts": ['let mut a = [""]; loop { a.push("x".repeat(1000000)) }'],
    "a list that doubles": ["let mut a = [1]; loop { a = a + a }"],
    "json that is nested": ['("[".repeat(100000) + "]".repeat(100000)).json()'],
    "yaml that is nested": ['("[".repeat(100000) + "]".repeat(100000)).yaml()'],
    "toml that is nested": ['("a = " + "[".repeat(100000) + "]".repeat(100000)).toml()'],
    "parentheses": [deep("(", ")", 100_000)],
    "lists": [deep("[", "]", 100_000)],
    "blocks": [deep("{ ", " }", 100_000)],
    "signs": [`${"-".repeat(100_000)}1`],
    "a long sum": [Array(200_000).fill("1").join(" + ")],
    "a long chain of calls": [`"a"${".trim()".repeat(100_000)}`],
    "types that are nested": [`let a: ${"[".repeat(50_000)}Int${"]".repeat(50_000)} = []`],
    "many else if": [`let a = 1\n${Array(20_000).fill("if a == 2 { 1 }").join(" else ")} else { 2 }`],
    "a text without an end": [`"${"x".repeat(1_000_000)}`],
    "a hard regex": ['"a".repeat(100000).matches("(a|a)*".repeat(200) + "b")', { seconds: 2 }],
    "zeros": ["\0".repeat(1000)],
    "half a letter": ['"\ud800"'],
    "nothing": [""],
  };
  for (const [name, [source, more]] of Object.entries(bad)) {
    for (const what of ["check", "run", "test", "fix"]) {
      if (what === "fix" && source.length > 100_000) continue;
      const answer = ask({ do: what, source, files: [], ...more });
      assert.equal(typeof answer.ok, "boolean", name);
      // Only memory is not counted before it is taken.
      assert.equal(answer.broke ?? false, name === "many large texts" && what === "run", `${name}: ${answer.error}`);
      assert.doesNotMatch(answer.error, /error inside of tanda/, name);
    }
    assert.equal(run("1 + 1").out, "2", `after ${name}`);
  }
});

/** The program of crates/embed/tests/deep.rs: structs, Json data and `par_map` inside of each other, as deep as the limits allow. */
function deepest() {
  const rust = readFileSync(join(root, "crates/embed/tests/deep.rs"), "utf8");
  const body = rust.match(/r#"([\s\S]*?)"#/)[1].replaceAll("STRUCT", "S60");
  const all = Array.from({ length: 60 }, (_, i) => i + 1);
  const structs = `struct S0 { j: Json }\n${all.map((i) => `struct S${i} { s: S${i - 1} }\n`).join("")}`;
  return `${structs}fn make() -> S60 { ${all.reduce((inside, i) => `S${i} { s: ${inside} }`, "S0 { j: deep(255) }")} }\n${body}`;
}

test("data as deep as the limits allow fits into the stack of a worker with 1 MB", { timeout: 300_000 }, async () => {
  const sources = Array.from({ length: 16 }, (_, kind) => `${deepest()}\nnest((8, ${kind}))\n`);
  const code = `
    const { parentPort, workerData } = require("node:worker_threads");
    import(workerData.engine).then(({ engine }) => {
      const ask = engine(workerData.module);
      parentPort.postMessage(workerData.sources.map((source) => ask({ do: "run", source, files: [] })));
    });`;
  const engine = new URL("../../src/playground/engine.mjs", import.meta.url).href;
  const answers = await new Promise((done, failed) => {
    new Worker(code, { eval: true, workerData: { engine, module, sources }, resourceLimits: { stackSizeMb: 1 } }).once("message", done).once("error", failed);
  });
  answers.forEach((answer, kind) => {
    const native = spawnSync(exe, ["-", "--all"], { input: sources[kind], encoding: "utf8" });
    assert.ok(!answer.broke, `${kind}: ${answer.error}`);
    assert.equal(tidy(answer.out), tidy(native.stdout), `${kind}`);
    assert.equal(tidy(answer.error), tidy(native.stderr), `${kind}`);
  });
});
