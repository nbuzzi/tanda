// Is it the same page? What a framework writes for itself is left out: comments, and attributes with which its script finds things again.
import { parseFragment } from "parse5";

// The names in the second line are how the components of Angular sit on an element: `<tr row>`.
const OWN = /^(data-hk|data-v-.*|data-server-rendered|ng-.*|_ng.*|jsaction|jsshadow|ngh)$/;
const PLACES = new Set(["badge", "card", "row", "top"]);

export function shape(html) {
  const walk = (nodes) => {
    const out = [];
    for (const node of nodes) {
      if (node.nodeName === "#comment") continue;
      if (node.nodeName === "#text") {
        // Neighbours are one text, as in a browser that shows it.
        if (typeof out.at(-1) === "string") out[out.length - 1] += node.value;
        else out.push(node.value);
        continue;
      }
      const attrs = node.attrs.filter((a) => !OWN.test(a.name) && !(PLACES.has(a.name) && a.value === "")).map((a) => [a.name, a.value]);
      out.push([node.nodeName, Object.fromEntries(attrs.sort(([a], [b]) => (a < b ? -1 : 1))), walk(node.childNodes)]);
    }
    // Spaces between elements come from how a template is written.
    return out.filter((x) => typeof x !== "string" || x.trim() !== "");
  };
  return walk(parseFragment(html).childNodes);
}

/** Where the first difference is, or "" */
export function difference(a, b, path = "") {
  if (typeof a === "string" || typeof b === "string" || !a || !b) return a === b ? "" : `${path}: ${JSON.stringify(a)?.slice(0, 200)} and ${JSON.stringify(b)?.slice(0, 200)}`;
  if (a[0] !== b[0] || JSON.stringify(a[1]) !== JSON.stringify(b[1])) return `${path}: <${a[0]} ${JSON.stringify(a[1])}> and <${b[0]} ${JSON.stringify(b[1])}>`;
  return differences(a[2], b[2], `${path}/${a[0]}`);
}
export function differences(a, b, path = "") {
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const found = difference(a[i], b[i], `${path}[${i}]`);
    if (found) return found;
  }
  return "";
}
