// Differences: reads the unified form of the engine, makes two sides from it, and writes the changes that a person chose into a text.
import { presentableDiff } from "@codemirror/merge";

export interface Piece {
  /** " " stays, "-" goes, "+" comes */
  sign: " " | "-" | "+";
  text: string;
  /** This line ends the file, without an end of line. */
  open?: boolean;
}
export interface Hunk {
  from: number;
  to: number;
  pieces: Piece[];
}
/** One line of the screen. `marks`: what is different inside of it */
export interface Row {
  old?: { number: number; text: string; marks: [number, number][]; gone: boolean };
  now?: { number: number; text: string; marks: [number, number][]; came: boolean };
}

export function hunks(diff: string): Hunk[] {
  const all: Hunk[] = [];
  let now: Hunk | undefined;
  let [olds, news] = [0, 0];
  for (const line of diff.split("\n")) {
    const head = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(line);
    if (olds <= 0 && news <= 0 && head) {
      all.push((now = { from: Number(head[1]), to: Number(head[3]), pieces: [] }));
      [olds, news] = [Number(head[2] ?? 1), Number(head[4] ?? 1)];
    } else if (now && line.startsWith("\\")) {
      const last = now.pieces.at(-1);
      if (last) last.open = true;
    } else if (now && (olds > 0 || news > 0)) {
      const sign = (line[0] ?? " ") as Piece["sign"];
      if (sign !== "+") olds--;
      if (sign !== "-") news--;
      now.pieces.push({ sign, text: line.slice(1) });
    }
  }
  return all;
}

/** Two sides: what goes and what comes in the same place stand beside each other. */
export function rows(hunk: Hunk): Row[] {
  const all: Row[] = [];
  let [a, b] = [Math.max(1, hunk.from), Math.max(1, hunk.to)];
  let gone: string[] = [];
  let came: string[] = [];
  const flush = () => {
    for (let i = 0; i < Math.max(gone.length, came.length); i++) {
      const [x, y] = [gone[i], came[i]];
      const row: Row = {};
      if (x !== undefined) row.old = { number: a++, text: x, marks: [], gone: true };
      if (y !== undefined) row.now = { number: b++, text: y, marks: [], came: true };
      if (row.old && row.now && x.length < 2000 && y.length < 2000) {
        const parts = presentableDiff(x, y, { scanLimit: 200 });
        // Lines with nothing in common are read better without marks.
        const same = x.length - parts.reduce((n, part) => n + part.toA - part.fromA, 0);
        if (same * 3 >= Math.max(x.length, y.length)) {
          row.old.marks = whole(x, parts.map((p) => [p.fromA, p.toA]));
          row.now.marks = whole(y, parts.map((p) => [p.fromB, p.toB]));
        }
      }
      all.push(row);
    }
    [gone, came] = [[], []];
  };
  for (const { sign, text } of hunk.pieces) {
    const shown = text.replace(/\r$/, "");
    if (sign === "-") gone.push(shown);
    else if (sign === "+") came.push(shown);
    else {
      flush();
      all.push({ old: { number: a++, text: shown, marks: [], gone: false }, now: { number: b++, text: shown, marks: [], came: false } });
    }
  }
  flush();
  return all;
}

/** The text after the change, or null when the text is not the one that the change was made from. */
export function patched(text: string, all: Hunk[]): string | null {
  const lines = text.match(/[^\n]*\n|[^\n]+$/g) ?? [];
  const out: string[] = [];
  let at = 0;
  for (const { from, pieces } of all) {
    const removes = pieces.some((piece) => piece.sign !== "+");
    const start = removes ? from - 1 : from;
    if (start < at || start > lines.length) return null;
    while (at < start) out.push(lines[at++]);
    for (const { sign, text: part, open } of pieces) {
      if (sign === "+") {
        out.push(open ? part : `${part}\n`);
        continue;
      }
      const line = lines[at++];
      if (line !== (open ? part : `${part}\n`)) return null;
      if (sign === " ") out.push(line);
    }
  }
  while (at < lines.length) out.push(lines[at++]);
  return out.join("");
}

/** Marks that end where words and numbers end: 8080 → 9000 and not 808 → 900 */
function whole(text: string, marks: [number, number][]) {
  const word = (at: number) => /[\p{L}\p{N}_]/u.test(text[at] ?? "");
  const all: [number, number][] = [];
  for (let [from, to] of marks) {
    if (from === to) continue;
    while (from > 0 && word(from) && word(from - 1)) from--;
    while (to < text.length && word(to) && word(to - 1)) to++;
    const last = all.at(-1);
    if (last && from <= last[1]) last[1] = Math.max(last[1], to);
    else all.push([from, to]);
  }
  return all;
}
