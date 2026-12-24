// The gallery of examples. Texts and topics are in src/data/gallery.json, and the programs in the pages, marked with gallery="NAME".
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { stateWords } from "./features.mjs";
import { blocks, branchOf, flag, idOf, outside, programs, runs, value } from "./programs.mjs";

const data = JSON.parse(readFileSync(join(process.cwd(), "src/data/gallery.json"), "utf8"));
const docs = join(process.cwd(), "src/content/docs");

const words = {
  en: { run: "Open in the playground", page: "In its page", needs: { net: "Needs a network", exec: "Starts other programs", env: "Reads variables", windows: "For Windows", linux: "For Linux" } },
  es: { run: "Abrir en el playground", page: "En su página", needs: { net: "Necesita una red", exec: "Inicia otros programas", env: "Lee variables", windows: "Para Windows", linux: "Para Linux" } },
};

/** The marked programs of a language: NAME -> {page, block}. Stops when a mark and the data do not fit each other. */
function marked(lang) {
  const found = new Map();
  const folder = lang === "en" ? docs : join(docs, lang);
  for (const file of readdirSync(folder).filter((name) => /\.mdx?$/.test(name))) {
    const page = file.replace(/\.mdx?$/, "");
    const source = readFileSync(join(folder, file), "utf8");
    const all = blocks(source);
    for (const [i, block] of all.entries()) {
      const name = value(block.meta, "gallery");
      if (!name) continue;
      if (found.has(name)) throw new Error(`the gallery has ${name} twice: ${found.get(name).page} and ${page}`);
      const next = all[i + 1];
      found.set(name, { page, block, output: next?.lang === "text" && flag(next.meta, "output") ? next.text : "", runs: runs(block) && programs(source).some(({ id }) => id === idOf(block.text)) });
    }
  }
  for (const { name, page } of data.items) if (found.get(name)?.page !== page) throw new Error(`gallery.json: ${lang} has no program gallery="${name}" in ${page}`);
  for (const name of found.keys()) if (!data.items.some((item) => item.name === name)) throw new Error(`gallery.json: ${name} is in a page and not here`);
  return found;
}

/** {words, topics: [{id, name}], items: [{name, title, text, topics, code, href, page, note, state}]}. `href` is there when a browser can run it. */
export function gallery(lang) {
  const found = marked(lang);
  const base = lang === "en" ? "" : `/${lang}`;
  return {
    words: words[lang],
    topics: data.topics.map((topic) => ({ id: topic.id, name: topic[lang] })),
    items: data.items.map((item) => {
      const { page, block, runs } = found.get(item.name);
      const id = `${lang === "en" ? "" : `${lang}/`}${page}/${idOf(block.text)}`;
      const need = value(block.meta, "on") ?? outside(block.text)[0];
      return {
        name: item.name,
        title: item[lang].name,
        text: item[lang].text,
        topics: item.topics,
        code: block.text,
        href: runs ? `${base}/playground/#example=${id}` : undefined,
        page: page === "index" ? `${base}/` : `${base}/${page}/`,
        note: runs ? "" : (words[lang].needs[need] ?? ""),
        state: branchOf(block) ? "testing" : "works",
      };
    }),
  };
}

/** The program of a page and what it printed, by its name in the gallery. */
export function example(lang, name) {
  const one = marked(lang).get(name);
  if (!one) throw new Error(`the gallery has no ${name}`);
  return { code: one.block.text, output: one.output };
}

/** The same as Markdown. */
export function galleryText(lang) {
  const { topics, items, words } = gallery(lang);
  return topics
    .map(({ id, name }) => {
      const lines = items.filter((one) => one.topics[0] === id).map(({ title, text, page, note, state }) => `- [${title}](${page}): ${text}${note && ` ${note}.`}${state === "testing" ? ` (${stateWords[lang][state]})` : ""}`);
      return [`**${name}**`, "", ...lines].join("\n");
    })
    .join("\n\n");
}
