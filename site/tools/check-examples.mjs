// Runs every program of the pages with the real compiler and compares what comes out. How blocks are marked is in README.md.
// usage: node tools/check-examples.mjs PATH_TO_TANDA [--run-exec] [--branch NAME] [--only PART_OF_A_FILE_NAME] [--verbose]
import { spawn, spawnSync } from "node:child_process";
import { closeSync, cpSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, dirname, isAbsolute, join, normalize, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { blocks, branchOf, flag, outside as effectsOf, value } from "../src/lib/programs.mjs";

const args = process.argv.slice(2);
const option = (name) => args.includes(name) && args.splice(args.indexOf(name), 1).length > 0;
const runExec = option("--run-exec");
const verbose = option("--verbose");
const named = (name) => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : "");
const only = named("--only");
// Only the programs that are marked with this branch, with a `tanda` that was built from it. Without it, all others.
const branch = named("--branch");
if (args.length !== 1) {
  console.error("usage: node tools/check-examples.mjs PATH_TO_TANDA [--run-exec] [--branch NAME] [--only PART] [--verbose]");
  process.exit(2);
}
// A script stands in for the compiler in tests/.
const tanda = /\.m?js$/.test(args[0]) ? [process.execPath, resolve(args[0])] : [args[0].includes("/") || args[0].includes("\\") ? resolve(args[0]) : args[0]];
/** The playground has no network and no libraries. */
const inBrowser = /tanda-web\.mjs$/.test(args[0]);
const system = { win32: "windows", linux: "linux" }[process.platform];
const site = fileURLToPath(new URL("../", import.meta.url));
const docs = process.env.DOCS ? resolve(process.env.DOCS) : join(site, "src/content/docs");
const fixtures = process.env.FIXTURES ? resolve(process.env.FIXTURES) : join(site, "tools/fixtures");

const clean = (text) => text.replace(/\r\n/g, "\n").split("\n").map((line) => line.trimEnd()).join("\n").trim();

const node = (code, ...more) => spawnSync(process.execPath, ["-e", code, ...more], { encoding: "utf8", timeout: 15_000 });
/** The address in the pages. Here the server gets a port that is free. */
const SHOWN = "localhost:8787";

/** Lets this program stand still, when it waits for nothing else. */
const pause = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

/** Deletes the folder of a program. Windows does not allow it until a server that was just stopped is gone, which takes a moment. */
function remove(folder) {
  for (let tries = 0; ; tries++) {
    try {
      return rmSync(folder, { recursive: true, force: true });
    } catch (error) {
      if (tries === 100 || !["EBUSY", "EPERM", "ENOTEMPTY"].includes(error.code)) throw error;
      pause(50);
    }
  }
}

/** Starts a server that the page shows, and comes back when it answers. */
function serve(file, folder) {
  const port = node('const s = require("net").createServer().listen(0, "127.0.0.1", () => { console.log(s.address().port); s.close(); })').stdout.trim();
  // Not in the folder of the program: Windows would not let it be deleted.
  const child = spawn(process.execPath, [join(folder, file)], { cwd: tmpdir(), env: { ...process.env, PORT: port }, stdio: "ignore" });
  const ready = node(
    'const [port] = process.argv.slice(1); const go = () => require("net").connect(port, "127.0.0.1").on("connect", () => process.exit(0)).on("error", () => setTimeout(go, 50)); go(); setTimeout(() => process.exit(1), 10000)',
    port,
  );
  if (ready.status !== 0) {
    child.kill();
    throw new Error(`${file} does not answer`);
  }
  return { at: `localhost:${port}`, stop: () => child.kill() };
}

/** Starts a program that is a server itself, and comes back when it says where it listens. */
function listen(program, folder, extra) {
  const log = join(folder, "..", `${basename(folder)}.log`);
  writeFileSync(log, "");
  const out = openSync(log, "a");
  writeFileSync(join(folder, "server.tanda"), program);
  const child = spawn(tanda[0], [...tanda.slice(1), "server.tanda", "--allow-listen", "--seconds", "0", ...extra, "--", "127.0.0.1:0"], { cwd: folder, env: { ...process.env, API_TOKEN: "demo", TOKEN_KEY: "only for the examples of the pages" }, stdio: ["ignore", out, out] });
  closeSync(out);
  const said = () => readFileSync(log, "utf8");
  const stop = () => {
    child.kill();
    rmSync(log, { force: true });
  };
  for (let i = 0; i < 200; i++) {
    const port = said().match(/^listening http:\/\/127\.0\.0\.1:(\d+)$/m)?.[1];
    if (port) return { port, said, stop };
    // An error ends it, and nothing more comes.
    if (/^[PCR]\d{3} /m.test(said())) break;
    pause(50);
  }
  const text = clean(said());
  stop();
  return { failed: text };
}

/** Sends a request as the page writes it, `POST /path` with headers and a body, and gives the whole answer. */
function ask(port, text) {
  const [head, ...body] = text.split("\n\n");
  const [first, ...headers] = head.split("\n");
  const code = `const [port, method, path, headers, body] = process.argv.slice(1);
    const request = require("http").request({ host: "127.0.0.1", port, method, path, headers: { ...JSON.parse(headers), Connection: "close" } }, async (answer) => {
      let text = "";
      for await (const part of answer.setEncoding("utf8")) text += part;
      console.log(JSON.stringify({ status: answer.statusCode + " " + answer.statusMessage, headers: answer.headers, body: text }));
    });
    request.on("error", (error) => console.log(JSON.stringify({ status: String(error), headers: {}, body: "" })));
    request.end(body);`;
  const [method, path] = first.trim().split(/\s+/);
  const result = node(code, port, method, path, JSON.stringify(Object.fromEntries(headers.map((line) => line.split(/:\s*(.*)/s).slice(0, 2)))), body.join("\n\n"));
  return JSON.parse(result.stdout || JSON.stringify({ status: result.stderr, headers: {}, body: "" }));
}

const count = { branch: 0, run: 0, served: 0, refused: 0, tested: 0, checked: 0, fragment: 0, output: 0, unseen: 0 };
const failures = [];

function page(file) {
  const name = file.replace(/\\/g, "/");
  const say = (block, what, out = "") => failures.push({ at: `${name}:${block.line}`, what, out });
  const own = join(fixtures, basename(name).replace(/\.mdx?$/, ""));
  const files = new Map();
  let last;
  let up;
  let answer;
  const down = () => {
    up?.stop?.();
    if (up) remove(up.folder);
    up = answer = undefined;
  };

  /** Puts the files of the page so far into a clean folder. */
  function prepare() {
    const folder = mkdtempSync(join(tmpdir(), "tanda-docs-"));
    if (existsSync(own)) cpSync(own, folder, { recursive: true });
    for (const [path, text] of files) {
      mkdirSync(dirname(join(folder, path)), { recursive: true });
      writeFileSync(join(folder, path), text);
    }
    return folder;
  }

  /** Runs a program in a clean folder with the files of the page so far. */
  function start(command, program, extra = [], server) {
    const folder = prepare();
    let up;
    try {
      up = server && serve(server, folder);
      const [there, here] = up ? [(text) => text.replaceAll(SHOWN, up.at), (text) => text.replaceAll(up.at, SHOWN)] : [String, String];
      const input = there(program.endsWith("\n") ? program : `${program}\n`);
      const result = spawnSync(tanda[0], [...tanda.slice(1), ...command, "-", ...extra.map(there)], { cwd: folder, env: { ...process.env, DATABASE_URL: process.env.TANDA_TEST_POSTGRES }, input, encoding: "utf8", timeout: 30_000 });
      if (result.error) {
        if (result.error.code === "ENOENT") {
          console.error(`${tanda[0]} cannot be started`);
          process.exit(2);
        }
        return { code: -1, out: String(result.error.message), all: String(result.error.message) };
      }
      const [out, err] = [here(clean(result.stdout)), here(clean(result.stderr))];
      return { code: result.status, out: [out, err].filter(Boolean).join("\n"), all: `${out}\n${err}` };
    } finally {
      up?.stop();
      remove(folder);
    }
  }

  function compare(block, got) {
    count.output++;
    // An output that shows only the beginning ends in a line with "...".
    const want = clean(block.text);
    const cut = want.match(/^([\s\S]*)\n\.\.\.$/);
    if (cut ? got.startsWith(cut[1]) : got === want) return;
    // A browser has other words for what it can never allow (tools/tanda-web.mjs).
    if (want.startsWith("R011 ") && /^R011 .* does not work here: a program in the browser /.test(got)) return;
    say(block, "the output is another one", `expected:\n${want}\ngot:\n${got}`);
  }

  for (const block of blocks(readFileSync(join(docs, file), "utf8"))) {
    const { lang, meta, text } = block;
    const title = value(meta, "title");
    if (lang === "http") {
      if (!up?.port) continue;
      if (flag(meta, "ask")) answer = ask(up.port, text);
      else if (flag(meta, "answer") && answer) {
        count.output++;
        const [head, ...body] = text.split("\n\n");
        const [status, ...headers] = head.split("\n");
        // Of the headers a page shows the ones that matter, and the program sends more.
        const got = [`HTTP/1.1 ${answer.status}`, ...headers.map((line) => `${line.split(":")[0]}: ${answer.headers[line.split(":")[0].toLowerCase()] ?? "(not there)"}`)].join("\n");
        const want = [status, ...headers].join("\n");
        const [wanted, found] = [`${want}\n\n${body.join("\n\n")}`, `${got}\n\n${answer.body}`].map(clean);
        const cut = wanted.match(/^([\s\S]*)\n?\.\.\.$/);
        if (cut ? !found.startsWith(cut[1].trimEnd()) : found !== wanted) say(block, "the answer is another one", `expected:\n${wanted}\ngot:\n${found}`);
      }
      continue;
    }
    if (lang === "tanda") {
      last = undefined;
      // Others can take it in with `use`. A name without a folder is only the title of a program.
      if (title?.includes("/")) files.set(normalize(title), `${text}\n`);
      const error = value(meta, "error");
      if ((branchOf(block) ?? "") !== branch) {
        if (!branch) count.branch++;
        continue;
      }
      if (flag(meta, "fragment")) {
        count.fragment++;
        continue;
      }
      const effects = effectsOf(text);
      if (flag(meta, "listens") && !inBrowser) {
        // It goes on until the next one, and answers the requests that the page shows after it.
        down();
        const folder = prepare();
        up = { folder, ...listen(`${text}\n`, folder, effectsOf(text).includes("env") ? ["--allow-env"] : []) };
        count.served++;
        if (up.failed !== undefined) say(block, "it should be a server, and does not say where it listens", up.failed);
        continue;
      }
      // What this program may do here: ask the server that the page shows, call libraries of this system, or talk to itself.
      const server = value(meta, "serve");
      const at = value(meta, "on");
      // tools/postgres.py in the main folder starts a server and gives its address. Without it these are only checked.
      const database = flag(meta, "postgres") && process.env.TANDA_TEST_POSTGRES;
      const allowed = database ? ["--allow-net=localhost", "--allow-env=DATABASE_URL"] : server ? [`--allow-net=${SHOWN}`] : at ? ["--allow-lib"] : branch ? (/\blisten\b/.test(text) ? ["--allow-net=localhost", "--allow-listen"] : []) : undefined;
      if (allowed && !flag(meta, "check") && !inBrowser && (!at || at === system)) {
        const command = flag(meta, "test") ? ["test"] : flag(meta, "plan") ? ["plan"] : [];
        const got = start(command, text, allowed, server);
        count[error ? "refused" : flag(meta, "test") ? "tested" : "run"]++;
        if (error ? got.code !== 1 || !new RegExp(`^${error}\\b`, "m").test(got.all) : got.code !== 0) say(block, error ? `should end with ${error}, exit code ${got.code}` : `should end well, exit code ${got.code}`, got.out);
        else last = { got, block, command, extra: allowed, server };
        continue;
      }
      if (error) {
        const codes = error.split(",");
        const running = codes.every((code) => code.startsWith("R"));
        // R011 is what the user does not allow, so these run without the permission.
        const allow = codes.includes("R011") ? [] : effects;
        if (running && allow.some((word) => word !== "exec" || !runExec)) {
          count.checked++;
          const got = start(["check"], text);
          if (got.code !== 0) say(block, "the checker refuses it", got.out);
          continue;
        }
        const command = !running ? ["check"] : flag(meta, "test") ? ["test"] : [];
        const extra = allow.includes("exec") ? ["--allow-exec"] : [];
        const got = start(command, text, extra);
        count.refused++;
        const missing = codes.filter((code) => !new RegExp(`^(\\S+: )?${code}\\b`, "m").test(got.all));
        if (missing.length || got.code !== (running ? 1 : 2)) say(block, `should end with ${error}, exit code ${got.code}`, got.out);
        else last = { got, block, command, extra };
        continue;
      }
      if (flag(meta, "test") && !flag(meta, "postgres")) {
        count.tested++;
        // In a test a window has no screen, so it can be allowed here.
        const extra = effects.includes("window") ? ["--allow-window"] : [];
        const got = start(["test"], text, extra);
        if (got.code !== 0) say(block, "its tests fail", got.out);
        else last = { got, block, command: ["test"], extra };
        continue;
      }
      const outside = effects.some((word) => word !== "exec" || !runExec);
      if (flag(meta, "check") || outside) {
        count.checked++;
        const got = start(["check"], text);
        if (got.code !== 0) say(block, "the checker refuses it", got.out);
        continue;
      }
      count.run++;
      const command = flag(meta, "plan") ? ["plan"] : [];
      const extra = effects.includes("exec") ? ["--allow-exec"] : [];
      const got = start(command, text, extra);
      last = { got, block, command, extra };
      if (got.code !== 0) failures.push({ at: `${name}:${block.line}`, what: `should end well, exit code ${got.code}`, out: got.out, from: block });
    } else if (title && !["sh", "bash", "console"].includes(lang)) {
      const path = normalize(title);
      if (isAbsolute(path) || path.startsWith("..")) {
        say(block, `${title} is outside of the project`);
        continue;
      }
      files.set(path, `${text}\n`);
      if (last) last.changed = true;
    } else if (lang === "text" && flag(meta, "output")) {
      if (!last) {
        count.unseen++;
        continue;
      }
      if (last.changed) {
        // The program again, with the file that was shown after it. What it should do is in the output.
        last.got = start(last.command, last.block.text, last.extra, last.server);
        last.changed = false;
        const at = failures.findIndex((failure) => failure.from === last.block);
        if (at >= 0) failures.splice(at, 1);
      }
      compare(block, last.got.out);
    }
  }
  down();
}

for (const file of readdirSync(docs, { recursive: true }).filter((name) => /\.mdx?$/.test(name) && name.includes(only)).sort()) page(file);

for (const { at, what, out } of failures) console.log(`${at}  ${what}${out ? `\n${out.split("\n").slice(0, verbose ? undefined : 16).map((line) => `    ${line}`).join("\n")}` : ""}`);
console.log(
  `${count.run} run, ${count.served ? `${count.served} served, ` : ""}${count.refused} refused as they should, ${count.tested} tested, ${count.checked} only checked, ${count.fragment} fragments not run, ${count.output} outputs compared, ${count.unseen} not${count.branch ? `, ${count.branch} need another branch` : ""}: ${failures.length} failures`,
);
process.exit(failures.length ? 1 : 0);
