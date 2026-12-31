// Puts a measurement of speed into src/data/speed/, where the website reads it. It changes no number and leaves nothing out that is worse.
// usage: node tools/speed.mjs RESULTS NAME     NAME is linux, windows, ... A measurement with the same name is replaced.
//
// RESULTS is what bench/speed/run.py writes, or a table in Markdown of a measurement by hand: the conditions in the first lines, then a
// row for each program with "median / smallest" in milliseconds. The table gets the form of run.py, and says that it was made by hand.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const site = new URL("../", import.meta.url);
const [source, name] = process.argv.slice(2);
const folder = process.env.SPEED_DATA ?? fileURLToPath(new URL("src/data/speed/", site));
const known = JSON.parse(readFileSync(new URL("src/data/languages.json", site), "utf8")).names;
const programs = JSON.parse(readFileSync(new URL("src/data/programs.json", site), "utf8"));

function stop(why) {
  console.error(`stopped, nothing was written: ${why}`);
  process.exit(1);
}
if (!source || !/^[a-z][a-z0-9-]*$/.test(name ?? "")) stop("usage: node tools/speed.mjs RESULTS NAME");

let text;
try {
  text = readFileSync(source, "utf8");
} catch {
  stop(`there is no ${source}`);
}
const results = source.endsWith(".md") ? table(text) : JSON.parse(text);
check(results);
mkdirSync(folder, { recursive: true });
writeFileSync(join(folder, `${name}.json`), `${JSON.stringify(results, null, 1)}\n`);
console.log(`${results.programs.length} programs of ${results.date}${results.preliminary === false ? "" : ", preliminary: the site says so"}`);

function amount(value, what) {
  if (!Number.isFinite(value) || value < 0) stop(`${what} is ${value}, and not a number`);
}

/** Only what the site can show with its conditions. */
function check(all) {
  if (all.format !== 1) stop(`this program reads format 1, not ${all.format}`);
  if (!/^\d{4}-\d\d-\d\d$/.test(all.date)) stop("it has no date");
  for (const key of ["processor", "cores", "memory_gb", "os"]) if (!all.system?.[key]) stop(`the system has no ${key}`);
  if (typeof all.quiet !== "boolean") stop("it does not say if the machine was quiet");
  for (const key of ["others_before", "others_during"]) amount(all.load?.[key], `load ${key}`);
  const languages = new Set((all.programs ?? []).flatMap((program) => Object.keys(program.languages)));
  if (!languages.has("tanda") || languages.size < 2) stop("it does not compare Tanda with another language");
  for (const language of languages) {
    if (!known[language]) stop(`the site does not know the language ${language}: add it to src/data/languages.json`);
    if (!all.versions?.[language]) stop(`${language} has no version`);
  }
  for (const program of all.programs) {
    const words = programs[program.name];
    if (!words?.es) stop(`there is no Spanish text for ${program.name}: add it to src/data/programs.json`);
    if (words.en !== program.about) stop(`${program.name} is "${program.about}" now: change both texts in src/data/programs.json`);
    if (words.group !== program.group) stop(`${program.name} is in the group ${program.group} now`);
    for (const [language, cell] of Object.entries(program.languages)) {
      if ("error" in cell) continue;
      amount(cell.runs, `${program.name} ${language} runs`);
      amount(cell.wall_ms?.median, `${program.name} ${language} wall_ms.median`);
      for (const key of ["min", "q1", "q3", "max"]) if (key in cell.wall_ms) amount(cell.wall_ms[key], `${program.name} ${language} wall_ms.${key}`);
      if ("first_ms" in cell) amount(cell.first_ms?.median, `${program.name} ${language} first_ms.median`);
      if ("peak_mb" in cell) amount(cell.peak_mb, `${program.name} ${language} peak_mb`);
    }
  }
}

function table(markdown) {
  const lines = markdown.split(/\r?\n/).filter(Boolean);
  const about = lines.filter((line) => !line.startsWith("|")).join(" ");
  const find = (what, pattern) => about.match(pattern)?.slice(1) ?? stop(`the text above the table does not say the ${what}`);
  const [os, processor, cores, memory] = find("system", /^(.+?), (.+?), (\d+) cores, ([\d.]+) GB/);
  const [python] = find("version of Python", /Python ([\d.]+\d)/);
  const [node] = find("version of Node.js", /Node\.js ([\d.]+\d)/);
  const [rust] = find("version of Rust", /rustc ([\d.]+\d)/);
  const [commit] = find("commit", /Commit ([0-9a-f]+)/);
  const [date] = find("date", /(\d{4}-\d\d-\d\d)/);
  const [runs] = find("runs", /of (\d+) runs/);
  const [before, during] = find("load", /used ([\d.]+) % of the processor before and ([\d.]+) % after/).map((n) => Math.round(Number(n) * 10) / 1000);
  const cells = (line) => line.split("|").slice(1, -1).map((cell) => cell.trim());
  const [head, , ...rows] = lines.filter((line) => line.startsWith("|")).map(cells);
  const languages = head.slice(1).map((language) => language.replace(" --", "-"));
  return {
    format: 1,
    by_hand: true,
    preliminary: true,
    quiet: Math.max(before, during) < 0.1,
    date,
    commit,
    system: { processor, cores: Number(cores), memory_gb: Number(memory), os, virtual_machine: false },
    load: { others_before: before, others_during: during },
    versions: { tanda: "0.2.0", "tanda-native": "0.2.0", python, node, rust },
    settings: { runs: Number(runs), least_runs: Number(runs), warm_up_runs: 1 },
    programs: rows.map(([name, ...times]) => ({
      name,
      group: programs[name]?.group ?? stop(`there is no program ${name} in src/data/programs.json`),
      about: programs[name].en,
      languages: Object.fromEntries(
        times.map((cell, i) => {
          const [median, min] = cell.split("/").map(Number);
          return [languages[i], { runs: Number(runs), wall_ms: { median, min } }];
        }),
      ),
    })),
  };
}
