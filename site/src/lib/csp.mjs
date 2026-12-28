// A content policy in each page: only what comes from this site runs, and the few scripts inside of a page are named by their hash.
import { createHash } from "node:crypto";
import { readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

/** The hashes of what stands between <script> or <style> and its end. */
function hashes(html, tag) {
  const found = new Set();
  for (const [, attributes, text] of html.matchAll(new RegExp(`<${tag}\\b((?:"[^"]*"|'[^']*'|[^>"'])*)>([\\s\\S]*?)</${tag}>`, "g"))) {
    // Data is not run, and what has an address is allowed by it.
    if (!text || /\ssrc=|type="?application\/(ld\+)?json/.test(attributes)) continue;
    found.add(`'sha256-${createHash("sha256").update(text).digest("base64")}'`);
  }
  return [...found];
}

/**
 * The search runs WebAssembly in the page, which is `wasm-unsafe-eval`. The playground runs it in a worker, whose policy is the one that
 * the server sends with that file: tools/tests/page/server.mjs sends a strict one, and takes the word away from the page.
 * Colors of listings are in `style` attributes, so those are allowed. They cannot run anything.
 */
export const policyOf = (html) =>
  [
    "default-src 'self'",
    `script-src 'self' 'wasm-unsafe-eval' ${hashes(html, "script").join(" ")}`.trim(),
    `style-src 'self' ${hashes(html, "style").join(" ")}`.trim(),
    "style-src-attr 'unsafe-inline'",
    "img-src 'self' data:",
    "object-src 'none'",
    "base-uri 'self'",
    "form-action 'self'",
  ].join("; ");

/** Has to be the last integration that changes pages. */
export function contentPolicy() {
  return {
    name: "content-policy",
    hooks: {
      "astro:build:done": async ({ dir, logger }) => {
        const root = fileURLToPath(dir);
        const files = (await readdir(root, { recursive: true })).filter((name) => name.endsWith(".html"));
        for (const name of files) {
          const html = await readFile(join(root, name), "utf8");
          const next = html.replace(/<meta charset="?utf-8"?\s*\/?>/i, (charset) => `${charset}<meta http-equiv="Content-Security-Policy" content="${policyOf(html)}">`);
          if (next === html) throw new Error(`${name} has no <meta charset>`);
          await writeFile(join(root, name), next);
        }
        logger.info(`${files.length} pages have a content policy`);
      },
    },
  };
}
