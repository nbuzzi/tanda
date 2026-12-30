// The showcase of the front page proves what Tanda does with programs, so each thing there has to have one that
// `npm run examples` runs or checks, and both languages have to show the same ones.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { blocks, flag } from "../../src/lib/programs.mjs";

const read = (path) => readFileSync(new URL(`../../src/${path}`, import.meta.url), "utf8");
const proofs = (page) => [...read(`content/docs/${page}.mdx`).matchAll(/<Proof title="[^"]*">([\s\S]*?)<\/Proof>/g)].map(([, inside]) => blocks(inside));

for (const page of ["index", "es/index"]) {
  test(`${page}: each thing of the showcase has a program that is run or checked`, () => {
    const all = proofs(page);
    assert.equal(all.length, 14);
    for (const [i, found] of all.entries()) {
      const programs = found.filter((block) => block.lang === "tanda");
      assert.ok(programs.length, `proof ${i + 1} has no program`);
      // A fragment or a program of another branch is not looked at by the checker of the pages.
      for (const { meta } of programs) assert.ok(!flag(meta, "fragment") && !/\bbranch=/.test(meta), `proof ${i + 1}: ${meta}`);
    }
    const labels = read(`content/docs/${page}.mdx`).match(/<Proofs[\s\S]*?labels=\{\[(.*?)\]\}/)[1];
    assert.equal(JSON.parse(`[${labels}]`).length, all.length);
  });
}

test("both languages show the same programs", () => {
  const code = (page) => proofs(page).map((found) => found.map((block) => block.text));
  assert.deepEqual(code("es/index"), code("index"));
});

test("the chips of the hero and the styles know every one of them", () => {
  const hero = read("components/Hero.astro");
  for (const list of hero.match(/const chips = es\s*\? (\[\[.*?\]\])\s*: (\[\[.*?\]\]);/s).slice(1)) assert.deepEqual(JSON.parse(list).map(([, n]) => n), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
  assert.match(read("components/Proofs.astro"), /value="14"\]:checked/);
});
