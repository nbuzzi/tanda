// Tanda beside other languages. The facts are in src/data/languages.json, and the times to start in the measurement of speed.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { version } from "../brand.mjs";
import { feature } from "./features.mjs";
import { number, report } from "./speed.mjs";

const data = JSON.parse(readFileSync(join(process.cwd(), "src/data/languages.json"), "utf8"));
export const marks = { en: { yes: "yes", part: "in part", no: "no" }, es: { yes: "sí", part: "en parte", no: "no" } };
export const { checked, sources } = data;
/** The rows of the front page: where Tanda is ahead, and where it is behind. */
const SHORT = ["types", "undo", "permissions", "data", "windows", "libraries", "own"];

// `until` names a part of Tanda of which a cell says that it does not work yet.
for (const { id, cells } of data.rows) {
  const until = cells?.tanda.until;
  if (until && feature(until, "en").state === "works") throw new Error(`features.json says that ${until} works, and the row ${id} of languages.json says that it does not: write that row again`);
}

/** {languages: [{id, name}], rows: [{id, name, cells: [{mark, text}]}]}. A cell without a mark is a number or its absence. */
export function table(lang, short = false) {
  const start = report("linux", lang).programs.find(({ name }) => name === "start").cells;
  const unknown = lang === "es" ? "sin medir" : "not measured";
  const rows = data.rows.filter(({ id }) => !short || SHORT.includes(id));
  if (short) rows.sort((a, b) => SHORT.indexOf(a.id) - SHORT.indexOf(b.id));
  return {
    languages: data.compared.map(({ id, name }) => ({ id, name })),
    rows: rows.map((row) => ({
      id: row.id,
      name: row[lang],
      cells: data.compared.map(({ id, measured }) => {
        if (row.id === "start") return { text: start[measured] ? `${number(lang, start[measured].wall_ms.median)} ms` : unknown, known: measured in start };
        const { mark, ...cell } = row.cells[id];
        return { mark, text: cell[lang].replace("{version}", version) };
      }),
    })),
  };
}

export function compareText(lang, short) {
  const { languages, rows } = table(lang, short);
  const line = (cells) => `| ${cells.join(" | ")} |`;
  return [
    line(["", ...languages.map(({ name }) => name)]),
    line(["---", ...languages.map(() => "---")]),
    ...rows.map(({ name, cells }) => line([name, ...cells.map(({ mark, text }) => (mark ? `${marks[lang][mark]}. ${text}` : text))])),
  ].join("\n");
}
