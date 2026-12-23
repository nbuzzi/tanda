import { readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

/** Pages link to each other as `/install/`. When the site lives in a folder, such as GitHub Pages at /name/, this puts the folder in front. */
export function basePath(base) {
  const prefix = `/${base.replace(/^\/+|\/+$/g, "")}`;
  return {
    name: "base-path",
    hooks: {
      "astro:build:done": async ({ dir, logger }) => {
        if (prefix === "/") return;
        const root = fileURLToPath(dir);
        const files = (await readdir(root, { recursive: true })).filter((name) => name.endsWith(".html"));
        for (const name of files) {
          const text = await readFile(join(root, name), "utf8");
          const next = text.replace(/(\s(?:href|src)=")(\/(?!\/)[^"]*)/g, (all, start, path) =>
            path === prefix || path.startsWith(`${prefix}/`) ? all : `${start}${prefix}${path}`,
          );
          if (next !== text) await writeFile(join(root, name), next);
        }
        logger.info(`links start with ${prefix}`);
      },
    },
  };
}
