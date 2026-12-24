// The pictures of the IDE and what they show.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const all = JSON.parse(readFileSync(join(process.cwd(), "src/data/shots.json"), "utf8"));

/** All pictures, or those that `only` names: {pick, note, shots: [{name, label, alt, text}]}. */
export const shots = (lang, only) => ({
  pick: { en: "Pick a picture", es: "Elegí una imagen" }[lang],
  note: all.note[lang],
  shots: all.shots.filter(({ name }) => !only || only.includes(name)).map((shot) => ({ name: shot.name, ...shot[lang] })),
});

/** The same as Markdown. The pictures themselves are only for the eyes. */
export const shotsText = (lang, only) => shots(lang, only).shots.map(({ label, text }) => `- ${label}: ${text}`).join("\n");
