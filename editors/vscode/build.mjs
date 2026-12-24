// Makes dist/: the code in one file, and what belongs to the site, so that the grammar and the logo have one source.
import { build } from "esbuild";
import { copyFileSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";

const root = new URL("../../", import.meta.url);
const here = new URL("./", import.meta.url);
mkdirSync(new URL("dist", here), { recursive: true });

const grammar = readFileSync(new URL("site/grammar/tanda.tmLanguage.json", root), "utf8");
if (JSON.parse(grammar).scopeName !== "source.tanda") throw new Error("the grammar of the site is not source.tanda any more");
writeFileSync(new URL("dist/tanda.tmLanguage.json", here), grammar);

// The namespace is written again: in the site's file it has a mistake that keeps programs from reading it as a picture.
const logo = readFileSync(new URL("site/public/logo.svg", root), "utf8").replace(/xmlns="[^"]*"/, 'xmlns="http://www.w3.org/2000/svg"');
writeFileSync(new URL("dist/file-light.svg", here), logo);
writeFileSync(new URL("dist/file-dark.svg", here), logo.replace(/stroke="#[0-9a-f]+"/, 'stroke="#83cfa7"'));
copyFileSync(new URL("LICENSE", root), new URL("LICENSE", here));

const { metafile } = await build({
  // The last two only for test/units.mjs
  entryPoints: ["src/extension.ts", "src/program.ts", "src/first.ts"],
  absWorkingDir: decodeURIComponent(here.pathname).replace(/^\/(\w:)/, "$1"),
  outdir: "dist",
  bundle: true,
  minify: true,
  platform: "node",
  target: "node20",
  format: "cjs",
  external: ["vscode"],
  metafile: true,
});

// The licenses of the packages that are now inside of extension.js
const inputs = Object.keys(metafile.inputs).map((path) => /^(.*node_modules\/(?:@[^/]+\/)?[^/]+)\//.exec(path)?.[1]);
const packages = [...new Set(inputs.filter(Boolean))].sort().map((path) => {
  const folder = new URL(`${path}/`, here);
  const { name, version } = JSON.parse(readFileSync(new URL("package.json", folder), "utf8"));
  const file = readdirSync(folder).find((f) => /^licen[cs]e/i.test(f));
  if (!file) throw new Error(`${name} has no license`);
  return `${name} ${version}\n\n${readFileSync(new URL(file, folder), "utf8").trim()}\n`;
});
writeFileSync(new URL("dist/THIRD_PARTY.txt", here), packages.join(`\n${"-".repeat(80)}\n\n`));
