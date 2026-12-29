// Measures how long the same work with a database takes: node run.mjs [--check] ... The README says what is measured and how.
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { cpus, tmpdir, totalmem } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const args = process.argv.slice(2);
const flag = (name) => args.includes(name) && args.splice(args.indexOf(name), 1).length > 0;
const value = (name, usual) => (args.includes(name) ? args.splice(args.indexOf(name), 2)[1] : usual);
const checkOnly = flag("--check");
const busyIsFine = flag("--allow-busy");
const tanda = resolve(value("--tanda", join(here, "../../target/release/tanda")));
const out = value("--out", join(here, "results.json"));
const [runs, starts, warm, seconds] = [["--runs", 3], ["--starts", 10], ["--warm", 2], ["--seconds", 1]].map(([name, usual]) => Number(value(name, usual)));
const CASES = {
  one: "One row by its key, into a model with 9 fields",
  value: "One number",
  list: "100 rows into models",
  all: "10,000 rows into models",
  in: "20 rows by a list of keys",
  many: "A row and its 3 comments, two statements",
  insert: "1,000 new rows in a transaction",
};
const cases = value("--cases", Object.keys(CASES).join(",")).split(",");
const databases = value("--databases", process.env.TANDA_TEST_POSTGRES ? "sqlite,postgres" : "sqlite").split(",");
const APPS = ["tanda", "dapper", "adonet", "drizzle", "sqlx"];
const apps = value("--only", APPS.join(",")).split(",");
if (args.length) {
  console.error("usage: node run.mjs [--tanda PATH] [--check] [--only a,b] [--databases a,b] [--cases a,b] [--runs N] [--starts N] [--warm S] [--seconds S] [--allow-busy] [--out FILE]");
  process.exit(2);
}

const work = mkdtempSync(join(tmpdir(), "tanda-db-"));
for (const file of ["db.tanda", "setup.tanda", "data.sql"]) copyFileSync(join(here, file), join(work, file));
const env = { PATH: process.env.PATH, HOME: process.env.HOME, NODE_ENV: "production", DOTNET_NOLOGO: "1" };
if (databases.includes("postgres")) {
  if (!process.env.TANDA_TEST_POSTGRES) throw new Error("no PostgreSQL: python3 ../../tools/postgres.py node run.mjs");
  const url = new URL(process.env.TANDA_TEST_POSTGRES);
  // Nobody encrypts, because everything stays on this computer.
  env.BENCH_POSTGRES = `${url}?sslmode=disable`;
  // Npgsql prepares statements by itself only when it is asked to, and is faster then.
  env.BENCH_NPGSQL = `Host=${url.hostname};Port=${url.port};Username=${url.username};Password='${decodeURIComponent(url.password)}';Database=${url.pathname.slice(1)};SSL Mode=Disable;Max Auto Prepare=50;Auto Prepare Min Usages=2`;
}

const dll = join(here, "dapper/bin/Release/net10.0/Bench.dll");
const command = (app, ...rest) =>
  ({
    tanda: () => [tanda, "db.tanda", "--allow-net=localhost,127.0.0.1", "--allow-env=BENCH_POSTGRES", "--seconds", "0", "--", ...rest],
    dapper: () => ["dotnet", dll, "dapper", ...rest],
    adonet: () => ["dotnet", dll, "adonet", ...rest],
    drizzle: () => [process.execPath, join(here, "drizzle/bench.mjs"), ...rest],
    sqlx: () => [join(here, "sqlx/target/release/bench-db-sqlx"), ...rest],
  })[app]();
function run([program, ...list]) {
  const done = spawnSync(program, list, { cwd: work, env, encoding: "utf8", maxBuffer: 1 << 26 });
  if (done.status !== 0) throw new Error(`${program} ${list.join(" ")}\n${done.error ?? ""}${done.stdout}${done.stderr}`);
  return done.stdout.trim();
}

const numbers = (all) => {
  const sorted = [...all].sort((a, b) => a - b);
  const middle = sorted.length / 2;
  const round = (x) => Number(x.toPrecision(4));
  return { median: round(sorted.length % 2 ? sorted[Math.floor(middle)] : (sorted[middle - 1] + sorted[middle]) / 2), min: round(sorted[0]), max: round(sorted.at(-1)) };
};
const shuffled = (list) => list.map((x) => [Math.random(), x]).sort(([a], [b]) => a - b).map(([, x]) => x);

/** How much of all processors is in use, from 0 to 1 */
async function busy(ms = 2000) {
  const look = () => readFileSync("/proc/stat", "utf8").split("\n")[0].trim().split(/\s+/).slice(1).map(Number);
  const a = look();
  await new Promise((done) => setTimeout(done, ms));
  const b = look();
  const all = b.reduce((sum, x, i) => sum + x - a[i], 0);
  return Number((1 - (b[3] + b[4] - a[3] - a[4]) / all).toFixed(3));
}

try {
  for (const database of databases) {
    run([tanda, "setup.tanda", "--allow-net=localhost,127.0.0.1", "--allow-env=BENCH_POSTGRES", "--seconds", "0", "--", database]);
    const seen = apps.map((app) => [app, run(command(app, database, "check"))]);
    if (new Set(seen.map(([, text]) => text)).size > 1) throw new Error(`not everybody reads the same from ${database}:\n${seen.map((s) => s.join(": ")).join("\n")}`);
    console.log(`${database}: ${apps.length} programs read the same: ${seen[0][1]}`);
  }
  if (!checkOnly) {
    const before = await busy();
    if (before > 0.1 && !busyIsFine) throw new Error(`other programs use ${Math.round(before * 100)}% of the processors: wait, or --allow-busy`);
    const results = {};
    const note = (database, name, app, x) => ((results[database] ??= {})[name] ??= {})[app] = [...(results[database][name][app] ?? []), x];
    for (let round = 0; round < runs; round++) {
      for (const [database, name, app] of shuffled(databases.flatMap((d) => cases.flatMap((c) => apps.map((a) => [d, c, a]))))) {
        const { us, rows } = JSON.parse(run(command(app, database, name, String(warm), String(seconds))));
        const wanted = { one: 1, value: 1, list: 100, all: 10_000, in: 20, many: 4, insert: 1000 }[name];
        if (rows !== wanted) throw new Error(`${app} saw ${rows} rows and not ${wanted}: ${database} ${name}`);
        note(database, name, app, us);
      }
      console.log(`round ${round + 1} of ${runs}`);
    }
    for (let i = 0; i < starts; i++) {
      for (const [database, app] of shuffled(databases.flatMap((d) => apps.map((a) => [d, a])))) {
        const from = performance.now();
        run(command(app, database, "first"));
        note(database, "first", app, (performance.now() - from) * 1000);
      }
    }
    const after = await busy();
    const git = (...a) => execFileSync("git", a, { cwd: here, encoding: "utf8" }).trim();
    const os = Object.fromEntries(readFileSync("/etc/os-release", "utf8").split("\n").filter(Boolean).map((l) => l.split(/=(.*)/).slice(0, 2).map((x) => x.replace(/^"|"$/g, ""))));
    const npm = (name) => JSON.parse(readFileSync(join(here, `drizzle/node_modules/${name}/package.json`), "utf8")).version;
    const nuget = JSON.parse(readFileSync(join(here, "dapper/bin/Release/net10.0/Bench.deps.json"), "utf8")).libraries;
    const of = (name) => Object.keys(nuget).find((k) => k.startsWith(`${name}/`))?.split("/")[1];
    const crate = readFileSync(join(here, "sqlx/Cargo.lock"), "utf8").match(/name = "sqlx"\nversion = "([^"]+)"/)[1];
    const data = {
      format: 1, date: new Date().toISOString().slice(0, 10), quiet: before <= 0.1 && after <= 0.1, busy: { before, after },
      system: { processor: cpus()[0].model, cores: cpus().length, memory_gb: Math.round(totalmem() / 2 ** 30), os: os.PRETTY_NAME, virtual_machine: /hypervisor/.test(readFileSync("/proc/cpuinfo", "utf8")) },
      versions: {
        tanda: execFileSync(tanda, ["--version"], { encoding: "utf8" }).trim().replace(/^tanda /, ""), commit: git("rev-parse", "--short", "HEAD"),
        dotnet: execFileSync("dotnet", ["--version"], { encoding: "utf8" }).trim(), dapper: of("Dapper"), npgsql: of("Npgsql"), sqlite_dotnet: of("Microsoft.Data.Sqlite"),
        node: process.versions.node, drizzle: npm("drizzle-orm"), pg: npm("pg"), better_sqlite3: npm("better-sqlite3"), sqlx: crate,
        postgres: databases.includes("postgres") ? execFileSync("psql", [process.env.TANDA_TEST_POSTGRES, "-Atc", "show server_version"], { encoding: "utf8" }).trim().split(" ")[0] : undefined,
      },
      settings: { runs, starts, warm, seconds }, cases: Object.fromEntries(cases.map((c) => [c, CASES[c]])),
      databases: Object.fromEntries(databases.map((d) => [d, results[d]]).map(([d, byCase]) => [d, Object.fromEntries([...cases, "first"].map((c) => [c, Object.fromEntries(apps.map((a) => [a, numbers(byCase[c][a])]))]))])),
    };
    writeFileSync(out, `${JSON.stringify(data, null, 1)}\n`);
    console.log(`${out}: ${data.quiet ? "" : "the machine was not quiet, "}node report.mjs shows it`);
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
