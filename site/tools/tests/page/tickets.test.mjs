// The sample app and hostile text, in a browser. usage: TANDA=path/to/tanda npm run test:page
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { cpSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const tanda = resolve(process.env.TANDA ?? here("../../../../target/debug/tanda"));
const folder = mkdtempSync(join(tmpdir(), "tanda-tickets-"));
const running = [];
let browser, app, places;

const start = (...args) =>
  new Promise((done, fail) => {
    const child = spawn(tanda, ["--allow-listen=127.0.0.1:0", "--seconds", "0", ...args], { cwd: folder });
    running.push(child);
    child.stdout.on("data", (text) => /http:\S+/.test(text) && done(String(text).match(/http:\S+/)[0]));
    child.stderr.on("data", (text) => fail(new Error(String(text))));
  });

// Every place of a view that takes a text
const PLACES = `@view card(title: Str, children: HtmlNode)
<section title={title}><h2>{title}</h2>{children}</section>

@view places(q: Str)
<!doctype html>
<html lang="en"><head><title>{q}</title><meta name="description" content={q}><style>.a::before { color: @{q}; } #end { width: 7px }</style></head><body>
<p id="text">{q}</p>@for one in [q, q] { <i>{one}</i> }<!-- a comment --><textarea>{q}</textarea><select><option value={q}>{q}</option></select>
<input id="value" value={q}><input value="a {q} b" title='{q}' placeholder={q} class={[q, "x"]} data-q={q}>
<a href={q}>all of it</a><a href="{q}">quoted</a><a href="/find?q={q}&r=1">a part</a><a href="/{q}/x">a path</a><a href="#{q}">here</a>
<img alt={q} src={q}><form action={q}><button formaction={q} name="{q}">go</button></form>
<p style="color: {q}; width: 1px">style</p><svg><text>{q}</text><a href={q}><title>{q}</title></a></svg>
<Card title={q}><b>{q}</b></Card><math><mi>{q}</mi></math><noscript>{q}</noscript>
@later { <p id="later" title={q}>{q}</p> } @else { <p>{q}</p> }
<script type="application/json" id="data">@{[q]}</script>
<p id="end">end</p></body></html>
`;

before(async () => {
  cpSync(here("../../../../examples/tickets"), join(folder, "examples/tickets"), { recursive: true });
  writeFileSync(join(folder, "places.tanda.html"), PLACES);
  writeFileSync(join(folder, "places.tanda"), `needs listen\nimport web;\nuse "places.tanda.html";\n@page("/")\nfn home(q: Str) -> HtmlNode { places(q) }\nweb_serve("127.0.0.1:0")\n`);
  [app, places] = await Promise.all([start("examples/tickets/app.tanda"), start("places.tanda")]);
  browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--no-sandbox"] });
});
after(async () => {
  await browser?.close();
  running.forEach((child) => child.kill());
  rmSync(folder, { recursive: true, force: true });
});

for (const javaScriptEnabled of [true, false]) {
  test(`the tickets from an account to the end, ${javaScriptEnabled ? "with" : "without"} JavaScript`, async () => {
    const context = await browser.newContext({ javaScriptEnabled });
    const page = await context.newPage();
    const wrong = [];
    page.on("pageerror", (error) => wrong.push(String(error)));
    page.on("console", (message) => message.type() === "error" && !/status of 4\d\d/.test(message.text()) && wrong.push(message.text()));
    const name = javaScriptEnabled ? "ana" : "leo";

    await page.goto(`${app}/tickets/new`);
    assert.match(page.url(), /\/signin\?next=\/tickets\/new$/);
    await page.goto(`${app}/signup`);
    await page.fill("[name=name]", name);
    await page.fill("[name=password]", "short");
    await page.click("main button");
    await page.locator(".wrong").waitFor();
    assert.deepEqual([await page.textContent(".wrong"), await page.inputValue("[name=name]")], ["At least 12 letters", name]);
    await page.fill("[name=password]", "correct horse battery");
    await page.click("main button");
    await page.locator("text=Sign out").waitFor();

    await page.click("nav >> text=New");
    await page.fill("[name=title]", "The <printer>");
    await page.fill("[name=hours]", "1.5");
    await page.click("main button");
    await page.locator("h1:text-is('The <printer>')").waitFor();
    await page.fill("[name=text]", "Who & why?");
    await page.click("text=Add note");
    await page.locator("blockquote:has-text('Who & why?')").waitFor();
    assert.equal(await page.inputValue("[name=text]"), "");
    await page.selectOption("select", "waiting");
    await page.fill("[name=waiting_for]", "the shop");
    await page.click("text=Change");
    await page.locator(".badge:text-is('waiting for the shop')").waitFor();
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, `ticket-${name}.png`) });

    await page.click("nav >> text=All");
    await page.fill("[type=search]", "PRINT");
    await page.click("text=Search");
    await page.locator("caption:text-is('Hours')").waitFor();
    assert.ok((await page.textContent("table")).includes(`${name}`));
    if (process.env.SHOTS) await page.screenshot({ path: join(process.env.SHOTS, `list-${name}.png`) });

    await page.click("text=The <printer>");
    await page.click("text=Remove this ticket");
    await page.locator("text=Nothing here.").waitFor();
    await page.click("text=Sign out");
    await page.locator("text=Sign in").waitFor();
    assert.deepEqual(wrong, []);
    await context.close();
  });
}

const HOSTILE = [
  "<script>pwned()</script>", "</title></style></textarea></noscript></script><script>pwned()</script>", "\"><img src=x onerror=pwned()>", "' onmouseover='pwned()' x='",
  " onfocus=pwned() autofocus ", "javascript:pwned()", " \tjava\nscript:pwned()", "JaVaScRiPt&colon;pwned()", "data:text/html,<script>parent.pwned()</script>", "//evil.example/x.js",
  "red; } body { display: none } a {", "red;background:url(javascript:pwned())", "expression(pwned())", "*/ } </style><svg onload=pwned()>", "--><svg/onload=pwned()>", "]]><svg/onload=pwned()>",
  "<!--<script>", "&lt;script&gt;pwned()&lt;/script&gt;", "&#x3c;img src=x onerror=pwned()&#x3e;", "{pwned()}", "@{pwned()}", "`${pwned()}`", "\u2028pwned()\u2029", "\u0000<\u0000script>pwned()",
  "<!--/tanda-later 1--><script>pwned()</script>", "</template><script>pwned()</script>", "&r=2#x?y=%00%0d%0a", "../../etc/passwd", "\\\"-pwned()-\"", "+ADw-script+AD4-pwned()+ADw-/script+AD4-", "ñ😀\u202e",
];

/** The page without its texts: each element with the names of its attributes. */
const shape = (page) => page.evaluate(() => [...document.querySelectorAll("*")].map((e) => [e.nodeName, ...e.getAttributeNames().sort()].join(" ")));

test("hostile text changes nothing but text, in every place of a view", async () => {
  const page = await browser.newPage();
  // The policy of the page would stop most scripts by itself. Here the escaping has to be enough.
  await page.context().route("**/*", async (route) => {
    if (!route.request().url().startsWith(places)) return route.abort();
    const response = await route.fetch();
    const { "content-security-policy": policy, ...headers } = response.headers();
    if (route.request().isNavigationRequest()) assert.ok(policy);
    return route.fulfill({ response, headers });
  });
  const pwned = [];
  await page.exposeFunction("pwned", () => pwned.push(page.url()));
  page.on("dialog", (dialog) => (pwned.push("dialog"), dialog.dismiss()));
  const open = async (q) => {
    await page.goto(`${places}/?q=${encodeURIComponent(q)}`);
    await page.locator("#later").waitFor({ state: "attached" });
  };
  await open("plain");
  const plain = await shape(page);
  for (const q of HOSTILE) {
    await open(q);
    assert.deepEqual(await shape(page), plain, JSON.stringify(q));
    const seen = await page.evaluate(() => {
      const [value, data] = [document.querySelector("#value").value, JSON.parse(document.querySelector("#data").textContent)[0]];
      const protocols = [...document.querySelectorAll("[href], [src], [action], [formaction]")].flatMap((e) =>
        ["href", "src", "action", "formaction"].filter((n) => e.hasAttribute(n)).map((n) => new URL(e.getAttribute(n), location.href)).map((url) => url.protocol),
      );
      for (const link of document.querySelectorAll("a, button")) link.addEventListener("click", (event) => event.preventDefault());
      for (const e of document.querySelectorAll("*")) for (const name of ["click", "mouseover", "focus", "load", "error"]) e.dispatchEvent(new Event(name, { cancelable: true }));
      const part = new URL(document.querySelectorAll("a")[2].href);
      return { value, data, protocols, end: getComputedStyle(document.querySelector("#end")).width !== "auto" && document.body.offsetHeight > 0, names: [...part.searchParams.keys()], q: part.searchParams.get("q") };
    });
    // A field without line breaks takes them out by itself, and no HTML can hold a zero.
    const kept = q.replaceAll("\0", "\ufffd");
    assert.deepEqual([seen.value, seen.data], [kept.replace(/[\r\n]/g, ""), q], JSON.stringify(q));
    assert.deepEqual([seen.names, seen.q], [["q", "r"], q], JSON.stringify(q));
    assert.ok(seen.end);
    assert.ok(seen.protocols.every((p) => ["http:", "https:", "about:"].includes(p)), `${JSON.stringify(q)}: ${seen.protocols}`);
  }
  assert.deepEqual(pwned, []);
  await page.close();
});
