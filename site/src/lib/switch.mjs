// Parts of pages that depend on the switch in src/brand.mjs, or on the state of a part of Tanda in src/data/features.json. In a page:
//
//   <When open>        only when the repository and the command can be had
//   <When closed>      only before that
//   <When before="sockets">   only until this part works. <When after="sockets"> only from then on
//                      All end with </When>. Each tag has a line for itself, or all of it is in one line
//   <Repo path="bench/speed">text</Repo>     a link into the repository, or only the text
//   <Source file="examples/tickets/app.tanda" part="home" />   a part of a file of the repository, see source.mjs. A line for itself
//
// They are not components: they are gone before the page is read, so the contents of a page never name a heading that is not there.
import { open as isOpen, repo } from "../brand.mjs";
import { feature } from "./features.mjs";
import { source } from "./source.mjs";

const WHEN = '<When (open|closed|(?:before|after)="[\\w-]+")>';
const begins = new RegExp(`^${WHEN}\\s*$`);
const inside = new RegExp(`${WHEN}(.*?)</When>`, "g");

/** @returns {string} The text of a page as visitors get it. */
export function settle(text, open = isOpen, stateOf = (id) => feature(id, "en").state) {
  const shown = (when) => {
    const [, side, id] = when.match(/^(before|after)="(.*)"$/) ?? [];
    return side ? (side === "after") === (stateOf(id) === "works") : (when === "open") === open;
  };
  const lines = [];
  let part;
  let fence = "";
  for (const line of text.split("\n")) {
    const mark = line.match(/^\s*(`{3,}|~{3,})/)?.[1];
    if (mark && (!fence || mark.startsWith(fence))) fence = fence ? "" : mark;
    const begin = fence ? undefined : line.match(begins)?.[1];
    if (begin && part) throw new Error("<When> inside of <When>");
    if (begin) part = begin;
    else if (!fence && /^<\/When>\s*$/.test(line)) part = undefined;
    else if (!part || shown(part)) {
      const [, file, names] = (!fence && line.match(/^<Source file="([^"]+)" part="([^"]+)" \/>\s*$/)) || [];
      lines.push(file ? source(file, names) : line);
    }
  }
  if (part) throw new Error(`<When ${part}> has no end`);
  const one = (_, when, inner) => (shown(when) ? inner : "");
  return lines.join("\n").replace(inside, one).replace(/<Repo(?: path="([^"]*)")?>(.*?)<\/Repo>/g, (_, path, inner) => (open ? `[${inner}](${repo}${path ? `/${path}` : ""})` : inner));
}

/** For Vite, in front of what reads the pages. */
export const switches = () => ({
  name: "tanda-switch",
  enforce: "pre",
  transform: { filter: { id: /\.mdx$/ }, handler: (code) => ({ code: settle(code), map: null }) },
});
