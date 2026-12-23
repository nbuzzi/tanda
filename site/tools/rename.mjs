// usage: node tools/rename.mjs "New Name" [command]
// Changes the name in src/brand.mjs and in every text of the site. The command and the extension only when given.
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import * as brand from "../src/brand.mjs";

const [name, command] = process.argv.slice(2);
if (!name || (command && !/^[a-z][a-z0-9-]*$/.test(command))) {
  console.error('usage: node tools/rename.mjs "New Name" [command]');
  process.exit(2);
}
const root = fileURLToPath(new URL("..", import.meta.url));
const files = [
  "src/brand.mjs",
  "tools/social.html",
  ...["src/content/docs", "src/data", "src/lib"].flatMap((folder) =>
    readdirSync(root + folder, { recursive: true }).filter((file) => /\.(mdx?|json|mjs)$/.test(file)).map((file) => `${folder}/${file}`),
  ),
];
let changed = 0;
for (const file of files) {
  const text = readFileSync(root + file, "utf8");
  let next = text.replaceAll(brand.name, name);
  if (command) {
    next = next
      .replaceAll(brand.extension, `.${command}`)
      // `ail` as a word of its own: the command, and the language of the code blocks.
      .replace(new RegExp(`(?<![\\w./-])${brand.command}(?![\\w-])`, "g"), command);
  }
  if (next !== text) {
    writeFileSync(root + file, next);
    changed++;
  }
}
console.log(`${changed} files changed. Look at the difference, and at tools/social.html, before you keep it.`);
if (command) console.log("The language of the code blocks changed too: give grammar/*.tmLanguage.json, ec.config.mjs and tools/check-examples.mjs the same name.");
