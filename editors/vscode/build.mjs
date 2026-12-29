// Makes dist/: the code in one file, and what belongs to the site, so that the grammar and the logo have one source.
import { build } from "esbuild";
import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";

const root = new URL("../../", import.meta.url);
const here = new URL("./", import.meta.url);
rmSync(new URL("dist", here), { recursive: true, force: true });
mkdirSync(new URL("dist", here));

for (const [name, scope] of [["tanda", "source.tanda"], ["tanda-html", "text.html.tanda"]]) {
  const grammar = readFileSync(new URL(`site/grammar/${name}.tmLanguage.json`, root), "utf8");
  if (JSON.parse(grammar).scopeName !== scope) throw new Error(`the grammar ${name} of the site is not ${scope} any more`);
  writeFileSync(new URL(`dist/${name}.tmLanguage.json`, here), grammar);
}

// The namespace is written again: in the site's file it has a mistake that keeps programs from reading it as a picture.
const logo = readFileSync(new URL("site/public/logo.svg", root), "utf8").replace(/xmlns="[^"]*"/, 'xmlns="http://www.w3.org/2000/svg"');
writeFileSync(new URL("dist/file-light.svg", here), logo);
writeFileSync(new URL("dist/file-dark.svg", here), logo.replace(/stroke="#[0-9a-f]+"/, 'stroke="#83cfa7"'));
copyFileSync(new URL("LICENSE", root), new URL("LICENSE", here));

await build({
  entryPoints: ["src/extension.ts", "src/program.ts", "src/mistakes.ts"],
  absWorkingDir: decodeURIComponent(here.pathname).replace(/^\/(\w:)/, "$1"),
  outdir: "dist",
  bundle: true,
  minify: true,
  platform: "node",
  target: "node20",
  format: "cjs",
  external: ["vscode"],
});
