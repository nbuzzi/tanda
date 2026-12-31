// The code blocks of the pages: which programs there are, and the files that each one needs. README.md says how blocks are marked.
// Used by tools/check-examples.mjs, by the tests, and by the playground.
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, posix } from "node:path";

/** The code blocks of a page: [{lang, meta, text, line}]. Knows longer fences, ~~~ and indented blocks. */
export function blocks(source) {
  const found = [];
  let open;
  source.split(/\r?\n/).forEach((text, i) => {
    const fence = text.match(/^(\s*)(`{3,}|~{3,})(.*)$/);
    if (open) {
      if (fence && fence[2][0] === open.fence[0] && fence[2].length >= open.fence.length && !fence[3].trim()) {
        found.push({ lang: open.lang, meta: open.meta, line: open.line, text: open.lines.map((line) => line.replace(open.indent, "")).join("\n") });
        open = undefined;
      } else open.lines.push(text);
    } else if (fence && !fence[3].includes("`")) {
      const [, lang = "", meta = ""] = fence[3].trim().match(/^(\S*)\s*(.*)$/);
      open = { indent: new RegExp(`^\\s{0,${fence[1].length}}`), fence: fence[2], lang, meta, line: i + 1, lines: [] };
    }
  });
  return found;
}

export const flag = (meta, name) => new RegExp(`(^|\\s)${name}(?=\\s|$)`).test(meta.replace(/"[^"]*"/g, '""'));
export const value = (meta, name) => meta.match(new RegExp(`(?:^|\\s)${name}=(?:"([^"]*)"|(\\S+))`))?.slice(1).find((v) => v !== undefined);

/** What a program declares that is outside of its project: exec, net, listen, env, lib, window, sound. */
export const outside = (text) =>
  [...text.matchAll(/^\s*needs\b(.*)$/gm)].flatMap(([, rest]) => [...rest.replace(/"[^"]*"/g, "").matchAll(/\b(exec|net|listen|env|lib|window|sound)\b/g)].map(([word]) => word));

/** The file that a block shows, or undefined. */
export const fileOf = ({ lang, meta }) => (lang === "tanda" || ["sh", "bash", "console"].includes(lang) ? undefined : value(meta, "title"));

/** The branch that a program needs, when it uses something that is not in the main version yet. */
export const branchOf = ({ meta }) => value(meta, "branch");

/** What the server keeps for its visitors, and databases: a page in a browser has neither. */
const OF_SERVERS = /\b(oidc_start|oidc_finish|jwt_sign|jwt_check|jwt_from|refresh_start|refresh_next|refresh_end|random_token|random_bytes|password_hash|password_check|hmac_sha256|same_secret|session|session_start|session_end|rate_limit|sqlite|postgres)\(/;

/** The command writes these to standard error, and a page has none: there the lines stand in the output, so the two would not agree. */
const LOGS = /\blog_(debug|info|warn|error)\(/;

/** Can this block run in a browser, as it is? */
export const runs = ({ lang, meta, text }) => lang === "tanda" && !flag(meta, "fragment") && !flag(meta, "check") && !branchOf({ meta }) && outside(text).length === 0 && !OF_SERVERS.test(text) && !LOGS.test(text);

/** A short name for a program that stays when the page around it changes. */
export function idOf(text) {
  let hash = 0x811c9dc5;
  for (const char of text.trim()) hash = Math.imul(hash ^ char.codePointAt(0), 0x01000193) >>> 0;
  return hash.toString(36);
}

/**
 * The programs of a page that run in a browser, with their files as the page has them at that point.
 * @returns {{id: string, line: number, title: string, about: string, mode: "run" | "plan" | "test", source: string, files: {path: string, text: string}[]}[]}
 */
export function programs(page, fixtures) {
  const files = new Map();
  if (fixtures && existsSync(fixtures)) {
    for (const item of readdirSync(fixtures, { recursive: true, withFileTypes: true })) {
      if (!item.isFile()) continue;
      const path = join(item.parentPath, item.name);
      files.set(path.slice(fixtures.length).replace(/\\/g, "/").replace(/^\/+/, ""), readFileSync(path, "utf8"));
    }
  }
  const lines = page.split(/\r?\n/);
  const found = [];
  let last;
  let changed = false;
  const now = () => [...files].map(([path, text]) => ({ path, text })).sort((a, b) => (a.path < b.path ? -1 : 1));
  for (const block of blocks(page)) {
    const title = fileOf(block);
    if (block.lang === "tanda") {
      last = undefined;
      changed = false;
      // For `use`. A name without a folder is only the title of a program.
      const own = value(block.meta, "title");
      if (own?.includes("/")) files.set(posix.normalize(own), `${block.text}\n`);
      if (!runs(block)) continue;
      const mode = flag(block.meta, "test") ? "test" : flag(block.meta, "plan") ? "plan" : "run";
      last = { id: idOf(block.text), line: block.line, ...heading(lines, block.line), mode, source: `${block.text}\n`, files: now() };
      found.push(last);
    } else if (title) {
      files.set(posix.normalize(title), `${block.text}\n`);
      changed = true;
    } else if (block.lang === "text" && flag(block.meta, "output") && last && changed) {
      // The output belongs to the program with the file that was shown after it.
      last.files = now();
      changed = false;
    }
  }
  return found;
}

/** The closest heading above a line, and the part of the page that it is in. */
function heading(lines, line) {
  let fence;
  const above = [];
  for (const text of lines.slice(0, line - 1)) {
    const mark = text.match(/^\s*(`{3,}|~{3,})/)?.[1];
    if (mark) fence = fence ? (mark.startsWith(fence) ? undefined : fence) : mark;
    else if (!fence && /^#{2,3} /.test(text)) above.push(text);
  }
  const clean = (text) => text?.replace(/^#+ /, "").replace(/`/g, "");
  const title = clean(above.at(-1)) ?? "";
  const about = above.at(-1)?.startsWith("### ") ? clean(above.findLast((text) => text.startsWith("## "))) : undefined;
  return { title, about: about ?? "" };
}
