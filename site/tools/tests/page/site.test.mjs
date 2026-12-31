// The front page, the charts and the comparison in a browser: in both themes and languages, on a phone and on a wide screen.
// usage: npm run build && npm run test:page     CHROMIUM and PICTURES as in playground.test.mjs
import assert from "node:assert/strict";
import { mkdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { after, afterEach, before, test } from "node:test";
import { chromium } from "playwright-core";
import { headersFor, serve } from "./server.mjs";

const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const pictures = process.env.PICTURES;
if (pictures) mkdirSync(pictures, { recursive: true });
let site, browser, context, page, wrong;

before(async () => {
  site = await serve();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
});
after(async () => {
  await browser?.close();
  site?.close();
});
afterEach(async () => {
  await context?.close();
  context = undefined;
  assert.deepEqual(wrong, []);
});

async function begin({ theme, ...options } = {}) {
  await context?.close();
  wrong = [];
  context = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: "light", reducedMotion: "reduce", ...options });
  if (theme) await context.addInitScript((theme) => localStorage.setItem("starlight-theme", theme), theme);
  page = await context.newPage();
  page.setDefaultTimeout(20_000);
  page.on("pageerror", (error) => wrong.push(String(error)));
  page.on("console", (line) => ["error", "warning"].includes(line.type()) && wrong.push(line.text()));
  page.on("request", (request) => new URL(request.url()).origin === site.url || /^(data|blob):/.test(request.url()) || wrong.push(`asked ${request.url()}`));
}

const NEW = ["/tools/", "/apis/", "/desktop-apps/", "/games/", "/examples/", "/ide/", "/vscode/", "/roadmap/"];
// And one or two of each kind: long text, tables, many listings, the playground.
const KINDS = ["/why/", "/faq/", "/design/", "/cookbook/", "/tour/", "/data/", "/effects/", "/type-system/", "/from-python/", "/builtins/", "/error-codes/", "/playground/"];
const PAGES = ["/", "/compare/", "/benchmarks/", "/status/", "/install/", "/first-program/", ...NEW, ...KINDS];
for (const theme of ["light", "dark"]) {
  for (const width of [390, 768, 1440]) {
    test(`pages fit and can be read by all: ${theme}, ${width}`, async () => {
      await begin({ theme, viewport: { width, height: 900 } });
      for (const path of PAGES.flatMap((path) => [path, `/es${path}`])) {
        await page.goto(site.url + path);
        await page.evaluate(() => document.fonts.ready);
        // What is far below is not laid out yet. While axe goes through the page, places would move under it.
        await page.evaluate(() => {
          for (const element of document.querySelectorAll("main *")) if (getComputedStyle(element).contentVisibility === "auto") element.style.contentVisibility = "visible";
        });
        // Listings that scroll get their place in the order of the keyboard from a script, when the page has nothing else to do.
        await page.waitForTimeout(400);
        const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
        assert.ok(wide <= 0, `${path} is ${wide} pixels too wide`);
        // The button of the search is from Starlight, and shows the keys beside its name.
        // Outside of the policy of the page, as an extension of a browser does it.
        const session = await context.newCDPSession(page);
        const { frameTree } = await session.send("Page.getFrameTree");
        const { executionContextId: contextId } = await session.send("Page.createIsolatedWorld", { frameId: frameTree.frame.id });
        const ask = async (expression) => {
          const { result, exceptionDetails } = await session.send("Runtime.evaluate", { expression, contextId, awaitPromise: true, returnByValue: true });
          assert.equal(exceptionDetails, undefined, exceptionDetails?.exception?.description);
          return result.value;
        };
        await ask(`${axe};0`);
        const found = await ask(`axe.run({ exclude: [["site-search button"]] }, { runOnly: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"] }).then(({ violations }) =>
          violations.flatMap(({ id, nodes }) => nodes.slice(0, 5).map(({ target, failureSummary }) => id + " " + target.join(" ") + " " + failureSummary)))`);
        assert.deepEqual(found, [], path);
        if (pictures) {
          // Pictures further down are only loaded when they come near.
          await page.evaluate(() => Promise.all([...document.images].map((image) => ((image.loading = "eager"), image.checkVisibility() && image.decode()))));
        }
        if (pictures) await page.screenshot({ path: join(pictures, `site${path.replace(/\//g, "-")}${width}-${theme}.png`), fullPage: true });
      }
    });
  }
}

test("the theme that was chosen is there from the first moment and stays, on a phone too", async () => {
  await begin({ viewport: { width: 390, height: 844 } });
  await page.goto(`${site.url}/`);
  const now = () => page.evaluate(() => [document.documentElement.dataset.theme, document.querySelector('meta[name="theme-color"]').content, getComputedStyle(document.documentElement).backgroundColor]);
  // Dark for a new visitor, also one whose system is light
  assert.deepEqual(await now(), ["dark", "#070916", "rgb(7, 9, 22)"]);
  await page.locator("theme-button button").click();
  assert.deepEqual(await now(), ["light", "#f4f5fd", "rgb(244, 245, 253)"]);
  await page.locator("theme-button button").click();
  // Before anything of the page is drawn
  await context.addInitScript(() => {
    new MutationObserver((_, watch) => {
      if (!document.body) return;
      watch.disconnect();
      window.first = document.documentElement.dataset.theme;
    }).observe(document, { childList: true, subtree: true });
  });
  await page.goto(`${site.url}/es/benchmarks/`);
  assert.equal(await page.evaluate(() => window.first), "dark");
  assert.deepEqual((await now())[0], "dark");
});

const answer = (text) => page.waitForFunction((text) => [...document.querySelectorAll(".try .answer")].some((e) => e.checkVisibility() && e.textContent.includes(text)), text);

test("the programs of the front page run, and give what the page shows", async () => {
  site.asked.length = 0;
  for (const path of ["/", "/es/"]) {
    await begin();
    await page.goto(site.url + path);
    assert.deepEqual(site.asked.filter((asked) => /tanda.*wasm/.test(asked)), [], "the language is only loaded when somebody runs a program");
    const labels = page.locator(".try fieldset label");
    for (let i = 0; i < (await labels.count()); i++) {
      await labels.nth(i).click();
      const shown = page.locator(".try .case").nth(i);
      const want = (await shown.locator(".tanda-output .ec-line").allInnerTexts()).map((line) => line.trimEnd()).join("\n").trim();
      await page.locator('.try [data-act="run"]').click();
      await answer(" ms");
      await page.waitForFunction((i) => / ms$/.test(document.querySelectorAll(".try .case")[i].querySelector(".answer p").textContent), i);
      assert.equal((await shown.locator(".answer pre").innerText()).split("\n").map((line) => line.trimEnd()).join("\n").trim(), want);
    }
    site.asked.length = 0;
  }
});

test("a program of the front page can be changed, taken back and opened", async () => {
  await begin();
  await page.goto(`${site.url}/`);
  await page.locator('.try [data-act="edit"]').click();
  await page.locator(".try .cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(".len()");
  await page.keyboard.press("Control+Enter");
  await answer("4\n+ reports/net.json +1");
  await page.keyboard.type("x");
  await page.keyboard.press("Control+Enter");
  await answer("refused before it ran");
  if (pictures) await page.screenshot({ path: join(pictures, "site-try-mistake.png") });
  await page.locator('.try [data-act="open"]').click();
  await page.locator("#playground.ready").waitFor();
  await page.waitForFunction(() => document.querySelector('[data-at="editor"]').shadowRoot.querySelector(".cm-content").innerText.includes("report.len()x"));
  assert.deepEqual(site.asked.filter((path) => /code=|#/.test(path)), []);
  await page.goto(`${site.url}/`);
  await page.locator('.try [data-act="edit"]').click();
  await page.locator(".try .cm-content").waitFor();
  await page.locator('.try [data-act="reset"]').click();
  assert.equal(await page.locator(".try .cm-content").count(), 0);
  assert.ok(await page.locator(".try .tanda-program").first().isVisible());
});

test("a card of the showcase opens to the whole width, and a tab shows one part", async () => {
  for (const path of ["/", "/es/"]) {
    for (const width of [375, 1440]) {
      await begin({ viewport: { width, height: 900 } });
      await page.goto(site.url + path);
      const cards = page.locator(".proofs .proof");
      assert.equal(await cards.count(), 14);
      const card = cards.nth(4);
      const height = () => card.evaluate((c) => c.offsetHeight);
      const closed = await height();
      await card.locator(".proof-toggle input").check();
      assert.ok((await height()) > closed);
      assert.ok(await card.locator(".tanda-program").first().isVisible());
      const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
      assert.ok(wide <= 0, `${path} ${width}: ${wide} pixels too wide`);
      const panes = page.locator('.tabs:has(input[name="how"]) .pane-of:visible');
      assert.equal(await panes.count(), 1);
      // A link to something in a pane that is not shown opens that pane.
      await page.evaluate(() => (location.hash = "#build"));
      await page.locator('input[name="how"]').nth(2).check();
      assert.equal(await panes.count(), 1);
      const id = await page.locator('.tabs:has(input[name="detail"]) .pane-of').nth(2).locator("h2").first().getAttribute("id");
      await page.evaluate((id) => (location.hash = `#${id}`), id);
      await page.waitForFunction(() => document.querySelectorAll('input[name="detail"]')[2].checked);
    }
  }
});

test("everything of the front page can be read and picked without JavaScript", async () => {
  await begin({ javaScriptEnabled: false });
  await page.goto(`${site.url}/`);
  await page.locator(".try fieldset label").nth(3).click();
  assert.ok(await page.locator(".try .case").nth(3).isVisible());
  await page.locator('.tabs label:has(input[name="detail"][value="2"])').click();
  await page.locator('.versus label:has-text("Rust")').click();
  assert.ok(await page.locator(".versus .pane").nth(2).isVisible());
  assert.ok(!(await page.locator(".versus .pane").nth(0).isVisible()));
});

test("the examples can be searched and picked by topic, open in the playground, and are all there without JavaScript", async () => {
  for (const [base, word, only] of [["", "snake", "The rules of a snake"], ["/es", "PAGINA web", "Una página web desde una tabla"]]) {
    await begin();
    await page.goto(`${site.url}${base}/examples/`);
    const items = page.locator("example-gallery li:visible h2");
    const all = await items.count();
    assert.ok(all > 25, `${all} examples`);
    await page.locator('example-gallery [type="search"]').fill(word);
    assert.ok((await items.allInnerTexts()).includes(only), await items.allInnerTexts());
    assert.ok((await items.count()) < 5);
    await page.locator('example-gallery [type="search"]').fill("nothing has this");
    assert.ok(await page.locator("example-gallery .none").isVisible());
    await page.locator('example-gallery [type="search"]').fill("");
    await page.locator('example-gallery input[value="games"]').check();
    const games = await items.count();
    assert.ok(games > 2 && games < all);
    // Every one that says so opens with its program.
    const links = await page.locator('example-gallery li a[href*="#example="]').evaluateAll((found) => found.map((a) => a.href));
    assert.ok(links.length > 15);
    await page.goto(links[0]);
    for (const link of links) {
      const [, id] = link.split("#example=");
      const [, at, name] = id.match(/^(.*)\/([^/]+)$/);
      const programs = await page.evaluate(async (url) => (await fetch(url)).json(), `${site.url}/playground/programs/${at}.json`);
      assert.ok(programs.some((one) => one.id === name), id);
    }
    await page.locator("#playground.ready").waitFor();
  }
  await begin({ javaScriptEnabled: false });
  await page.goto(`${site.url}/examples/`);
  assert.ok((await page.locator("example-gallery li:visible").count()) > 25);
  assert.ok(!(await page.locator("example-gallery form").isVisible()));
});

test("a phone has a menu on the pages without a sidebar, also without JavaScript", async () => {
  for (const javaScriptEnabled of [true, false]) {
    for (const path of ["/", "/es/", "/compare/", "/es/examples/", "/playground/"]) {
      await begin({ viewport: { width: 390, height: 844 }, javaScriptEnabled });
      await page.goto(site.url + path);
      const menu = page.locator("header details.menu");
      const links = menu.locator("a");
      assert.ok(!(await links.first().isVisible()));
      await menu.locator("summary").click();
      assert.ok((await links.count()) >= 7);
      for (const link of await links.all()) {
        const box = await link.boundingBox();
        assert.ok(box.x >= 0 && box.x + box.width <= 390 && box.height >= 40, await link.innerText());
      }
      assert.equal(await links.last().getAttribute("href"), path.startsWith("/es/") ? path.slice(3) : `/es${path}`);
      assert.equal(await links.last().getAttribute("lang"), path.startsWith("/es/") ? "en" : "es");
      if (javaScriptEnabled) {
        if (pictures && path === "/es/") await page.screenshot({ path: join(pictures, "site-menu.png") });
        await page.keyboard.press("Escape");
        assert.ok(!(await links.first().isVisible()));
        assert.ok(await menu.locator("summary").evaluate((e) => e === document.activeElement));
        await page.keyboard.press("Enter");
        assert.ok(await links.first().isVisible());
      }
      await links.nth(2).click();
      await page.waitForURL(`${site.url}${path.startsWith("/es/") ? "/es" : ""}/tools/`);
    }
  }
});

test("the host sends what the playground needs and nothing that opens more", () => {
  const page = headersFor("/es/playground/");
  assert.equal(page["X-Content-Type-Options"], "nosniff");
  assert.equal(page["Content-Security-Policy"], "frame-ancestors 'none'");
  assert.equal(page["Cache-Control"], undefined);
  const worker = headersFor("/_astro/worker-abc.js");
  assert.equal(worker["Content-Security-Policy"], "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'");
  assert.match(worker["Cache-Control"], /immutable/);
  for (const headers of [page, worker]) assert.ok(!Object.keys(headers).some((name) => /^Access-Control/i.test(name)));
});
