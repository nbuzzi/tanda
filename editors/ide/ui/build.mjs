// Makes dist/: ide.js, the whole screen in one module; ide.css, the fonts of the brand for the page around it; wire.js; LICENSES.txt of all that is
// inside of them; and the page of the tests.
import { build } from "esbuild";
import { readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
rmSync(new URL("dist", import.meta.url), { recursive: true, force: true });

/**
 * xterm.js writes its styles as <style> elements and as style="" attributes. A strict content policy blocks both, and allows style sheets and
 * properties that are set from code. So its few places are changed here. When a new version has more or fewer of them, the build ends with an error.
 * @type {import("esbuild").Plugin}
 */
const terminal = {
  name: "terminal",
  setup(make) {
    make.onLoad({ filter: /@xterm[\\/]xterm[\\/]lib[\\/]xterm\.mjs$/ }, ({ path }) => {
      let text = readFileSync(path, "utf8");
      const change = (/** @type {RegExp} */ what, /** @type {string} */ to, /** @type {number} */ times) => {
        let found = 0;
        text = text.replace(what, (...all) => (found++, to.replace("$1", all[1])));
        if (found !== times) throw new Error(`xterm.js has ${found} places for ${what} and not ${times}: look at build.mjs`);
      };
      change(/[\w$.]+\.createElement\("style"\)/g, "tandaStyle()", 3);
      change(/([\w$]+)\.setAttribute\("style",/g, "tandaSet($1,", 1);
      return { contents: `import { style as tandaStyle, set as tandaSet } from ${JSON.stringify(`${here}src/sheets.js`)};\n${text}`, loader: "js" };
    });
  },
};

/** @type {import("esbuild").BuildOptions} */
const all = { absWorkingDir: here, bundle: true, format: "esm", target: "es2022", loader: { ".css": "text" }, logLevel: "warning", plugins: [terminal], legalComments: "eof" };
const screen = await build({ ...all, metafile: true, entryPoints: { ide: "src/ide.ts", wire: "src/wire.js" }, outdir: "dist", minify: true });
const fonts = await build({ absWorkingDir: here, bundle: true, minify: true, metafile: true, logLevel: "warning", entryPoints: { ide: "src/fonts.css" }, loader: { ".woff2": "dataurl" }, outdir: "dist", legalComments: "none" });
await build({ ...all, entryPoints: { page: "dev/page.js" }, outdir: "dist/dev" });

const packages = new Set([...Object.keys(screen.metafile.inputs), ...Object.keys(fonts.metafile.inputs)].flatMap((path) => /node_modules\/((?:@[^/]+\/)?[^/]+)\//.exec(path)?.[1] ?? []));
const licenses = [...packages].sort().map((name) => {
  const folder = `${here}node_modules/${name}/`;
  const file = readdirSync(folder).find((one) => /^licen[cs]e/i.test(one));
  if (!file) throw new Error(`${name} has no license file`);
  return `${name} ${JSON.parse(readFileSync(`${folder}package.json`, "utf8")).version}\n\n${readFileSync(folder + file, "utf8").trim()}\n`;
});
writeFileSync(`${here}dist/LICENSES.txt`, licenses.join(`\n${"-".repeat(80)}\n\n`));
