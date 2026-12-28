// How much of a text a page shows. A line of a million letters, or a hundred thousand files, would stop the browser and not only the program.

const LETTERS = 100_000;
const LINE = 4_000;

/** @returns {{shown: string, left: number}} What fits, and how many letters are missing from it. */
export function clip(all, letters = LETTERS) {
  let left = Math.max(0, all.length - letters);
  const shown = all
    .slice(0, letters)
    .split("\n")
    .map((line) => {
      if (line.length <= LINE) return line;
      left += line.length - LINE;
      return `${line.slice(0, LINE)} ...`;
    })
    .join("\n");
  return { shown, left };
}
