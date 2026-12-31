// The order of the pages. The sidebar, llms.txt and llms-full.txt all come from here.
import { existsSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

export const groups = [
  { label: "Start", es: "Empezar", pages: ["index", "why", "compare", "install", "first-program", "agents"] },
  {
    label: "Build",
    es: "Qué hacer",
    pages: ["tools", "web", "apis", "web-api", "middleware", "services", "validation", "ssr", "views", "forms", "whole-app", "security", "tokens", "signin", "desktop-apps", "games", "games-2d", "games-3d", "godot", "examples"],
  },
  { label: "Deploy", es: "Producción", pages: ["why-api", "deploy", "docker", "wsl", "vps", "aws", "azure", "google-cloud"] },
  { label: "Tools", es: "Herramientas", pages: ["playground", "ide", "vscode", "command", "llvm", "mcp"] },
  {
    label: "Guide",
    es: "Guía",
    pages: ["tour", "types", "functions", "generics", "interfaces", "classes", "shorter", "errors", "files", "programs-and-network", "windows", "data", "databases", "postgres", "migrations", "contracts-and-tests", "cookbook", "build", "from-python", "from-rust"],
  },
  { label: "Reference", es: "Referencia", pages: ["syntax", "type-system", "effects", "builtins", "output", "error-codes", "limits", "grammar"] },
  { label: "Project", es: "Proyecto", pages: ["benchmarks", "design", "status", "roadmap", "faq"] },
];

// From the folder of the site and not from this file, which the build puts somewhere else.
const docs = pathToFileURL(join(process.cwd(), "src/content/docs/"));
export const file = (page, lang = "en") =>
  ["mdx", "md"].map((ext) => new URL(`${lang === "en" ? "" : `${lang}/`}${page}.${ext}`, docs)).find((url) => existsSync(url));

/** For Starlight. A page that nobody has written yet is left out, and so is a group without pages. */
export function sidebar() {
  return groups.flatMap(({ label, es, pages }) => {
    const items = pages.filter((page) => page !== "index" && file(page)).map((slug) => ({ slug }));
    return items.length ? [{ label, translations: { es }, items }] : [];
  });
}
