// The pages about deploying show files of the folder deploy/, and have to show them as they are there.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../../", import.meta.url));
const shown = {
  docker: ["api.tanda", "health.tanda", "Dockerfile", "compose.yaml"],
  aws: ["cloud/lightsail.json"],
  vps: ["vps/notes@.service", "vps/Caddyfile", "vps/update.sh", "vps/backup.sh", "vps/nginx.conf"],
};

for (const [page, files] of Object.entries(shown)) {
  for (const folder of ["", "es/"]) {
    test(`${folder}${page} shows the files of deploy/`, () => {
      const text = readFileSync(`${root}site/src/content/docs/${folder}${page}.mdx`, "utf8").replaceAll("\r\n", "\n");
      for (const file of files) {
        const real = readFileSync(`${root}deploy/${file}`, "utf8").replaceAll("\r\n", "\n");
        assert.ok(text.includes(`\n${real.trimEnd()}\n\`\`\``), `deploy/${file} is not the same in the page`);
      }
    });
  }
}
