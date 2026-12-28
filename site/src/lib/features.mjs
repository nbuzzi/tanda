// What works, what is being tested and what is planned. All of it comes from src/data/features.json, and no page says it on its own.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const { groups, features, builds } = JSON.parse(readFileSync(join(process.cwd(), "src/data/features.json"), "utf8"));
export const states = ["works", "testing", "planned"];
export const stateWords = {
  en: { works: "works today", testing: "being tested", planned: "planned" },
  es: { works: "ya funciona", testing: "en prueba", planned: "planeado" },
};

for (const { id, state, group, after = [] } of features) {
  if (!states.includes(state)) throw new Error(`features.json: ${id} has the state ${state}`);
  if (!groups.some((g) => g.id === group)) throw new Error(`features.json: ${id} is in no group`);
  for (const other of after) if (!features.some((one) => one.id === other)) throw new Error(`features.json: ${id} comes after ${other}, which is not there`);
}

/** One feature in the words of a language: {id, state, name, text}. */
export function feature(id, lang) {
  const found = features.find((one) => one.id === id);
  if (!found) throw new Error(`there is no feature ${id} in features.json`);
  return { id, state: found.state, ...found[lang] };
}

/** [{id, name, items}] in the order of the file. With `only`, a list of ids, one group without a name. */
export const featureGroups = (lang, only) =>
  only
    ? [{ id: "", name: "", items: only.map((id) => feature(id, lang)) }]
    : groups.map((group) => ({ id: group.id, name: group[lang], items: features.filter((one) => one.group === group.id).map(({ id }) => feature(id, lang)) }));

const afterWords = { en: "After: ", es: "Después de: " };
/** By state and not by group, the closest first: [{state, items}]. `after` names what an item waits for and is not there yet. */
export const roadmap = (lang) =>
  ["testing", "planned", "works"].map((state) => ({
    state,
    items: features
      .filter((one) => one.state === state)
      .map(({ id, after = [] }) => {
        const missing = after.map((other) => feature(other, lang)).filter((one) => one.state !== "works");
        return { ...feature(id, lang), after: missing.length ? `${afterWords[lang]}${missing.map(({ name }) => name).join(", ")}.` : "" };
      }),
  }));

/** What one can make: tools, APIs, apps, games. `page` may not be written yet. */
export const buildList = (lang) => builds.map(({ page, parts, show, ...build }) => ({ page, show, ...build[lang], parts: parts.map((id) => feature(id, lang)) }));

/** The same as Markdown. */
export const featuresText = (lang, only) =>
  featureGroups(lang, only)
    .map(({ name, items }) => [...(name ? [`**${name}**`, ""] : []), ...items.map((one) => `- ${one.name} (${stateWords[lang][one.state]}): ${one.text}`)].join("\n"))
    .join("\n\n");
export const roadmapText = (lang, state) =>
  roadmap(lang)
    .find((part) => part.state === state)
    .items.map(({ name, text, after }) => `- ${name}: ${text}${after && ` ${after}`}`)
    .join("\n");
export const buildsText = (lang) =>
  buildList(lang)
    .map(({ name, text, parts }) => [`**${name}.** ${text}`, "", ...parts.map((one) => `- ${one.name}: ${stateWords[lang][one.state]}`)].join("\n"))
    .join("\n\n");
