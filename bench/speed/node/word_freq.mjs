import { readFileSync } from "node:fs";

const count = new Map();
for (const word of readFileSync("book.txt", "utf8").toLowerCase().trim().split(/\s+/)) {
  count.set(word, (count.get(word) ?? 0) + 1);
}
const top = [...count].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1)).slice(0, 20);
for (const [word, n] of top) console.log(`${word} ${n}`);
