// Parts of a page that come later, in a browser. usage: TANDA=path/to/tanda npm run test:page
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const tanda = resolve(process.env.TANDA ?? fileURLToPath(new URL("../../../../target/debug/tanda", import.meta.url)));
const folder = mkdtempSync(join(tmpdir(), "tanda-later-"));
let browser, child, base;

before(async () => {
  writeFileSync(join(folder, "shop.tanda.html"), `@view shop(q: Str)
<!doctype html>
<html lang="en"><head><title>Shop</title></head><body>
<h1>Shop {q}</h1>
<table><tbody>@later { @for i in rows() { <tr><td>{i}</td></tr> } } @else { <tr><td>One moment</td></tr> }</tbody></table>
@later { <p id="outer">{slow(q)} @later { <i>{slow("inner")}</i> } @else { <i>soon</i> }</p> }
@later { <p>{fails()}</p> } @else { <p id="failed">meanwhile</p> }
</body></html>
`);
  writeFileSync(join(folder, "app.tanda"), `needs listen
import web;
use "shop.tanda.html";
fn rows() -> [Int] { wait(0.5); [1, 2] }
fn slow(text: Str) -> Str { wait(0.3); text }
fn fails() -> Str { fail("no data") }
@page("/shop")
fn page(q: Str = "") -> HtmlNode { shop(q) }
web_serve("127.0.0.1:0")
`);
  child = spawn(tanda, ["--allow-listen=127.0.0.1:0", "--seconds", "0", "app.tanda"], { cwd: folder });
  base = await new Promise((done, fail) => {
    child.stdout.on("data", (text) => /http:\S+/.test(text) && done(String(text).match(/http:\S+/)[0]));
    child.stderr.on("data", (text) => fail(new Error(String(text))));
  });
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--no-sandbox"] });
});
after(async () => {
  await browser?.close();
  child?.kill();
  rmSync(folder, { recursive: true, force: true });
});

const wanted = ["Shop <b>", ["1", "2"], "<b> inner", "meanwhile"];
const seen = (page) =>
  page.evaluate(() => [
    document.querySelector("h1").textContent,
    [...document.querySelectorAll("td")].map((cell) => cell.textContent),
    document.querySelector("#outer").textContent.replace(/\s+/g, " "),
    document.querySelector("#failed").textContent,
  ]);

test("the page is there before its slow parts, and they come into their places", async () => {
  const page = await browser.newPage();
  const wrong = [];
  page.on("pageerror", (error) => wrong.push(String(error)));
  await page.addInitScript(() => {
    window.told = [];
    for (const name of ["tanda:update", "tanda:error"]) document.addEventListener(name, (event) => told.push([name, event.target.nodeName]));
  });
  await page.goto(`${base}/shop?q=<b>`, { waitUntil: "commit" });
  await page.locator("h1").waitFor();
  assert.equal(await page.textContent("td"), "One moment");
  await page.waitForLoadState("load");
  assert.deepEqual(await seen(page), wanted);
  assert.deepEqual(await page.evaluate(() => told), [["tanda:update", "TBODY"], ["tanda:update", "BODY"], ["tanda:error", "BODY"], ["tanda:update", "P"]]);
  assert.equal(await page.locator("template").count(), 0);
  // Only the place of the part that failed is still marked.
  const marks = await page.evaluate(() => {
    const [walk, all] = [document.createTreeWalker(document.body, NodeFilter.SHOW_COMMENT), []];
    while (walk.nextNode()) all.push(walk.currentNode.data);
    return all;
  });
  assert.deepEqual(marks, ["tanda-later 3", "/tanda-later 3"]);
  assert.deepEqual(wrong, []);
  await page.close();
});

test("without JavaScript the whole page comes", async () => {
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  await page.goto(`${base}/shop?q=<b>`, { waitUntil: "commit" });
  await page.waitForURL(/tanda-whole=1/);
  await page.locator("#failed").waitFor();
  assert.deepEqual(await page.locator("td").allTextContents(), ["1", "2"]);
  assert.equal((await page.textContent("#outer")).replace(/\s+/g, " "), "<b> inner");
  await context.close();
});
