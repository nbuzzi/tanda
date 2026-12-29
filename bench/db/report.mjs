// Makes Markdown from results.json: node report.mjs [results.json]. With --site, puts the results into the website and writes nothing else.
import { copyFileSync, readFileSync } from "node:fs";

if (process.argv.includes("--site")) {
  copyFileSync(new URL("results.json", import.meta.url), new URL("../../site/src/data/db.json", import.meta.url));
  process.exit();
}
const data = JSON.parse(readFileSync(process.argv[2] ?? new URL("results.json", import.meta.url), "utf8"));
if (data.format !== 1) throw new Error(`this program reads format 1, not ${data.format}`);
const NAMES = { tanda: "Tanda", dapper: "Dapper", adonet: "ADO.NET by hand", drizzle: "Drizzle", sqlx: "sqlx" };
const number = (x) => (x < 10 ? x.toFixed(1) : Math.round(x).toLocaleString("en"));
const { system, versions, settings } = data;
if (!data.quiet) console.log(`**The machine was not quiet:** ${Math.round(data.busy.before * 100)}% of the processors before and ${Math.round(data.busy.after * 100)}% after. Small differences mean nothing.\n`);
console.log(`${data.date}, ${system.processor}, ${system.cores} cores${system.virtual_machine ? " of a virtual machine" : ""}, ${system.memory_gb} GB, ${system.os}.`);
console.log(Object.entries(versions).filter(([, v]) => v).map(([k, v]) => `${k} ${v}`).join(", ") + ".");
console.log(`Median of ${settings.runs} processes, lowest and highest in brackets, ${settings.warm} s of warm-up and ${settings.seconds} s that count. Microseconds, less is better.\n`);
for (const [database, cases] of Object.entries(data.databases)) {
  const apps = Object.keys(Object.values(cases)[0]);
  console.log(`## ${database}\n\n| | ${apps.map((a) => NAMES[a]).join(" | ")} |\n| :-- |${" --: |".repeat(apps.length)}`);
  for (const [name, row] of Object.entries(cases)) {
    console.log(`| ${data.cases[name] ?? "A new process that reads one row"} | ${apps.map((a) => `${number(row[a].median)} (${number(row[a].min)}–${number(row[a].max)})`).join(" | ")} |`);
  }
  console.log();
}
