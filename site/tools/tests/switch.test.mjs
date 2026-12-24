// The switch in src/brand.mjs: what visitors get before and after the day on which there is something to download.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { settle } from "../../src/lib/switch.mjs";

test("parts of a page are there or not", () => {
  const page = 'a\n<When open>\nnow\n</When>\n<When closed>\nsoon\n</When>\nb <When open>x</When><When closed>y</When> <Repo path="tree/main/bench">`bench`</Repo>\n```\n<When open>\n```';
  assert.equal(settle(page, true), "a\nnow\nb x [`bench`](https://github.com/nbuzzi/tanda/tree/main/bench)\n```\n<When open>\n```");
  assert.equal(settle(page, false), "a\nsoon\nb y `bench`\n```\n<When open>\n```");
  assert.throws(() => settle("<When open>\nx", true), /has no end/);
});

const docs = fileURLToPath(new URL("../../src/content/docs", import.meta.url));
test("before that day no page sends a visitor to the repository", () => {
  for (const file of readdirSync(docs, { recursive: true }).filter((name) => /\.mdx?$/.test(name))) {
    assert.doesNotMatch(settle(readFileSync(join(docs, file), "utf8"), false), /github\.com\/nbuzzi|git clone|cargo (install|build)/, file);
  }
});
