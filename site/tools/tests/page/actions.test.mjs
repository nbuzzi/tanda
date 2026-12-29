// What the script of a page does with the answer of an action, in a browser. usage: TANDA=path/to/tanda npm run test:page
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { after, before, beforeEach, test } from "node:test";
import { chromium } from "playwright-core";

const script = readFileSync(new URL("../../../../crates/std/src/page.js", import.meta.url), "utf8");
let browser, server, page, home, answers, asked;

before(async () => {
  server = createServer((request, response) => {
    if (request.method === "GET") return response.setHeader("Content-Type", "text/html; charset=utf-8").end(`<!doctype html><body>${home}<script>${script}</script>`);
    let body = "";
    request.on("data", (part) => (body += part)).on("end", async () => {
      asked.push(body ? JSON.parse(body) : null);
      const [status, html, wait] = answers.shift();
      await wait;
      response.writeHead(status, { "Content-Type": "text/html; charset=utf-8" }).end(html);
    });
  });
  await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--no-sandbox"] });
});
after(async () => {
  await browser?.close();
  server?.close();
});
beforeEach(async () => {
  await page?.close();
  page = await browser.newPage();
  page.setDefaultTimeout(5000);
  [answers, asked] = [[], []];
});

const visit = async (html) => {
  home = html;
  await page.goto(`http://127.0.0.1:${server.address().port}/`);
};
const send = (part, more = "") => `<button id="go" data-tanda-action="/go" data-tanda-target="${part}"${more}>go</button>`;
const updated = () => page.evaluate(() => new Promise((done) => document.addEventListener("tanda:update", () => done(), { once: true })));
const click = async (what = "#go") => {
  const done = updated();
  await page.click(what);
  await done;
};

test("only what is different is changed", async () => {
  await visit(`${send("#list")}<ul id="list"><li id="a">A</li><li id="b">B <input></li><li id="c">C</li></ul>`);
  await page.evaluate(() => (window.rows = Object.fromEntries([...document.querySelectorAll("li")].map((li) => [li.id, li]))));
  await page.fill("#b input", "typed");
  answers.push([200, `<ul id="list" class="new"><li id="c">C2</li><li id="b">B <input></li><li id="d">D</li></ul>`]);
  await click();
  assert.equal(await page.locator("#list").evaluate((list) => list.outerHTML), `<ul id="list" class="new"><li id="c">C2</li><li id="b">B <input></li><li id="d">D</li></ul>`);
  assert.ok(await page.evaluate(() => rows.b === document.getElementById("b") && rows.c === document.getElementById("c") && !rows.a.isConnected));
  assert.equal(await page.inputValue("#b input"), "typed");
});

test("the focus and the place in the text stay", async () => {
  await visit(`<main id="m"><p>1</p><input name="q">${send("#m")}</main>`);
  await page.fill("[name=q]", "hello");
  await page.evaluate(() => document.querySelector("[name=q]").setSelectionRange(2, 4));
  answers.push([200, `<main id="m"><p>2</p><input name="q">${send("#m")}</main>`]);
  const done = updated();
  await page.evaluate(() => document.querySelector("#go").click());
  await done;
  assert.equal(await page.textContent("p"), "2");
  assert.deepEqual(await page.evaluate(() => [document.activeElement.name, document.activeElement.value, document.activeElement.selectionStart, document.activeElement.selectionEnd]), ["q", "hello", 2, 4]);
});

const form = (value, more = "") => `<form id="f" data-tanda-action="/save" action="/save" method="post"><input name="a" value="${value}"><textarea name="t"></textarea>
  <input type="checkbox" name="c"><input type="range" name="r"><select name="s"><option value="1">1</option><option value="2">2</option></select>${more}<button>Save</button></form>`;

test("the answer decides about what was sent, and not about what was typed since", async () => {
  await visit(form(""));
  await page.fill("[name=a]", "bread");
  await page.fill("[name=t]", "text");
  await page.check("[name=c]");
  await page.selectOption("[name=s]", "2");
  let go;
  answers.push([200, form(""), new Promise((ready) => (go = ready))]);
  const done = updated();
  await page.click("button");
  await page.fill("[name=t]", "more");
  go();
  await done;
  assert.deepEqual(asked, [{ a: "bread", t: "text", c: "on", r: "50", s: "2" }]);
  assert.deepEqual(await page.evaluate(() => [...new FormData(document.getElementById("f"))]), [["a", ""], ["t", "more"], ["r", "50"], ["s", "1"]]);
});

test("a form that is wrong keeps what was typed, and the first wrong field gets the focus", async () => {
  await visit(form(""));
  await page.fill("[name=a]", "x");
  answers.push([422, `<!doctype html><html><head><title>t</title></head><body><h1>whole page</h1>${form("x", `<input name="n" aria-invalid="true"><small>why</small>`)}</body></html>`]);
  await click("button");
  assert.equal(await page.inputValue("[name=a]"), "x");
  assert.equal(await page.textContent("small"), "why");
  assert.equal(await page.evaluate(() => document.activeElement.name), "n");
  // Without a place of its own, all of the page is compared.
  assert.deepEqual([await page.title(), await page.textContent("h1")], ["t", "whole page"]);
  answers.push([422, `<!doctype html><html><body><h1>another</h1><section id="s">2</section></body></html>`]);
  await visit(`<h1>one</h1><section id="s">1</section>${send("#s")}`);
  await click();
  assert.deepEqual([await page.textContent("h1"), await page.textContent("#s")], ["one", "2"]);
});

test("what a person opened stays open, and a part with data-tanda-keep is left alone", async () => {
  await visit(`${send("#m")}<div id="m"><details><summary>s</summary>1</details><div data-tanda-keep>old</div></div>`);
  await page.click("summary");
  await page.evaluate(() => (document.querySelector("[data-tanda-keep]").textContent = "of a script"));
  answers.push([200, `<div id="m"><details><summary>s</summary>2</details><div data-tanda-keep>new</div></div>`]);
  await click();
  assert.ok(await page.evaluate(() => document.querySelector("details").open));
  assert.equal(await page.textContent("details"), "s2");
  assert.equal(await page.textContent("[data-tanda-keep]"), "of a script");
});

test("an answer that is out of date is left out", async () => {
  await visit(`${send("#n")}<p id="n">0</p>`);
  let go;
  answers.push([200, `<p id="n">1</p>`, new Promise((ready) => (go = ready))], [200, `<p id="n">2</p>`]);
  await page.click("#go");
  assert.equal(await page.getAttribute("#go", "aria-busy"), "true");
  await click();
  go();
  await page.waitForTimeout(200);
  assert.equal(await page.textContent("#n"), "2");
});

test("a mistake is told to the page, and changes nothing", async () => {
  await visit(`${send("#n")}<p id="n">0</p>`);
  answers.push([500, `<p id="n">1</p>`]);
  const told = page.evaluate(() => new Promise((done) => document.addEventListener("tanda:error", (e) => (e.preventDefault(), done([e.target.id, e.detail.action, e.detail.error.message])))));
  await page.click("#go");
  assert.deepEqual(await told, ["go", "/go", "HTTP 500"]);
  assert.equal(await page.textContent("#n"), "0");
  assert.equal(await page.getAttribute("#go", "aria-busy"), null);
});

test("thousand random lists end as the server said", async () => {
  await visit(`${send("#m")}<div id="m"></div>`);
  const wrong = await page.evaluate(() => {
    let seed = 7;
    const some = (n) => (seed = (seed * 48271) % 2147483647) % n;
    const make = (deep) => {
      let out = "";
      const ids = [..."abcdefgh"].sort(() => some(3) - 1);
      for (let i = some(6); i--; ) {
        const [tag, id] = [["p", "div", "b"][some(3)], deep === 0 && some(2) ? ` data-key="${ids.pop()}"` : ""];
        out += some(4) ? `<${tag}${id}${some(3) ? "" : ` class="c${some(3)}"`}>${deep < 2 && tag !== "p" ? make(deep + 1) : `t${some(5)}`}</${tag}>` : `text${some(3)} `;
      }
      return out;
    };
    const wrong = [];
    for (let i = 0; i < 1000; i++) {
      const html = `<div>${make(0)}</div>`;
      const wanted = new DOMParser().parseFromString(`<!doctype html><html><body>${html}</body></html>`, "text/html").body.innerHTML;
      document.dispatchEvent(new CustomEvent("tanda:page", { detail: `<!doctype html><html><body>${html}</body></html>` }));
      if (document.body.innerHTML !== wanted) wrong.push([wanted, document.body.innerHTML]);
    }
    return wrong.slice(0, 2);
  });
  assert.deepEqual(wrong, []);
});
