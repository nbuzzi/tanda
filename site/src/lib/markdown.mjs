// Pages as plain Markdown, for agents and for "copy page".
import { groups } from "../sidebar.mjs";
import { state } from "./measured.mjs";
import { compareText } from "./compare.mjs";
import { buildsText, feature, featuresText, roadmapText, stateWords } from "./features.mjs";
import { galleryText } from "./gallery.mjs";
import { gameText } from "./games.mjs";
import { shotsText } from "./shots.mjs";
import { modesText, speedText, tallyText } from "./speed.mjs";
import { settle } from "./switch.mjs";

const BASE = (import.meta.env?.BASE_URL ?? "/").replace(/\/$/, "");
export const markdownPath = (id) => `${BASE}/${id === "" ? "index" : id === "es" ? "es/index" : id}.md`;

const attribute = (text, name) => text.match(new RegExp(`\\b${name}=(?:"([^"]*)"|\\{"([^"]*)"\\})`))?.slice(1).find((v) => v !== undefined);

/** Takes the tags of components away and keeps what they say. Code blocks stay as they are. */
export function plain(body) {
  const out = [];
  let fence = "";
  let tag = "";
  for (const line of body.split(/\r?\n/)) {
    const mark = line.match(/^\s*(`{3,}|~{3,})/)?.[1];
    if (fence) {
      if (mark && mark[0] === fence[0] && mark.length >= fence.length && !line.trim().slice(mark.length)) fence = "";
      out.push(line);
      continue;
    }
    if (mark && !tag) {
      fence = mark;
      out.push(line);
      continue;
    }
    if (!tag && /^(import\s.+from\s|import\s+["']|export\s)/.test(line)) continue;
    if (tag || /^\s*<\/?[A-Z]/.test(line)) {
      tag += `${tag && " "}${line.trim()}`;
      // A tag of a component is over when its > comes outside of quotes and braces.
      const bare = tag.replace(/"[^"]*"/g, (s) => "_".repeat(s.length)).replace(/=>/g, "__");
      if (count(bare, "{") > count(bare, "}") || !bare.endsWith(">") && !/>/.test(bare)) continue;
      out.push(...component(tag));
      tag = "";
      continue;
    }
    out.push(inline(line.replace(/\{\/\*.*?\*\/\}/g, "")));
  }
  return `${out.join("\n").replace(/\n{3,}/g, "\n\n").trim()}\n`;
}

/** Signs of a state inside of a line, and the few tags that pages have around text. */
const inline = (line) =>
  line
    .replace(/<State (state|of)="([\w-]+)" lang="(\w+)"( brackets)? \/>/g, (_, how, name, lang, brackets) => {
      const word = `**${stateWords[lang][how === "of" ? feature(name, lang).state : name]}**`;
      return brackets ? `(${word})` : word;
    })
    .replace(/^\s*<\/?(p|figure|figcaption)\b[^>]*>|<\/(p|figcaption)>$/g, "")
    .replaceAll("&ensp;", " ");

const count = (text, letter) => text.split(letter).length - 1;

function component(tag) {
  const measured = tag.match(/<(Benchmarks|Measured)\b/)?.[1];
  if (measured) {
    const [first, rest] = state(attribute(tag, "lang") ?? "en", measured === "Measured");
    return ["", `**${first}** ${rest}`, ""];
  }
  const lang = attribute(tag, "lang") ?? "en";
  const list = tag.match(/only=\{(\[.*?\])\}/);
  const only = list ? JSON.parse(list[1]) : undefined;
  if (tag.startsWith("<Modes")) return ["", modesText(attribute(tag, "of"), lang), ""];
  if (tag.startsWith("<Proof ")) return ["", `### ${attribute(tag, "title")}`, ""];
  if (tag.startsWith("<Speeds")) return ["", `[${lang === "es" ? "Las mediciones" : "The benchmarks"}](${lang === "es" ? "/es" : ""}/benchmarks/)`, ""];
  if (tag.startsWith("<Evidence")) return ["", `[${lang === "es" ? "Las mediciones" : "The benchmarks"}](${lang === "es" ? "/es" : ""}/benchmarks/)`, ""];
  if (tag.startsWith("<Speed")) return ["", speedText(attribute(tag, "of"), lang, only), ""];
  if (tag.startsWith("<Roadmap")) return ["", roadmapText(lang, attribute(tag, "state")), ""];
  if (tag.startsWith("<Game ")) return gameText(attribute(tag, "name"));
  if (tag.startsWith("<Gallery")) return ["", galleryText(lang), ""];
  if (tag.startsWith("<Shots")) return ["", shotsText(lang, only), ""];
  if (/^<Image\b/.test(tag)) return [""];
  if (tag.startsWith("<Versus")) return ["", tallyText(attribute(tag, "of"), lang, attribute(tag, "own")), ""];
  if (tag.startsWith("<Features")) return ["", featuresText(lang, only), ""];
  if (tag.startsWith("<Builds")) return ["", buildsText(lang), ""];
  if (tag.startsWith("<State")) return [inline(tag)];
  if (tag.startsWith("<Steps")) return ["", ...[...tag.matchAll(/title: "([^"]*)", href: "([^"]*)", text: "([^"]*)"/g)].map(([, title, href, text]) => `- [${title}](${href}): ${text}`), ""];
  if (/^<Try\b/.test(tag)) return [""];
  if (tag.startsWith("<Compare")) return ["", compareText(lang, /\bshort\b/.test(tag)), ""];
  if (tag.startsWith("<Needs")) {
    return ["", ...[...tag.matchAll(/word: "([^"]*)", scope: "([^"]*)", means: "([^"]*)"/g)].map(([, word, scope, means]) => `- \`${word}("${scope}")\`: ${means}`), ""];
  }
  const title = attribute(tag, "title") ?? attribute(tag, "label");
  const href = attribute(tag, "href");
  const about = attribute(tag, "description");
  const inner = tag.replace(/<\/?[A-Z](?:"[^"]*"|\{[^}]*\}|[^>"{])*>/g, "").trim();
  const head = href && title ? `- [${title}](${href})${about ? `: ${about}` : ""}` : title ? `**${title}**` : "";
  return ["", ...[head, inner].filter(Boolean), ""];
}

/** The table of the builtins has some HTML for the browser. */
function backticks(_, tag, inner) {
  const text = inner.replace(/<\/?[bi]>/g, "").replace(/&#(\d+);/g, (_, n) => String.fromCharCode(n));
  return tag === "code" ? `\`${text}\`` : text;
}

/** One page, with its title and description in front. */
export function pageText(entry) {
  const { title, description, hero } = entry.data;
  const lead = hero?.tagline ?? description;
  const body = plain(settle(entry.body ?? "")).replace(/^<!--.*-->\n+/gm, "").replace(/<(code|span) id="[^"]*">(.*?)<\/\1>/g, backticks);
  return `# ${hero?.title ?? title}\n\n${lead ? `${lead}\n\n` : ""}${body}`;
}

/** The entries of a language in the order of the sidebar, as [{label, pages: [entry]}]. */
export function inOrder(entries, lang = "en") {
  const at = new Map(entries.map((entry) => [entry.id, entry]));
  const id = (page) => (lang === "en" ? page : page === "index" ? lang : `${lang}/${page}`);
  return groups.map(({ label, pages }) => ({ label, pages: pages.map((page) => at.get(id(page))).filter((entry) => entry && !/(^|\/)playground$/.test(entry.id)) })).filter(({ pages }) => pages.length);
}
