// The games in examples/games: their source for the pages, and for the pages as Markdown.
import { readFileSync } from "node:fs";
import { join } from "node:path";

export const gameWords = {
  en: { open: "The whole program:", lines: "lines" },
  es: { open: "El programa completo:", lines: "líneas" },
};

/** From the folder of the site and not from this file, which the build puts somewhere else. */
export const gameSource = (name) => readFileSync(join(process.cwd(), "../examples/games", `${name}.tanda`), "utf8").trimEnd();

export const gameText = (name) => ["", `\`\`\`tanda title="examples/games/${name}.tanda"`, gameSource(name), "```", ""];
