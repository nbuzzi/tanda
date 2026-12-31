// Makes Markdown from results.json: node report.mjs [results.json]. With --readme, puts it into README.md and writes nothing else.
import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const NAMES = { tanda: "Tanda", "nest-express": "NestJS, Express", "nest-fastify": "NestJS, Fastify", node: "node:http by hand" };
const number = (x) => (x < 1 ? x.toFixed(3) : x < 10 ? x.toFixed(2) : x < 100 ? x.toFixed(1) : Math.round(x).toLocaleString("en"));
const percent = (x) => `${Math.round(x * 100)}%`;

export function report(data) {
  if (data.format !== 1) throw new Error(`this program reads format 1, not ${data.format}`);
  const { system, versions: v, settings, busy } = data;
  const lines = [];
  if (!data.quiet) lines.push(`**The computer was busy:** other programs used ${percent(busy.during.median)} of its processors while this was measured (middle value; ${percent(busy.during.min)} to ${percent(busy.during.max)}), ${percent(busy.before)} just before and ${percent(busy.after)} just after. Requests per second and times are worse than on a free computer, and small differences mean nothing.`, "");
  lines.push(`${data.date}, ${system.processor}, ${system.cores} cores${system.virtual_machine ? " of a virtual machine" : ""}, ${system.memory_gb} GB, ${system.os}. Tanda ${v.tanda} at ${v.commit}${v.released ? "" : " (not a release)"}, Node.js ${v.node}, NestJS ${v.nestjs}, Express ${v.express}, Fastify ${v.fastify}, class-validator ${v["class-validator"]}.`);
  lines.push(`${settings.rounds} rounds, each with a new process for every row, ${settings.connections} connections that stay open, ${settings.warm} s of warm-up and ${settings.seconds} s that count. Each number is the middle one of the rounds.`);
  for (const [name, about] of Object.entries(data.cases)) {
    lines.push("", `### \`${name}\`: ${about}`, "");
    lines.push("| Server | Workers | Requests per second | Lowest to highest | p50 ms | p99 ms | Processor µs per request | Answer: headers + body, bytes |", "| :-- | --: | --: | --: | --: | --: | --: | --: |");
    for (const s of [...data.servers].sort((a, b) => a.workers - b.workers || b.cases[name].per_second.median - a.cases[name].per_second.median)) {
      const c = s.cases[name];
      const size = data.answers[s.app].cases[name];
      lines.push(`| ${NAMES[s.app]} | ${s.workers} | ${number(c.per_second.median)} | ${number(c.per_second.min)} to ${number(c.per_second.max)} | ${number(c.p50_ms.median)} | ${number(c.p99_ms.median)} | ${number(c.cpu_us.median)} | ${size.header_bytes} + ${size.body_bytes} |`);
    }
  }
  lines.push("", "### The server itself", "", "| Server | Workers | From the start to the first answer, ms | Memory after all cases, MB |", "| :-- | --: | --: | --: |");
  for (const s of data.servers) lines.push(`| ${NAMES[s.app]} | ${s.workers} | ${number(s.start_ms.median)} | ${number(s.memory_mb.median)} |`);
  const apps = Object.keys(data.answers);
  lines.push("", "### Where the answers differ", "", `| Request that all refuse, or may refuse | ${apps.map((a) => NAMES[a]).join(" | ")} |`, `| :-- |${" --: |".repeat(apps.length)}`);
  for (const probe of Object.keys(data.answers[apps[0]].different)) lines.push(`| ${probe} | ${apps.map((a) => data.answers[a].different[probe]).join(" | ")} |`);
  const most = Math.max(...data.servers.flatMap((s) => Object.values(s.cases).map((c) => c.client_cores.median)));
  lines.push("", `The clients used at most ${number(most)} of the ${system.cores} processors (middle value of a row), in ${settings.client_threads} threads.`);
  return `${lines.join("\n")}\n`;
}

/** The README with this report between its two marks */
export function readme(text, data) {
  const [start, end] = ["<!-- results -->\n", "<!-- end -->\n"];
  const [before, rest] = text.split(start);
  return `${before}${start}\n${report(data)}\n${end}${rest.split(end)[1]}`;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const file = process.argv.slice(2).find((a) => a !== "--readme");
  const data = JSON.parse(readFileSync(file ?? new URL("results.json", import.meta.url), "utf8"));
  if (process.argv.includes("--readme")) {
    const path = new URL("README.md", import.meta.url);
    writeFileSync(path, readme(readFileSync(path, "utf8"), data));
  } else process.stdout.write(report(data));
}
