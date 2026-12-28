// The programs of the pages, for the playground.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { programs } from "./programs.mjs";

// The build runs in the folder of the site.
const docs = join(process.cwd(), "src/content/docs");
const fixtures = join(process.cwd(), "tools/fixtures");

/** The page `cookbook` or `es/cookbook`: its title and its programs. */
export function pagePrograms(id) {
  const [, es, page] = id.match(/^(?:(es)(?:\/|$))?(.*)$/);
  const path = ["mdx", "md"].map((ext) => join(docs, es ?? "", `${page || "index"}.${ext}`)).find((path) => existsSync(path));
  if (!path) return { title: "", programs: [] };
  const source = readFileSync(path, "utf8");
  const folder = join(fixtures, page || "index");
  return { title: source.match(/^title: *"?(.*?)"?$/m)?.[1] ?? "", programs: programs(source, folder) };
}

/** The menu of the playground: [{label, items: [{name, title}]}]. The first program under each heading stands for it. */
export function menu(lang) {
  const groups = new Map();
  for (const page of ["first-program", "cookbook", "contracts-and-tests"]) {
    const id = lang === "en" ? page : `${lang}/${page}`;
    const { title, programs } = pagePrograms(id);
    const seen = new Set();
    for (const one of programs) {
      if (seen.has(one.title)) continue;
      seen.add(one.title);
      const label = page === "cookbook" && one.about ? one.about : title;
      if (!groups.has(label)) groups.set(label, []);
      groups.get(label).push({ name: `${id}/${one.id}`, title: one.title });
    }
  }
  return [...groups].map(([label, items]) => ({ label, items }));
}

/** What the playground shows first: a change of several files. */
export function first(lang) {
  const id = lang === "en" ? "cookbook" : `${lang}/cookbook`;
  const [program] = pagePrograms(id).programs;
  return { name: `${id}/${program.id}`, program };
}
