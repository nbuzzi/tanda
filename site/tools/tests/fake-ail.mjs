// Stands in for the compiler. A program says in its first line what should happen: `// print TEXT`, `// cat FILE`, `// refuse CODE`, `// stop CODE`.
import { readFileSync } from "node:fs";

const checking = process.argv[2] === "check";
const [, verb, rest] = readFileSync(0, "utf8").match(/^\/\/ (\w+) ?(.*)/m) ?? [];
if (verb === "refuse") {
  console.error(`${rest} 1:1 refused`);
  process.exit(2);
}
if (checking) process.exit(0);
if (verb === "stop") {
  console.error(`${rest} 1:1 stopped`);
  process.exit(1);
}
if (verb === "print") console.log(rest);
if (verb === "cat") process.stdout.write(readFileSync(rest, "utf8"));
