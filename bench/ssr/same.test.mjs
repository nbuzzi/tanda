import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { differences, shape } from "./same.mjs";

const same = (a, b) => differences(shape(a), shape(b));

test("what a framework writes for itself makes no difference", () => {
  assert.equal(same('<p class="a" id="b">1 &amp; 2</p>', '<!--[--><p data-hk="0" id="b" class="a">1<!-- --> &#38; 2</p><!--]-->'), "");
  assert.equal(same('<tr id="p1"></tr>', '<tr row id="p1" ng-version="1"></tr>'), "");
  assert.equal(same("<button disabled></button>", '<button disabled=""></button>'), "");
});
test("everything that a visitor sees does", () => {
  assert.match(same("<p>1</p>", "<p>2</p>"), /"1" and "2"/);
  assert.match(same("<ul><li>1</li></ul>", "<ul><li>1</li><li>2</li></ul>"), /ul\[1\]/);
  assert.match(same('<a href="/1"></a>', '<a href="/2"></a>'), /href/);
  assert.notEqual(same("<b>1</b>", "<i>1</i>"), "");
  assert.notEqual(same("<p>a &lt;b&gt;</p>", "<p>a <b></b></p>"), "");
});
test("the website shows the last measurement", () => {
  const text = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
  assert.equal(text("../../site/src/data/ssr.json"), text("results.json"), "node report.mjs --site");
});
test("the website has a name for everybody who was measured", () => {
  const text = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
  const names = text("../../site/src/components/SsrBenchmark.astro").match(/const names = \{(.*)\};/)[1];
  for (const { apps } of Object.values(JSON.parse(text("results.json")).pages)) {
    for (const id of Object.keys(apps)) assert.match(names, new RegExp(`(^|,) *"?${id}"?:`), id);
  }
});
