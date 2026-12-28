// Every link inside of dist/ has to lead to a page, a file or a heading that is there.
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

const root = fileURLToPath(new URL("../dist/", import.meta.url));
const base = `/${(process.env.BASE_PATH ?? "/").replace(/^\/+|\/+$/g, "")}`.replace(/\/$/, "");
const pages = readdirSync(root, { recursive: true }).filter((file) => file.endsWith(".html"));
const texts = new Map();
const read = (file) => texts.get(file) ?? texts.set(file, readFileSync(file, "utf8")).get(file);
const decode = (text) => text.replaceAll("&amp;", "&").replaceAll("&#38;", "&");

/** A link "Try it" names a program, which has to be in the file that the playground takes it from. */
function hasProgram(name) {
  const [, page, id] = name.match(/^(.*)\/(\w+)$/) ?? [];
  const file = join(root, "playground/programs", `${page}.json`);
  return existsSync(file) && JSON.parse(read(file)).some((program) => program.id === id);
}

const broken = new Map();
for (const page of pages) {
  const from = `${base}/${page.replaceAll("\\", "/").replace(/index\.html$/, "")}`;
  for (const [, raw] of read(join(root, page)).matchAll(/<a\s[^>]*?href="([^"]*)"/g)) {
    if (/^(https?:|mailto:|data:)/.test(raw)) continue;
    const url = new URL(decode(raw), `http://site${from}`);
    let path = decodeURIComponent(url.pathname);
    const say = (what) => broken.set(`${raw}  ${what}`, [...(broken.get(`${raw}  ${what}`) ?? []), from]);
    if (base && !path.startsWith(`${base}/`)) {
      say("is outside of the base path");
      continue;
    }
    let file = join(root, path.slice(base.length));
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
    if (!existsSync(file)) say("is not there");
    else if (url.hash.startsWith("#example=")) hasProgram(url.hash.slice(9)) || say("has no such program");
    else if (url.hash.length > 1 && file.endsWith(".html") && !read(file).includes(` id="${decodeURIComponent(url.hash.slice(1))}"`)) say("has no such heading");
  }
}
for (const [link, from] of broken) console.log(`${link}\n    from ${from.slice(0, 4).join(", ")}${from.length > 4 ? ` and ${from.length - 4} more` : ""}`);
console.log(`links: ${pages.length} pages, ${broken.size} broken`);
// While pages are still being written, ALLOW_BROKEN=1 only shows them.
if (broken.size && !process.env.ALLOW_BROKEN) process.exit(1);
