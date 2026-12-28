// Builds each framework with its own compiler for the server and for production, into dist/NAME.cjs.
import { createRequire } from "node:module";
import { mkdirSync, readFileSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { transformAsync } from "@babel/core";
import { build } from "esbuild";
import { compile as svelte } from "svelte/compiler";
import * as sfc from "vue/compiler-sfc";

const here = fileURLToPath(new URL(".", import.meta.url));
const require = createRequire(import.meta.url);
const text = (path) => readFileSync(path, "utf8");
const on = (filter, load) => ({ name: String(filter), setup: (b) => b.onLoad({ filter }, ({ path }) => load(path)) });

const vue = on(/\.vue$/, (path) => {
  const { descriptor, errors } = sfc.parse(text(path), { filename: path });
  if (errors.length) throw errors[0];
  const id = basename(path);
  // The template becomes functions that write text, as Vite does it for the server.
  const done = sfc.compileScript(descriptor, { id, isProd: true, inlineTemplate: true, templateOptions: { ssr: true, ssrCssVars: [] } });
  return { contents: done.content, loader: "js" };
});
const forSvelte = on(/\.svelte$/, (path) => ({ contents: svelte(text(path), { filename: path, generate: "server", dev: false }).js.code, loader: "js" }));
const solid = on(/solid\.jsx$/, async (path) => {
  const presets = [[require.resolve("babel-preset-solid"), { generate: "ssr", hydratable: false }]];
  return { contents: (await transformAsync(text(path), { filename: path, presets, configFile: false, babelrc: false })).code, loader: "js" };
});

/** Angular: its compiler for the page, and its linker for the packages, so that nothing is compiled while it runs. */
async function angular() {
  const ng = await import("@angular/compiler-cli");
  // The linker wants Babel 8, and Solid Babel 7.
  const babel8 = await import("babel8");
  const { default: linker } = await import("@angular/compiler-cli/linker/babel");
  const options = {
    target: 9, module: 99, moduleResolution: 100, strict: true, skipLibCheck: true, outDir: join(here, "dist/angular"), rootDir: join(here, "apps"),
    strictTemplates: true, compilationMode: "full", noEmitHelpers: false, types: [],
  };
  const host = ng.createCompilerHost({ options });
  const program = ng.createProgram({ rootNames: [join(here, "apps/angular.ts")], options, host });
  await program.loadNgStructureAsync();
  const wrong = [...program.getTsOptionDiagnostics(), ...program.getTsSyntacticDiagnostics(), ...program.getTsSemanticDiagnostics(), ...program.getNgStructuralDiagnostics(), ...program.getNgSemanticDiagnostics()];
  if (wrong.length) throw new Error(ng.formatDiagnostics(wrong));
  program.emit();
  return on(/@angular[\\/].*\.mjs$/, async (path) => {
    const code = text(path);
    if (!code.includes("ɵɵngDeclare")) return { contents: code, loader: "js" };
    const out = await babel8.transformAsync(code, { filename: path, plugins: [[linker, { linkerJitMode: false }]], configFile: false, babelrc: false, compact: false });
    return { contents: out.code, loader: "js" };
  });
}

const APPS = {
  strings: () => ({ entry: "apps/strings.js" }),
  react: () => ({ entry: "apps/react.jsx", jsx: "react" }),
  preact: () => ({ entry: "apps/preact.jsx", jsx: "preact" }),
  vue: () => ({ entry: "apps/vue.js", plugins: [vue] }),
  svelte: () => ({ entry: "apps/svelte.js", plugins: [forSvelte] }),
  solid: () => ({ entry: "apps/solid.jsx", plugins: [solid] }),
  angular: async () => ({ plugins: [await angular()], entry: "dist/angular/angular.js" }),
};

mkdirSync(join(here, "dist"), { recursive: true });
const wanted = process.argv.slice(2);
for (const [name, app] of Object.entries(APPS)) {
  if (wanted.length && !wanted.includes(name)) continue;
  const { entry, jsx, plugins = [] } = await app();
  const { metafile } = await build({
    entryPoints: [join(here, entry)], outfile: join(here, `dist/${name}.cjs`), bundle: true, platform: "node", format: "cjs", target: "node22", minify: true, metafile: true, logLevel: "warning",
    define: { "process.env.NODE_ENV": '"production"', ngDevMode: "false", ngJitMode: "false", ngI18nClosureMode: "false" },
    ...(jsx && { jsx: "automatic", jsxImportSource: jsx }), plugins,
  });
  console.log(`${name}: ${Math.round(Object.values(metafile.outputs)[0].bytes / 1000)} kB`);
}
