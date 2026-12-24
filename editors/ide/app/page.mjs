// Makes dist/, the page of the window: the screen of ../ui, and the few lines that join it with the engine.
import { build } from "esbuild";
import { cpSync, existsSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const screen = `${here}../ui/dist/`;
if (!existsSync(`${screen}LICENSES.txt`)) throw new Error("the screen is not built: npm ci && npm run build in editors/ide/ui");
rmSync(`${here}dist`, { recursive: true, force: true });
await build({ absWorkingDir: here, entryPoints: ["page/page.js"], outdir: "dist", bundle: true, minify: true, format: "esm", target: "es2022", logLevel: "warning", legalComments: "none" });
for (const name of ["index.html", "page.css"]) cpSync(`${here}page/${name}`, `${here}dist/${name}`);
cpSync(`${screen}ide.css`, `${here}dist/ide.css`);
