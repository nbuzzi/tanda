// The playground as a person uses it, in a browser. usage: npm run build && npm run test:page
// CHROMIUM is the program to use, when Playwright has none of its own. PICTURES is a folder for pictures of the page, to be looked at.
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { after, before, beforeEach, afterEach, test } from "node:test";
import { chromium } from "playwright-core";
import { serve } from "./server.mjs";

const pictures = process.env.PICTURES;
if (pictures) mkdirSync(pictures, { recursive: true });
let site, browser, large, context, page, wrong;

before(async () => {
  site = await serve();
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
});
after(async () => {
  await browser?.close();
  await large?.close();
  site?.close();
});
beforeEach(() => begin());
afterEach(async () => {
  await context.close();
  assert.deepEqual(wrong, []);
  assert.deepEqual(site.asked.filter((path) => /code=|#/.test(path)), [], "a program was sent to the server");
});

async function begin({ letters, ...options } = {}) {
  await context?.close();
  wrong = [];
  // As when a person chose larger letters in the settings of the browser: the widths in rem of the style sheets grow with them.
  if (letters) large ??= await chromium.launch({ executablePath: process.env.CHROMIUM, args: [`--blink-settings=defaultFontSize=${letters}`] });
  context = await (letters ? large : browser).newContext({ viewport: { width: 1280, height: 860 }, colorScheme: "light", permissions: ["clipboard-read", "clipboard-write"], ...options });
  page = await context.newPage();
  page.setDefaultTimeout(20_000);
  page.on("pageerror", (error) => wrong.push(String(error)));
  // Also what the content policy refuses is said here.
  page.on("console", (line) => ["error", "warning"].includes(line.type()) && wrong.push(line.text()));
  page.on("request", (request) => new URL(request.url()).origin === site.url || /^(data|blob):/.test(request.url()) || wrong.push(`asked ${request.url()}`));
}

const at = (name) => page.locator(`[data-at="${name}"]`);
const picture = (name, fullPage = true) => pictures && page.screenshot({ path: join(pictures, `${name}.png`), fullPage });
const visit = async (path = "/playground/") => {
  await page.goto(site.url + path);
  await page.locator("#playground.ready").waitFor();
  await page.waitForFunction(() => {
    const at = (name) => document.querySelector(`[data-at="${name}"]`);
    // The example of the page shows its plan by itself.
    const greets = at("own").hidden && !location.hash;
    return /mistake|error/i.test(at("count").textContent) && (!greets || (at("said").textContent && at("stop").hidden));
  });
};
const field = () => page.locator(".cm-content");
const write = async (text) => {
  await field().click();
  await page.keyboard.press("Control+a");
  await page.evaluate((text) => navigator.clipboard.writeText(text), text);
  await page.keyboard.press("Control+v");
};
const said = (text) => page.waitForFunction((text) => document.querySelector('[data-at="said"]').textContent.includes(text), text);
const mistakes = (text) => page.waitForFunction((text) => document.querySelector('[data-at="count"]').textContent === text, text);
const program = () => page.evaluate(() => document.querySelector('[data-at="editor"]').shadowRoot.querySelector(".cm-content").innerText.replace(/\n\n/g, "\n"));

test("an example runs, changes files, and can be taken back", async () => {
  await visit();
  await picture("wide-light");
  await said("Plan: nothing was written");
  assert.match(await at("result").innerText(), /2 files would change[\s\S]*\+import \{ loadUser \}/);
  assert.equal(await at("undo").count(), 0);
  await at("run").click();
  await said("It ended well");
  assert.match(await at("result").innerText(), /3 places[\s\S]*2 files changed/);
  assert.match(await at("facts").innerText(), /^\d+ steps, [\d.,]+ ms$/);
  await page.getByRole("button", { name: /src\/api.js/ }).click();
  assert.match(await program(), /loadUser/);
  await picture("wide-light-run");
  await at("undo").click();
  assert.match(await program(), /fetchUser/);
  assert.equal(await at("undo").count(), 0);
});

test("a mistake is shown at its place, and its button repairs it", async () => {
  await visit();
  await write('let names = ["b", "a"];\npront(names.len());\nprint(nmes);\nnames.lenn()');
  await mistakes("3 mistakes");
  await picture("wide-light-mistakes");
  assert.equal(await page.locator(".cm-lintRange-error").count(), 3);
  await page.getByRole("button", { name: "Go to line 3" }).click();
  assert.equal(await page.locator(".cm-lineNumbers .cm-activeLineGutter").innerText(), "3");
  await at("problems").getByRole("button", { name: "Repair: print" }).click();
  await mistakes("2 mistakes");
  await at("repair-all").click();
  await mistakes("No mistakes");
  await page.keyboard.press("Control+Enter");
  await said("It ended well");
});

test("the button in the note of a mistake works too", async () => {
  await visit();
  await write("pront(1)");
  await mistakes("1 mistake");
  await page.locator(".cm-lintRange-error").hover();
  await page.locator(".cm-diagnosticAction").waitFor();
  await picture("note", false);
  await page.locator(".cm-diagnosticAction").click();
  await mistakes("No mistakes");
  assert.equal((await program()).trim(), "print(1)");
});

test("files can be added, changed, renamed, deleted and opened", async () => {
  await visit();
  await at("add").click();
  await at("path").fill("../x");
  await page.keyboard.press("Enter");
  assert.match(await at("wrong").innerText(), /inside of the project/);
  await at("path").fill("src/api.js");
  await page.keyboard.press("Enter");
  assert.match(await at("wrong").innerText(), /already/);
  await picture("form", false);
  await at("path").fill("data/new.csv");
  await page.keyboard.press("Enter");
  assert.equal(await at("open").innerText(), "data/new.csv");
  await page.keyboard.type("a,b\n1,2");
  await at("rename").click();
  await at("path").fill("data/old.csv");
  await page.keyboard.press("Enter");
  assert.equal((await program()).trim(), "a,b\n1,2");
  await page.getByRole("button", { name: "program.tanda" }).click();
  await write('read("data/old.csv").csv().len()');
  await page.keyboard.press("Control+Enter");
  await said("It ended well");
  assert.match(await at("result").innerText(), /\n1\b/);
  await page.getByRole("button", { name: "data/old.csv" }).click();
  await at("remove").click();
  assert.equal(await page.getByRole("button", { name: "data/old.csv" }).count(), 0);
  await page.getByRole("button", { name: "Take it back" }).click();
  assert.equal((await program()).trim(), "a,b\n1,2");
  await at("from-disk").setInputFiles([
    { name: "photo.png", mimeType: "image/png", buffer: Buffer.from([137, 80, 78, 71, 0, 255]) },
    { name: "note.txt", mimeType: "text/plain", buffer: Buffer.from("one\r\ntwo\r\n") },
  ]);
  await page.getByRole("button", { name: "photo.png" }).click();
  assert.match(await at("binary").innerText(), /not text: 6 bytes/);
  await page.getByRole("button", { name: "note.txt" }).click();
  await field().click();
  await page.keyboard.press("Control+Home");
  await page.keyboard.type("zero\n");
  await page.getByRole("button", { name: "program.tanda" }).click();
  await write('(read_bytes("photo.png").len(), read_bytes("note.txt").text().to_json())');
  await at("run").click();
  await said("It ended well");
  assert.match(await at("result").innerText(), /6,"\\"zero\\\\r\\\\none\\\\r\\\\ntwo/);
});

test("the tests of a program", async () => {
  await visit();
  await at("test").click();
  await said("This program has no tests");
  await write('fn half(n: Int) -> Int { n / 2 }\ntest "even" { assert half(4) == 2 }\ntest "odd" { print("here"); assert half(5) == 3 }');
  await mistakes("No mistakes");
  await at("test").click();
  await said("1 of 2 tests failed");
  await picture("tests");
  assert.match(await at("result").innerText(), /passed even[\s\S]*failed odd[\s\S]*R005 3:/);
});

test("the page stays alive while a program does not end", async () => {
  await visit();
  await write("loop { }");
  await mistakes("No mistakes");
  await at("run").click();
  await at("stop").waitFor();
  await picture("running", false);
  // It answers at once.
  const start = Date.now();
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(done)));
  assert.ok(Date.now() - start < 500);
  await at("stop").click();
  await said("You stopped it");
  await write("1 + 1");
  await mistakes("No mistakes");
  await at("run").click();
  await said("It ended well");
  await write("loop { }");
  await mistakes("No mistakes");
  await at("run").click();
  await said("It stopped with an error");
  assert.match(await at("result").innerText(), /R009 .*more than 10 s/);
});

test("what is too much for a page ends only the program", async () => {
  await visit();
  const cases = [
    ['let mut a = [""]; loop { a.push("x".repeat(1000000)) }', /R009/],
    ["fn f(n: Int) -> Int { f(n + 1) + 1 }\nf(0)", /R009 .*more than 1000 calls/],
    ["fn f(n: Int) -> Int { [n].map(|x| f(x + 1))[0] + 1 }\nf(0)", /R009/],
  ];
  for (const [source, expected] of cases) {
    await write(source);
    await mistakes("No mistakes");
    await at("run").click();
    await page.waitForFunction(() => /error|ended|long/.test(document.querySelector('[data-at="said"]').textContent) && document.querySelector('[data-at="stop"]').hidden);
    assert.match(`${await at("said").innerText()} ${await at("result").innerText()}`, new RegExp(`${expected.source}|took too long`), source);
  }
  await write('for i in 0..200000 { print(f"{i} ñ") }');
  await mistakes("No mistakes");
  await at("run").click();
  await said("It ended well");
  assert.match(await at("result").innerText(), /more characters are not shown here/);
  await at("result").getByRole("button", { name: "Copy" }).click();
  await at("result").getByRole("button", { name: "Copied" }).waitFor();
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  assert.ok(copied.trimEnd().endsWith("199999 ñ"), copied.slice(-30));
});

test("what a browser does not have is explained", async () => {
  await visit();
  await write('needs exec("git")\nexec("git", ["status"]).out');
  await mistakes("No mistakes");
  await at("run").click();
  await said("It stopped with an error");
  assert.match(await at("result").innerText(), /cannot start other programs/);
});

test("arguments and input appear when a program uses them", async () => {
  await visit();
  assert.ok(await at("args-box").isHidden());
  await write("(args(), stdin().lines().len())");
  await at("args").fill("one\ntwo words");
  await at("stdin").fill("a\nb");
  await mistakes("No mistakes");
  await at("run").click();
  await said("It ended well");
  assert.match(await at("result").innerText(), /one.*two words.*2/);
});

test("a shared address has the whole project, and nothing goes to the server", async () => {
  await visit();
  await write('print(read("CHANGELOG.md").len(), "<img src=x onerror=alert(1)>")');
  await at("share").click();
  await page.waitForFunction(() => document.querySelector('[data-at="message"]').textContent.startsWith("Address copied"));
  const address = await page.evaluate(() => navigator.clipboard.readText());
  assert.match(address, /\/playground\/#code=[\w-]+$/);
  const from = site.asked.length;
  await begin();
  await page.goto(address);
  await page.waitForFunction(() => document.querySelector('[data-at="message"]').textContent.startsWith("A shared program is open"));
  assert.match(await program(), /onerror/);
  assert.equal(await at("said").innerText(), "");
  assert.ok(site.asked.slice(from).every((path) => !path.includes("code")));
  await page.goto(`${address.slice(0, -9)}`);
  await page.reload();
  await page.waitForFunction(() => /not complete/.test(document.querySelector('[data-at="message"]').textContent));
});

test("what a person wrote stays after a reload, and after an example was opened", async () => {
  await visit();
  await write("40 + 2");
  await page.waitForTimeout(600);
  await page.reload();
  await page.locator("#playground.ready").waitFor();
  assert.equal((await program()).trim(), "40 + 2");
  await at("example").selectOption({ label: "Join CSV and JSON" });
  await page.getByRole("button", { name: "Back to yours" }).waitFor();
  assert.match(await program(), /struct Order/);
  assert.match(page.url(), /#example=cookbook\/\w+$/);
  await page.getByRole("button", { name: "Back to yours" }).click();
  assert.equal((await program()).trim(), "40 + 2");
});

test("Try it opens a program of the pages with its files, in both languages", async () => {
  for (const [start, label, message] of [["/cookbook/", "Try it", "is open"], ["/es/cookbook/", "Probalo", "Se abrió"]]) {
    await page.goto(site.url + start);
    const links = page.getByRole("link", { name: label });
    assert.ok((await links.count()) > 15);
    if (start === "/cookbook/") {
      await links.first().scrollIntoViewIfNeeded();
      await picture("try-it", false);
    }
    await links.nth(12).click();
    await page.locator("#playground.ready").waitFor();
    await page.waitForFunction((text) => document.querySelector('[data-at="message"]').textContent.includes(text), message);
    assert.match(await program(), /orders\.csv/);
    await page.locator('[data-at="run"]').click();
    await page.waitForFunction(() => document.querySelector('[data-at="facts"]').textContent);
    await page.goBack();
  }
  await page.goto(`${site.url}/playground/#example=cookbook/zzz`);
  await page.waitForFunction(() => /not there any more/.test(document.querySelector('[data-at="message"]').textContent));
  assert.match(await program(), /needs write/);
});

test("a picture that a program drew can be seen", async () => {
  await page.goto(`${site.url}/examples/`);
  await page.locator('example-gallery li:has-text("Draw a picture") a[href*="#example="]').click();
  await page.locator("#playground.ready").waitFor();
  await at("run").click();
  await said("It ended well");
  await page.getByRole("button", { name: "scene.bmp" }).first().click();
  await page.waitForFunction(() => document.querySelector('[data-at="binary"] img')?.naturalWidth === 320);
  await picture("drawn");
});

test("with the keyboard alone", async () => {
  await visit();
  await at("example").focus();
  const names = [];
  for (let i = 0; i < 14; i++) {
    await page.keyboard.press("Tab");
    names.push(await page.evaluate(() => (document.activeElement.shadowRoot ? "field" : document.activeElement.textContent.trim().split(/\s/)[0])));
  }
  assert.deepEqual(names.slice(0, 5), ["Run", "Plan", "Test", "Share", "program.tanda"]);
  // Tab writes in the field, and Esc and Tab leave it.
  assert.equal(names.at(-1), "field", names.join(" "));
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(() => Boolean(document.activeElement.shadowRoot)), true);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Tab");
  assert.equal(await page.evaluate(() => Boolean(document.activeElement.shadowRoot)), false);
  await page.keyboard.press("Control+Shift+Enter");
  await said("Plan: nothing was written");
});

test("every control has a name", async () => {
  await visit("/es/playground/");
  await write("pront(1)");
  await mistakes("1 error");
  const nameless = await page.evaluate(() =>
    [...document.querySelectorAll("#playground :is(button, input, select, textarea)")]
      .filter((e) => !e.closest("[hidden]") && !(e.textContent.trim() || e.getAttribute("aria-label") || e.labels?.length))
      .map((e) => e.outerHTML),
  );
  assert.deepEqual(nameless, []);
  assert.equal(await field().getAttribute("aria-label"), "Programa");
});

/** The contrast of each text of the tool with what is behind it. */
const contrast = () => {
  const numbers = (color) => color.match(/[\d.]+/g).map(Number);
  const light = ([r, g, b]) => [r, g, b].map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const low = [];
  for (const element of document.querySelectorAll("#playground *")) {
    if (![...element.childNodes].some((node) => node.nodeType === 3 && node.textContent.trim()) || !element.checkVisibility()) continue;
    if (["SCRIPT", "OPTION", "NOSCRIPT"].includes(element.tagName)) continue;
    let behind = element;
    while (behind && (numbers(getComputedStyle(behind).backgroundColor)[3] ?? 1) === 0) behind = behind.parentElement;
    const [a, b] = [light(numbers(getComputedStyle(element).color)), light(numbers(getComputedStyle(behind ?? document.body).backgroundColor))].sort((x, y) => y - x);
    if ((a + 0.05) / (b + 0.05) < 4.5) low.push(`${element.outerHTML.slice(0, 80)} ${((a + 0.05) / (b + 0.05)).toFixed(2)}`);
  }
  return low;
};

for (const [name, options, zoom] of [
  ["phone-light", { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true }],
  ["phone-dark", { viewport: { width: 390, height: 844 }, colorScheme: "dark", hasTouch: true, isMobile: true }],
  ["700-text-150", { viewport: { width: 700, height: 800 } }, "150%"],
  ["wide-dark", { colorScheme: "dark" }],
  ["wide-text-150", { letters: 24 }],
  ["wide-changed-to-150", {}, "150%"],
]) {
  test(`it fits and can be read: ${name}`, async () => {
    await begin(options);
    await visit("/es/playground/");
    if (zoom) await page.evaluate((zoom) => (document.documentElement.style.fontSize = zoom), zoom);
    await field().scrollIntoViewIfNeeded();
    const numbers = page.locator(".cm-lineNumbers .cm-gutterElement:visible");
    await page.waitForTimeout(200);
    const [third, line] = [await numbers.nth(2).boundingBox(), await page.locator(".cm-line").nth(2).boundingBox()];
    assert.ok(Math.abs(third.y - line.y) < 2, `the number of a line is beside it: ${third.y} ${line.y}`);
    const fits = () => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    assert.ok((await fits()) <= 0, "wider than the screen");
    await page.locator(".cm-scroller").evaluate((element) => (element.scrollLeft = 0));
    await picture(`${name}-start`);
    await at("run").click();
    await said("Terminó bien");
    if (name.startsWith("phone")) {
      await page.waitForTimeout(700);
      assert.ok(await page.evaluate(() => document.querySelector('[data-at="said"]').getBoundingClientRect().top < innerHeight), "the result is not in sight");
    }
    await picture(`${name}-run`);
    assert.deepEqual(await page.evaluate(contrast), []);
    await write('needs write\npront("hola")\nwrite("a.txt", 1)');
    await mistakes("2 errores");
    await at("run").click();
    await said("Rechazado");
    await picture(`${name}-mistakes`);
    assert.deepEqual(await page.evaluate(contrast), []);
    assert.ok((await fits()) <= 0, "wider than the screen");
  });
}

test("nothing of the header is cut, at any width", async () => {
  for (const path of ["/es/playground/", "/es/tour/", "/es/", "/"]) {
    await page.goto(site.url + path);
    for (const width of [390, 479, 480, 575, 576, 700, 799, 800, 900, 1023, 1024, 1152, 1280]) {
      await page.setViewportSize({ width, height: 800 });
      const cut = await page.evaluate(() => {
        const all = [...document.querySelectorAll("header *")].filter((e) => e.checkVisibility() && e.getClientRects().length);
        return Math.max(...all.map((e) => e.getBoundingClientRect().right)) - document.documentElement.clientWidth;
      });
      assert.ok(cut <= 0, `${path} at ${width}: ${cut} pixels are cut`);
    }
  }
});

test("the search and the pages work under the content policy", async () => {
  for (const path of ["/", "/es/", "/tour/", "/benchmarks/", "/es/builtins/"]) {
    await page.goto(site.url + path);
    await page.waitForTimeout(200);
  }
  await page.goto(`${site.url}/tour/`);
  await page.keyboard.press("Control+k");
  await page.locator("dialog input").fill("struct");
  await page.locator("dialog .pagefind-ui__result, dialog [data-pagefind-ui] li").first().waitFor();
});

test("a program that writes very many files, or one endless line, does not stop the page", async () => {
  for (const [source, seen] of [['needs write("x")\nfor i in 0..100000 { write(f"x/{i}.txt", "a"); }', "100,000 files changed"], ['print("x".repeat(3000000))', "It ended well"]]) {
    await begin();
    await visit();
    await write(source);
    await at("run").click();
    await page.waitForFunction((seen) => document.body.innerText.includes(seen), seen);
    const start = Date.now();
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    assert.ok(Date.now() - start < 3000);
    // And the page still opens with what it kept.
    await page.reload();
    await page.locator("#playground.ready").waitFor();
  }
});
