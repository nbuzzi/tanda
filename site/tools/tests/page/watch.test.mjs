// `tanda --watch` with a page open in a browser. usage: TANDA=path/to/tanda npm run test:page
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const tanda = resolve(process.env.TANDA ?? fileURLToPath(new URL("../../../../target/debug/tanda", import.meta.url)));
const folder = mkdtempSync(join(tmpdir(), "tanda-watch-"));
const put = (name, text) => writeFileSync(join(folder, name), text);
const view = (title, more = "") => `@view home(n: Int)
<!doctype html>
<html lang="en"><head><title>T</title><link rel="stylesheet" href="/static/a.css"></head>
<body><h1>${title}</h1><input name="q">${more}</body></html>
`;
let browser, page, port, child, said = "";
const until = async (find) => {
  for (let i = 0; i < 100 && !find.test(said); i++) await new Promise((ready) => setTimeout(ready, 50));
  assert.match(said, find);
  said = "";
};

before(async () => {
  port = await new Promise((done) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });
  mkdirSync(join(folder, "public"));
  put("public/a.css", "h1 { color: rgb(1, 2, 3); }");
  put("home.tanda.html", view("One"));
  put("app.tanda", `needs listen
import web;
use "home.tanda.html";
@page("/")
fn page() -> HtmlNode { home(1) }
@get("/static/{path...}")
fn files_of(path: Str) -> HttpResponse { http_file("public", path) }
@page("/bad")
fn bad() -> HtmlNode { text(f"{1 / (args().len() - 1)}") }
web_serve(args()[0])
`);
  child = spawn(tanda, ["--watch", `--allow-listen=${port}`, "app.tanda", "--", `127.0.0.1:${port}`], { cwd: folder });
  child.stdout.on("data", (text) => (said += text));
  child.stderr.on("data", (text) => (said += text));
  await until(/listening/);
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--no-sandbox"] });
  page = await browser.newPage();
  page.setDefaultTimeout(10_000);
  await page.goto(`http://127.0.0.1:${port}/`);
  await page.evaluate(() => (window.kept = true));
});
after(async () => {
  await browser?.close();
  child?.kill();
  rmSync(folder, { recursive: true, force: true });
});

const color = (value) => page.waitForFunction((value) => getComputedStyle(document.querySelector("h1")).color === value, value);
const title = (value) => page.waitForFunction((value) => document.querySelector("h1").textContent === value, value);
const news = () => page.waitForResponse((answer) => answer.url().endsWith("/.tanda/news") && answer.ok());

test("a page follows its view, and what was typed stays", async () => {
  await news();
  await page.fill("input", "typed");
  put("home.tanda.html", view("Two", "<p>new</p>"));
  await title("Two");
  assert.equal(await page.inputValue("input"), "typed");
  assert.ok(await page.evaluate(() => window.kept));
  await until(/home\.tanda\.html: started again\nlistening/);
});

test("a style changes without a new start", async () => {
  await color("rgb(1, 2, 3)");
  await news();
  put("public/a.css", "h1 { color: rgb(4, 5, 6); }");
  await color("rgb(4, 5, 6)");
  assert.equal(await page.inputValue("input"), "typed");
  assert.equal(said, "");
});

test("a mistake is shown over the page, and the program from before goes on", async () => {
  put("home.tanda.html", view("{nn}"));
  await page.locator("#tanda-watch").waitFor();
  assert.match(await page.textContent("#tanda-watch"), /home\.tanda\.html: C\d+ 4:\d+ .*nn/);
  assert.equal(await page.textContent("h1"), "Two");
  await until(/goes on/);
  put("home.tanda.html", view("{n}"));
  await title("1");
  assert.equal(await page.locator("#tanda-watch").count(), 0);
  assert.ok(await page.evaluate(() => window.kept));
});

test("who writes the program reads the error of a handler in the page", async () => {
  await page.goto(`http://127.0.0.1:${port}/bad`);
  assert.match(await page.textContent("pre"), /division by zero/);
});
