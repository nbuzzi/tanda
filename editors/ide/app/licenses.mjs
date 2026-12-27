// Writes bin/LICENSES.txt: Tanda, what is inside of the screen, and every library in Rust that is inside of one of the two programs.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = fileURLToPath(new URL("../../../", import.meta.url));
const triple = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))?.[1] ?? "";

/** @type {Map<string, { name: string, license: string, folder: string }>} */
const found = new Map();
for (const [manifest, first] of [[`${here}Cargo.toml`, "tanda-ide-app"], [`${root}Cargo.toml`, "tanda-cli"]]) {
  const text = execFileSync("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", triple, "--manifest-path", manifest], { encoding: "utf8", maxBuffer: 1 << 28 });
  const { packages, resolve } = JSON.parse(text);
  const nodes = new Map(resolve.nodes.map((/** @type {any} */ node) => [node.id, node]));
  const about = new Map(packages.map((/** @type {any} */ one) => [one.id, one]));
  const todo = [packages.find((/** @type {any} */ one) => one.name === first).id];
  const seen = new Set(todo);
  while (todo.length) {
    const id = todo.pop();
    const one = about.get(id);
    // Without a source it is ours.
    if (one.source) found.set(`${one.name} ${one.version}`, { name: `${one.name} ${one.version}`, license: one.license ?? "see its files", folder: dirname(one.manifest_path) });
    for (const { pkg, dep_kinds } of nodes.get(id).deps) {
      // What only builds or tests the program is not inside of it.
      if (seen.has(pkg) || !dep_kinds.some((/** @type {any} */ { kind }) => kind === null)) continue;
      seen.add(pkg);
      todo.push(pkg);
    }
  }
}

/** The same text once, with the names of all that have it @type {Map<string, string[]>} */
const texts = new Map();
/** @type {string[]} */
const without = [];
for (const { name, license, folder } of [...found.values()].sort((a, b) => a.name.localeCompare(b.name))) {
  const files = readdirSync(folder).filter((file) => /^(licen[cs]e|copying|notice|unlicense)/i.test(file) && existsSync(`${folder}/${file}`));
  const own = files.flatMap((file) => {
    try {
      return [readFileSync(`${folder}/${file}`, "utf8").replaceAll("\r\n", "\n").trim()];
    } catch {
      return []; // a folder with this name
    }
  });
  if (!own.length) without.push(`${name}: ${license}`);
  for (const text of own) texts.set(text, [...(texts.get(text) ?? []), `${name} (${license})`]);
}
const line = `\n\n${"-".repeat(80)}\n\n`;
const all = [
  `The Tanda IDE and the command tanda\n\n${readFileSync(`${root}LICENSE`, "utf8").trim()}`,
  readFileSync(`${here}../ui/dist/LICENSES.txt`, "utf8").trim(),
  ...[...texts].map(([text, names]) => `${names.join("\n")}\n\n${text}`),
  ...(without.length ? [`These have no file with their license in their package. They name it so:\n\n${without.join("\n")}`] : []),
];
writeFileSync(`${here}bin/LICENSES.txt`, `${all.join(line)}\n`);
console.log(`${found.size} libraries in Rust, ${texts.size} texts, ${without.length} only named`);
