// Makes dist/: the screen and the wire for a window, and the page of the tests with the fake host.
import { build } from "esbuild";
import { rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
rmSync(new URL("dist", import.meta.url), { recursive: true, force: true });

/** @type {import("esbuild").BuildOptions} */
const all = { absWorkingDir: here, bundle: true, format: "esm", target: "es2022", loader: { ".css": "text" }, logLevel: "warning" };
await build({ ...all, entryPoints: { ide: "src/ide.ts", wire: "src/wire.js" }, outdir: "dist", minify: true });
await build({ ...all, entryPoints: { page: "dev/page.js" }, outdir: "dist/dev" });
