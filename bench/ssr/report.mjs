// Makes Markdown from results.json: node report.mjs [results.json]. With --site, puts the results into the website and writes nothing else.
import { copyFileSync, readFileSync } from "node:fs";

if (process.argv.includes("--site")) {
  copyFileSync(new URL("results.json", import.meta.url), new URL("../../site/src/data/ssr.json", import.meta.url));
  process.exit();
}

const data = JSON.parse(readFileSync(process.argv[2] ?? new URL("results.json", import.meta.url), "utf8"));
if (data.format !== 1) throw new Error(`this program reads format 1, not ${data.format}`);
const NAMES = { tanda: "Tanda", "tanda-views": "Tanda, views", strings: "Node.js by hand", react: "React", preact: "Preact", vue: "Vue", svelte: "Svelte", solid: "Solid", angular: "Angular" };
const number = (x) => (x < 1 ? x.toFixed(3) : x < 10 ? x.toFixed(2) : Math.round(x).toLocaleString("en"));
const { system, versions, settings } = data;

if (!data.quiet) console.log(`**The machine was not quiet:** ${Math.round(data.busy.before * 100)}% of the processors before and ${Math.round(data.busy.after * 100)}% after. Small differences mean nothing.\n`);
console.log(`${data.date}, ${system.processor}, ${system.cores} cores${system.virtual_machine ? " of a virtual machine" : ""}, ${system.memory_gb} GB, ${system.os}. Node.js ${versions.node}, Tanda ${versions.tanda} at ${versions.commit}.`);
console.log(`${settings.runs} processes that make each page and ${settings.serves} that serve it, ${settings.warm} s of warm-up and ${settings.seconds} s that count.\n`);
for (const [page, { about, apps }] of Object.entries(data.pages)) {
  console.log(`## \`${page}\`: ${about}\n`);
  console.log("| | One page, ms | Lowest to highest | Pages per second, 1 connection | 8 connections | First page after the start, ms | Memory, MB |\n| :-- | --: | --: | --: | --: | --: | --: |");
  for (const [app, r] of Object.entries(apps).sort(([, a], [, b]) => a.render_ms.median - b.render_ms.median)) {
    const name = versions[app] && app !== "tanda" ? `${NAMES[app]} ${versions[app]}` : NAMES[app];
    console.log(`| ${name} | ${number(r.render_ms.median)} | ${number(r.render_ms.min)} to ${number(r.render_ms.max)} | ${number(r.per_second_1.median)} | ${number(r.per_second_8.median)} | ${number(r.first_page_ms.median)} | ${number(r.peak_mb.median)} |`);
  }
  console.log();
}
