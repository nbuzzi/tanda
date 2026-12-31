// Measures how long the same pages take on the server: node run.mjs [--tanda PATH] [--check] ... The README says what is measured and how.
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { cpus, tmpdir, totalmem } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { data, PAGES } from "./data.mjs";
import { differences, shape } from "./same.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const args = process.argv.slice(2);
const flag = (name) => args.includes(name) && args.splice(args.indexOf(name), 1).length > 0;
const value = (name, usual) => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : usual);
const check = flag("--check");
const busyIsFine = flag("--allow-busy");
const tanda = resolve(value("--tanda", join(here, "../../target/release/tanda")));
const out = value("--out", join(here, "results.json"));
const [runs, serves] = [Number(value("--runs", 5)), Number(value("--serves", 3))];
const [warm, seconds] = [Number(value("--warm", 1.5)), Number(value("--seconds", 2))];
const ALL = ["tanda", "tanda-views", "strings", "react", "preact", "vue", "svelte", "solid", "angular"];
const apps = value("--only", ALL.join(",")).split(",");
if (args.length) {
  console.error("usage: node run.mjs [--tanda PATH] [--check] [--only a,b] [--runs N] [--serves N] [--warm S] [--seconds S] [--allow-busy] [--out FILE]");
  process.exit(2);
}

const work = mkdtempSync(join(tmpdir(), "tanda-ssr-"));
for (const [page, { count }] of Object.entries(PAGES)) writeFileSync(join(work, `${page}.json`), JSON.stringify(data(count)));
for (const file of ["tanda.tanda", "tanda-views.tanda"]) copyFileSync(join(here, "apps", file), join(work, file));
cpSync(join(here, "apps/views"), join(work, "views"), { recursive: true });

// Nothing of this shell goes to the programs, because some settings change how fast they are.
const options = { cwd: work, env: { PATH: process.env.PATH, NODE_ENV: "production" } };
const command = (app, mode, ...rest) =>
  app.startsWith("tanda")
    ? [tanda, [`${app}.tanda`, "--allow-listen", "--seconds", "0", "--", mode, ...rest]]
    : [process.execPath, [join(here, "measure.cjs"), mode, app, ...rest]];

const five = (numbers) => {
  const all = [...numbers].sort((a, b) => a - b);
  const at = (part) => {
    const place = part * (all.length - 1);
    const low = Math.floor(place);
    return all[low] + (all[Math.ceil(place)] - all[low]) * (place - low);
  };
  const round = (x) => Number(x.toPrecision(4));
  return { median: round(at(0.5)), min: round(all[0]), q1: round(at(0.25)), q3: round(at(0.75)), max: round(all.at(-1)) };
};
const shuffled = (list) => list.map((x) => [Math.random(), x]).sort(([a], [b]) => a - b).map(([, x]) => x);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

/** How much of all processors is in use, from 0 to 1 */
async function busy(ms = 2000) {
  const look = () => readFileSync("/proc/stat", "utf8").split("\n")[0].trim().split(/\s+/).slice(1).map(Number);
  const a = look();
  await wait(ms);
  const b = look();
  const all = b.reduce((sum, x, i) => sum + x - a[i], 0);
  return Number((1 - (b[3] + b[4] - a[3] - a[4]) / all).toFixed(3));
}

function render(app, page, warm, seconds) {
  const [program, list] = command(app, "render", page, String(warm), String(seconds));
  return JSON.parse(execFileSync(program, list, { ...options, encoding: "utf8", maxBuffer: 1 << 28 }));
}

/** Asks for this page again and again on so many connections that stay open, and gives how long each answer took, in ms. */
async function ask(port, path, connections, seconds) {
  const request = `GET ${path} HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\n\r\n`;
  const times = [];
  const end = performance.now() + seconds * 1000;
  let bytes = 0;
  const one = () => new Promise((done, fail) => {
    const socket = connect({ port, host: "127.0.0.1", noDelay: true });
    let [left, head, start] = [-1, "", 0];
    const next = () => {
      if (performance.now() >= end) return socket.end(), done();
      [left, head, start] = [-1, "", performance.now()];
      socket.write(request);
    };
    socket.on("connect", next).on("error", fail).on("close", () => (left === 0 ? done() : fail(new Error("the server closed the connection"))));
    socket.on("data", (chunk) => {
      let size = chunk.length;
      if (left < 0) {
        const before = head.length;
        head += chunk.toString("latin1");
        const at = head.indexOf("\r\n\r\n");
        if (at < 0) return;
        if (!head.startsWith("HTTP/1.1 200 ")) return fail(new Error(head.slice(0, 200)));
        left = bytes = Number(/content-length: (\d+)/i.exec(head)[1]);
        size = chunk.length - (at + 4 - before);
      }
      left -= size;
      if (left === 0) {
        times.push(performance.now() - start);
        next();
      }
    });
  });
  const start = performance.now();
  await Promise.all(Array.from({ length: connections }, one));
  return { per_second: (times.length * 1000) / (performance.now() - start), times, bytes };
}

async function serve(app, page, warm, seconds) {
  const started = performance.now();
  const [program, list] = app.startsWith("tanda") ? command(app, "serve", "127.0.0.1:0") : command(app, "serve", "0");
  const child = spawn(program, list, { ...options, stdio: ["ignore", "pipe", "inherit"] });
  try {
    const port = await new Promise((done, fail) => {
      let text = "";
      child.stdout.on("data", (chunk) => {
        text += chunk;
        const found = /listening http:\/\/127\.0\.0\.1:(\d+)/.exec(text);
        if (found) done(Number(found[1]));
      });
      child.on("exit", () => fail(new Error(`${app} ended`)));
    });
    await ask(port, `/${page}`, 1, 0.001);
    const first = performance.now() - started;
    await ask(port, `/${page}`, 1, warm);
    const alone = await ask(port, `/${page}`, 1, seconds);
    const eight = await ask(port, `/${page}`, 8, seconds);
    const memory = Number(/VmHWM:\s+(\d+)/.exec(readFileSync(`/proc/${child.pid}/status`, "utf8"))[1]) / 1024;
    return { first, alone, eight, memory };
  } finally {
    child.removeAllListeners("exit");
    child.kill("SIGKILL");
  }
}

// First: does everybody make the same page?
const pages = {};
let wrong = 0;
const right = {};
for (const page of Object.keys(PAGES)) {
  right[page] = shape(render("strings", page, 0.01, 0.01).html);
  pages[page] = { about: PAGES[page].about, bytes: {} };
  for (const app of apps) {
    const { html } = render(app, page, 0.01, 0.01);
    pages[page].bytes[app] = Buffer.byteLength(html);
    const found = differences(right[page], shape(html));
    if (found) console.log(`${app} makes another ${page}: ${found}`, (wrong += 1));
  }
}
if (wrong) process.exit(1);
console.log(`the same pages from ${apps.join(", ")}`);
if (check) {
  for (const app of apps) for (const page of Object.keys(PAGES)) await serve(app, page, 0.05, 0.05);
  console.log("all of them answer over HTTP");
  rmSync(work, { recursive: true });
  process.exit();
}

const before = await busy();
if (before > 0.1 && !busyIsFine) {
  console.error(`other programs use ${Math.round(before * 100)}% of the processors: wait, or give --allow-busy`);
  process.exit(1);
}
const jobs = apps.flatMap((app) => Object.keys(PAGES).map((page) => ({ app, page, render: [], first: [], alone: [], wait: [], eight: [], memory: [] })));
for (let run = 1; run <= runs; run++) {
  for (const job of shuffled(jobs)) job.render.push(five(render(job.app, job.page, warm, seconds).times).median);
  console.log(`rendered, ${run} of ${runs}`);
}
for (let run = 1; run <= serves; run++) {
  for (const job of shuffled(jobs)) {
    const { first, alone, eight, memory } = await serve(job.app, job.page, warm, seconds);
    job.first.push(first);
    job.alone.push(alone.per_second);
    job.wait.push(five(alone.times).median);
    job.eight.push(eight.per_second);
    job.memory.push(memory);
  }
  console.log(`served, ${run} of ${serves}`);
}
const after = await busy();

for (const job of jobs) {
  (pages[job.page].apps ??= {})[job.app] = {
    render_ms: five(job.render), first_page_ms: five(job.first), answer_ms: five(job.wait), per_second_1: five(job.alone), per_second_8: five(job.eight), peak_mb: five(job.memory),
  };
}
const version = (name) => JSON.parse(readFileSync(join(here, "node_modules", name, "package.json"), "utf8")).version;
const release = Object.fromEntries(readFileSync("/etc/os-release", "utf8").split("\n").filter(Boolean).map((line) => line.replaceAll('"', "").split("=")));
const git = (...list) => execFileSync("git", ["-C", here, ...list], { encoding: "utf8" }).trim();
const tandaVersion = execFileSync(tanda, ["--version"], { encoding: "utf8" }).trim().replace(/^tanda /, "");
/** The commit of the release when the sources here are those of its tag, else the commit that is checked out */
function source() {
  try {
    const tag = `v${tandaVersion}`;
    git("diff", "--quiet", tag, "--", ":/crates", ":/Cargo.toml", ":/Cargo.lock");
    return { commit: git("rev-parse", "--short", `${tag}^{commit}`), released: true };
  } catch {
    return { commit: git("rev-parse", "--short", "HEAD"), released: false };
  }
}
const result = {
  format: 1,
  date: new Date().toISOString().slice(0, 10),
  quiet: before <= 0.1 && after <= 0.1,
  busy: { before, after },
  system: { processor: cpus()[0].model, cores: cpus().length, memory_gb: Math.round(totalmem() / 2 ** 30), os: release.PRETTY_NAME, virtual_machine: /hypervisor/.test(readFileSync("/proc/cpuinfo", "utf8")) },
  versions: {
    tanda: tandaVersion, ...source(), node: process.versions.node,
    react: version("react-dom"), preact: version("preact"), vue: version("vue"), svelte: version("svelte"), solid: version("solid-js"), angular: version("@angular/core"),
  },
  settings: { runs, serves, warm, seconds },
  pages,
};
writeFileSync(out, `${JSON.stringify(result, null, 1)}\n`);
rmSync(work, { recursive: true });
console.log(`written: ${out}`);
