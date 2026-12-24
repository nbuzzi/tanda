// The order of the pages. The sidebar, llms.txt and llms-full.txt all come from here.
import { existsSync } from "node:fs";

export const groups = [
  { label: "Start", es: "Empezar", pages: ["index", "install", "first-program", "why", "agents"] },
  {
    label: "Guide",
    es: "Guía",
    pages: ["tour", "types", "functions", "errors", "files", "programs-and-network", "data", "contracts-and-tests", "cookbook", "from-python", "from-rust"],
  },
  {
    label: "Reference",
    es: "Referencia",
    pages: ["syntax", "type-system", "effects", "builtins", "output", "command", "mcp", "error-codes", "limits", "grammar"],
  },
  { label: "Project", es: "Proyecto", pages: ["benchmarks", "design", "status", "faq"] },
];

const docs = new URL("./content/docs/", import.meta.url);
export const file = (page, lang = "en") =>
  ["mdx", "md"].map((ext) => new URL(`${lang === "en" ? "" : `${lang}/`}${page}.${ext}`, docs)).find((url) => existsSync(url));

/** For Starlight. A page that nobody has written yet is left out, with a warning. */
export function sidebar() {
  return groups.map(({ label, es, pages }) => ({
    label,
    translations: { es },
    // The playground is not in the lists above: it is a tool, and has nothing to read for llms.txt.
    items: [...pages, ...(label === "Start" ? ["playground"] : [])].flatMap((page) => {
      if (page === "index") return [];
      if (!file(page)) {
        console.warn(`[sidebar] ${page} is not written yet`);
        return [];
      }
      return [{ slug: page }];
    }),
  }));
}
