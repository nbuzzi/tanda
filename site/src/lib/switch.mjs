// Parts of pages that depend on the switch in src/brand.mjs. In a page:
//
//   <When open>        only when the repository and the command can be had
//   <When closed>      only before that. Both end with </When>. Each tag has a line for itself, or all of it is in one line
//   <Repo path="bench/speed">text</Repo>     a link into the repository, or only the text
//
// They are not components: they are gone before the page is read, so the contents of a page never name a heading that is not there.
import { open as isOpen, repo } from "../brand.mjs";

/** @returns {string} The text of a page as visitors get it. */
export function settle(text, open = isOpen) {
  const lines = [];
  let part;
  let fence = "";
  for (const line of text.split("\n")) {
    const mark = line.match(/^\s*(`{3,}|~{3,})/)?.[1];
    if (mark && (!fence || mark.startsWith(fence))) fence = fence ? "" : mark;
    const begin = fence ? undefined : line.match(/^<When (open|closed)>\s*$/)?.[1];
    if (begin && part) throw new Error("<When> inside of <When>");
    if (begin) part = begin;
    else if (!fence && /^<\/When>\s*$/.test(line)) part = undefined;
    else if (!part || (part === "open") === open) lines.push(line);
  }
  if (part) throw new Error(`<When ${part}> has no end`);
  const one = (_, when, inner) => ((when === "open") === open ? inner : "");
  return lines.join("\n").replace(/<When (open|closed)>(.*?)<\/When>/g, one).replace(/<Repo(?: path="([^"]*)")?>(.*?)<\/Repo>/g, (_, path, inner) => (open ? `[${inner}](${repo}${path ? `/${path}` : ""})` : inner));
}

/** For Vite, in front of what reads the pages. */
export const switches = () => ({
  name: "tanda-switch",
  enforce: "pre",
  transform: { filter: { id: /\.mdx$/ }, handler: (code) => ({ code: settle(code), map: null }) },
});
