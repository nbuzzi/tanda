// Measures the same JSON API from Tanda, NestJS and node:http: node run.mjs [--tanda PATH] [--check] ... The README says what is measured and how.
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { cpus, tmpdir, totalmem } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CASES, data } from "./data.mjs";
import { bytes, clients } from "./load.mjs";
import { DIFFERENT, PROBES, wrong } from "./same.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const args = process.argv.slice(2);
const flag = (name) => args.includes(name) && args.splice(args.indexOf(name), 1).length > 0;
const value = (name, usual) => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : usual);
const check = flag("--check");
const busyIsFine = flag("--allow-busy");
const tanda = resolve(value("--tanda", join(here, "../../target/release/tanda")));
const out = value("--out", join(here, "results.json"));
const rounds = Number(value("--rounds", 5));
const [warm, seconds] = [Number(value("--warm", 1.5)), Number(value("--seconds", 3))];
const [connections, threads] = [Number(value("--connections", 64)), Number(value("--threads", 4))];
const WORKERS = value("--workers", "1,4").split(",").map(Number);
const ALL = ["tanda", "nest-express", "nest-fastify", "node"];
const apps = value("--only", ALL.join(",")).split(",");
if (args.length || apps.some((app) => !ALL.includes(app))) {
  console.error("usage: node run.mjs [--tanda PATH] [--check] [--only a,b] [--workers 1,4] [--rounds N] [--warm S] [--seconds S] [--connections N] [--threads N] [--allow-busy] [--out FILE]");
  process.exit(2);
}

const work = mkdtempSync(join(tmpdir(), "tanda-api-"));
writeFileSync(join(work, "data.json"), JSON.stringify(data()));
copyFileSync(join(here, "apps/tanda.tanda"), join(work, "tanda.tanda"));

/** Starts a server, and gives its process and its port when it says that it listens. */
async function start(app, workers) {
  // Nothing of this shell goes to the programs, because some settings change how fast they are.
  const env = { PATH: process.env.PATH, NODE_ENV: "production", WORKERS: String(workers), ADAPTER: app.replace("nest-", "") };
  const [program, list] = app === "tanda"
    ? [tanda, ["--allow-listen=127.0.0.1:0", "--seconds", "0", ...(workers > 1 ? ["--workers", String(workers)] : []), "tanda.tanda"]]
    : [process.execPath, [join(here, app === "node" ? "apps/node.cjs" : "dist/nest/main.js")]];
  // A group of its own, so that the processes of a cluster end with the first one.
  const child = spawn(program, list, { cwd: work, env, stdio: ["ignore", "pipe", "inherit"], detached: true });
  const port = await new Promise((done, fail) => {
    let text = "";
    child.stdout.on("data", (chunk) => {
      text += chunk;
      const found = /listening http:\/\/127\.0\.0\.1:(\d+)/.exec(text);
      if (found) done(Number(found[1]));
    });
    child.on("error", fail).on("exit", () => fail(new Error(`${app} ended`)));
  });
  return { child, port };
}

const stop = ({ child }) => {
  child.removeAllListeners("exit");
  try {
    process.kill(-child.pid, "SIGKILL");
  } catch {
    child.kill("SIGKILL");
  }
};

/** One answer to one request on a connection of its own, with the sizes of what came */
function once(port, request) {
  return new Promise((done, fail) => {
    let got = Buffer.alloc(0);
    const socket = connect({ port, host: "127.0.0.1" }, () => socket.write(bytes(port, request)));
    socket.setTimeout(10000, () => socket.destroy(new Error("no answer in 10 s")));
    socket.on("error", fail).on("close", () => fail(new Error("the server closed the connection")));
    socket.on("data", (chunk) => {
      got = Buffer.concat([got, chunk]);
      const at = got.indexOf("\r\n\r\n");
      if (at < 0) return;
      const head = got.toString("latin1", 0, at + 4);
      const size = Number(/content-length: (\d+)/i.exec(head)?.[1] ?? 0);
      if (got.length < at + 4 + size) return;
      done({ status: Number(head.split(" ")[1]), type: /content-type: ([^\r\n]*)/i.exec(head)?.[1] ?? "", body: got.toString("utf8", at + 4), body_bytes: size, header_bytes: at + 4 });
      socket.destroy();
    });
  });
}

/** Does every server answer the same? Gives the sizes of the measured answers and the statuses that differ. */
async function same() {
  const probes = [...PROBES, ...DIFFERENT];
  const answers = {};
  const list = async (app, workers) => {
    const server = await start(app, workers);
    try {
      const all = [];
      for (const probe of probes) all.push(await once(server.port, probe));
      return all;
    } finally {
      stop(server);
    }
  };
  const reference = await list("node", 1);
  let failed = 0;
  for (const app of apps) {
    for (const workers of WORKERS) {
      const all = await list(app, workers);
      probes.forEach((probe, i) => {
        const found = wrong(probe, all[i], reference[i]);
        if (found) console.log(`${app}, ${workers} workers, ${probe.name}: ${found}`, (failed += 1));
      });
      answers[app] = {
        cases: Object.fromEntries(Object.keys(CASES).map((name) => {
          const { status, body_bytes, header_bytes } = all[probes.findIndex((p) => p.name === name)];
          return [name, { status, body_bytes, header_bytes }];
        })),
        different: Object.fromEntries(DIFFERENT.map((probe) => [probe.name, all[probes.indexOf(probe)].status])),
      };
    }
  }
  if (failed) process.exit(1);
  console.log(`the same answers from ${apps.join(", ")}`);
  return answers;
}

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
const TICKS = 100; // clock ticks of /proc in a second

/** The processors of the whole computer: busy and all of them, in ticks */
function machine() {
  const a = readFileSync("/proc/stat", "utf8").split("\n")[0].trim().split(/\s+/).slice(1, 9).map(Number);
  const all = a.reduce((sum, x) => sum + x, 0);
  return { all, busy: all - a[3] - a[4], network: a[6] };
}
async function busy(ms = 3000) {
  const a = machine();
  await wait(ms);
  const b = machine();
  return Number(((b.busy - a.busy) / (b.all - a.all)).toFixed(3));
}

/** A process and all that it started */
const tree = (pid) => [pid, ...readFileSync(`/proc/${pid}/task/${pid}/children`, "utf8").split(" ").filter(Boolean).flatMap((child) => tree(Number(child)))];
/** Seconds of processors that these processes have used */
const used = (pids) => pids.reduce((sum, pid) => {
  const fields = readFileSync(`/proc/${pid}/stat`, "utf8").split(") ").at(-1).split(" ");
  return sum + (Number(fields[11]) + Number(fields[12])) / TICKS;
}, 0);
/** Memory in MB, with what processes share counted once */
const memory = (pids) => pids.reduce((sum, pid) => sum + Number(/^Pss:\s+(\d+)/m.exec(readFileSync(`/proc/${pid}/smaps_rollup`, "utf8"))[1]), 0) / 1024;

async function measure(load, app, workers) {
  const began = performance.now();
  const server = await start(app, workers);
  try {
    await once(server.port, CASES.one.requests[0]);
    const result = { start_ms: performance.now() - began, cases: {} };
    for (const [name, one] of shuffled(Object.entries(CASES))) {
      await load.load(server.port, one, connections, warm);
      const pids = tree(server.child.pid);
      const [server0, client0, machine0, clock0] = [used(pids), process.cpuUsage(), machine(), performance.now()];
      const { per_second, count, times } = await load.load(server.port, one, connections, seconds);
      const [server1, client1, machine1, took] = [used(pids), process.cpuUsage(client0), machine(), (performance.now() - clock0) / 1000];
      const [ofServer, ofClient] = [server1 - server0, (client1.user + client1.system) / 1e6];
      const total = (machine1.all - machine0.all) / TICKS;
      // The kernel's work for the network (softirq) belongs to no process, and here it comes from what is measured.
      const beside = (machine1.busy - machine0.busy - (machine1.network - machine0.network)) / TICKS - ofServer - ofClient;
      result.cases[name] = {
        per_second,
        p50_ms: times[Math.floor(times.length * 0.5)],
        p99_ms: times[Math.floor(times.length * 0.99)],
        cpu_us: (ofServer * 1e6) / count,
        server_cores: ofServer / took,
        client_cores: ofClient / took,
        others: Math.max(0, beside) / total,
      };
    }
    result.memory_mb = memory(tree(server.child.pid));
    return result;
  } finally {
    stop(server);
  }
}

const answers = await same();
if (check) {
  rmSync(work, { recursive: true });
  process.exit();
}

const before = await busy();
if (before > 0.1 && !busyIsFine) {
  rmSync(work, { recursive: true });
  console.error(`other programs use ${Math.round(before * 100)}% of the processors: wait, or give --allow-busy`);
  process.exit(1);
}
const load = clients(threads);
const setups = apps.flatMap((app) => WORKERS.map((workers) => ({ app, workers, runs: [] })));
for (let round = 1; round <= rounds; round++) {
  for (const setup of shuffled(setups)) setup.runs.push(await measure(load, setup.app, setup.workers));
  console.log(`measured, ${round} of ${rounds}`);
}
await load.end();
const after = await busy();
const others = five(setups.flatMap((s) => s.runs.flatMap((r) => Object.values(r.cases).map((c) => c.others))));

const version = (name) => JSON.parse(readFileSync(join(here, "node_modules", name, "package.json"), "utf8")).version;
const release = Object.fromEntries(readFileSync("/etc/os-release", "utf8").split("\n").filter(Boolean).map((line) => line.replaceAll('"', "").split("=")));
const git = (...list) => execFileSync("git", ["-C", here, ...list], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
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
  quiet: before <= 0.1 && after <= 0.1 && others.median <= 0.1,
  busy: { before, after, during: others },
  system: { processor: cpus()[0].model, cores: cpus().length, memory_gb: Math.round(totalmem() / 2 ** 30), os: release.PRETTY_NAME, virtual_machine: /hypervisor/.test(readFileSync("/proc/cpuinfo", "utf8")) },
  versions: {
    tanda: tandaVersion, ...source(), node: process.versions.node, nestjs: version("@nestjs/core"), express: version("express"), fastify: version("fastify"),
    "class-validator": version("class-validator"), "class-transformer": version("class-transformer"),
  },
  settings: { rounds, warm, seconds, connections, client_threads: threads, workers: WORKERS },
  cases: Object.fromEntries(Object.entries(CASES).map(([name, { about }]) => [name, about])),
  answers,
  servers: setups.map(({ app, workers, runs }) => ({
    app,
    workers,
    start_ms: five(runs.map((r) => r.start_ms)),
    memory_mb: five(runs.map((r) => r.memory_mb)),
    cases: Object.fromEntries(Object.keys(CASES).map((name) => [name, Object.fromEntries(Object.keys(runs[0].cases[name]).map((key) => [key, five(runs.map((r) => r.cases[name][key]))]))])),
  })),
};
writeFileSync(out, `${JSON.stringify(result, null, 1)}\n`);
rmSync(work, { recursive: true });
console.log(`written: ${out}`);
