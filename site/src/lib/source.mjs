// <Source file="examples/tickets/app.tanda" part="home, one_ticket" /> in a page: these functions, types or views as they stand in the
// repository, as a block of code. So a page about an example never shows something else than the example.
import { readFileSync } from "node:fs";
import { basename, join } from "node:path";

const cwd = process.cwd();
const root = basename(cwd) === "site" ? join(cwd, "..") : cwd;

/** One part of a program or of a file of views, with the annotations before it. */
export function cut(text, name) {
  const lines = text.replace(/\r/g, "").split("\n");
  const begin = new RegExp(`^(?:fn|struct|enum|@view)\\s+${name}\\b`);
  let from = lines.findIndex((line) => begin.test(line));
  if (from < 0) throw new Error(`there is no ${name}`);
  let to = from;
  if (lines[from].startsWith("@view")) {
    while (to + 1 < lines.length && !/^@(view\b|\*)/.test(lines[to + 1])) to++;
    while (!lines[to].trim()) to--;
  } else if (!/\}\s*$/.test(lines[from])) {
    while (lines[to] !== undefined && !/^\}/.test(lines[to])) to++;
    if (to >= lines.length) throw new Error(`${name} has no end`);
  }
  while (/^(@(?!view|\*)|\/\/\/)/.test(lines[from - 1] ?? "")) from--;
  return lines.slice(from, to + 1).join("\n");
}

export function source(file, parts, read = (path) => readFileSync(join(root, path), "utf8")) {
  const text = read(file);
  const code = parts.split(",").map((name) => cut(text, name.trim())).join("\n\n");
  const [lang, how] = file.endsWith(".html") ? ["html", ""] : ["tanda", " fragment"];
  return `\`\`\`${lang}${how} title="${file.split("/").at(-1)}"\n${code}\n\`\`\``;
}
