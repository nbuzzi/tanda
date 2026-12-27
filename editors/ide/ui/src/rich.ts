// The small part of Markdown that the language server writes: paragraphs, code, bold. It makes elements, never HTML, and a link is only its text.
import { h } from "./dom.ts";
import { colors } from "./languages.ts";

/** A text with its colors. `marks` get their own class on top. */
export function painted(text: string, spans: [number, number, string][], marks: [number, number][] = [], mark = "mark-in"): (Node | string)[] {
  const cuts = [...new Set([0, text.length, ...spans.flatMap(([a, b]) => [a, b]), ...marks.flat()])].filter((n) => n >= 0 && n <= text.length).sort((a, b) => a - b);
  const all: (Node | string)[] = [];
  let i = 0;
  for (let n = 0; n + 1 < cuts.length; n++) {
    const [from, to] = [cuts[n], cuts[n + 1]];
    while (i < spans.length && spans[i][1] <= from) i++;
    const ink = spans[i] && spans[i][0] <= from ? spans[i][2] : "";
    const on = marks.some(([a, b]) => a <= from && to <= b);
    const part = text.slice(from, to);
    all.push(ink || on ? h("span", { class: `${ink} ${on ? mark : ""}`.trim() }, part) : part);
  }
  return all;
}

export function rich(text: string): HTMLElement {
  const box = h("div", { class: "rich" });
  text.split(/^```\w*\n?/m).forEach((part, i) => {
    if (i % 2) {
      const code = part.replace(/\n$/, "");
      box.append(h("pre", {}, h("code", {}, ...painted(code, colors(code, "a.tanda")))));
      return;
    }
    for (const paragraph of part.split(/\n\s*\n/)) {
      if (!paragraph.trim()) continue;
      const line = h("p");
      const plain = paragraph.trim().replace(/\[([^\]]+)\]\([^)]*\)/g, "$1");
      for (const piece of plain.split(/(`[^`]+`|\*\*[^*]+\*\*)/)) {
        if (/^`.+`$/s.test(piece)) line.append(h("code", {}, piece.slice(1, -1)));
        else if (/^\*\*.+\*\*$/s.test(piece)) line.append(h("strong", {}, piece.slice(2, -2)));
        else line.append(piece);
      }
      box.append(line);
    }
  });
  return box;
}
