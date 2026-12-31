// What the script of a page does with the answer of an action, in a browser. usage: TANDA=path/to/tanda npm run test:page
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, before, beforeEach, test } from "node:test";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const script = readFileSync(new URL("../../../../crates/std/src/page.js", import.meta.url), "utf8");
let browser, server, page, home, answers, asked;

before(async () => {
  server = createServer((request, response) => {
    if (request.method === "GET") return response.setHeader("Content-Type", "text/html; charset=utf-8").end(`<!doctype html><body>${home}<script>${script}</script>`);
    let body = "";
    request.on("data", (part) => (body += part)).on("end", async () => {
      // What a browser sends by itself is no JSON.
      asked.push(body && request.headers["content-type"] === "application/json" ? JSON.parse(body) : body || null);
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

test("a form with files is sent as multipart when the form or its button says so", async () => {
  const sends = async (more, button) => {
    await visit(`<form data-tanda-action="/save" action="/save" method="post"${more}><input name="a" value="1"><input type="file" name="f"><button${button}>go</button></form>`);
    await page.setInputFiles("[name=f]", { name: "n.txt", mimeType: "text/plain", buffer: Buffer.from("hello") });
    answers.push([200, "<p>ok</p>"]);
    asked = [];
    await click("button");
    return asked[0];
  };
  const multipart = ` enctype="multipart/form-data"`;
  const by = ` formenctype="multipart/form-data"`;
  assert.match(await sends(multipart, ""), /filename="n\.txt"[\s\S]*hello/);
  assert.match(await sends("", by), /filename="n\.txt"[\s\S]*hello/);
  assert.match(await sends(` enctype="Multipart/Form-Data"`, ""), /filename="n\.txt"/);
  // Without it, and when the button says another one, no file goes.
  assert.deepEqual(await sends("", ""), { a: "1" });
  assert.deepEqual(await sends(multipart, ` formenctype="application/x-www-form-urlencoded"`), { a: "1" });
});

// Actions of fields: on:input and on:change.
// For an answer that the server sends when this file says so: the page listens before it is let go.
const listen = async () => {
  // In braces, so that evaluate does not wait for the event itself.
  await page.evaluate(() => {
    window.heard = new Promise((done) => document.addEventListener("tanda:update", () => done(), { once: true }));
  });
  return () => page.evaluate(() => window.heard);
};
const field = (more = "", event = "input") => `<input name="q" data-tanda-action="/go" data-tanda-event="${event}"${more}>`;
const caret = () => page.evaluate(() => [document.activeElement.name, document.activeElement.value, document.activeElement.selectionStart, document.activeElement.selectionEnd]);
const held = () => {
  let go;
  return [new Promise((ready) => (go = ready)), () => go()];
};
const asks = async (count) => {
  for (let i = 0; asked.length < count && i < 200; i++) await page.waitForTimeout(10);
  assert.equal(asked.length, count);
};

test("typing is sent once, when it stops", async () => {
  await visit(`<main id="m">${field(' data-in="notes" data-tanda-target="#n"')}<p id="n">0</p></main>`);
  answers.push([200, `<p id="n">1</p>`]);
  const done = updated();
  await page.locator("[name=q]").pressSequentially("abc", { delay: 40 });
  await done;
  await page.waitForTimeout(500);
  assert.deepEqual(asked, [{ in: "notes", q: "abc" }]);
  assert.equal(await page.textContent("#n"), "1");
  assert.deepEqual(await caret(), ["q", "abc", 3, 3]);
});

test("a change is sent at once, with the name and the value of its field", async () => {
  await visit(`<main id="m"><input type="checkbox" name="done" data-tanda-action="/go" data-tanda-event="change" data-tanda-target="#n" data-id="7">
    <select name="s" data-tanda-action="/go" data-tanda-event="change" data-tanda-target="#n"><option>a</option><option>b</option></select><p id="n">0</p></main>`);
  answers.push([200, `<p id="n">1</p>`], [200, `<p id="n">2</p>`], [200, `<p id="n">3</p>`]);
  await page.check("[name=done]");
  await asks(1);
  await page.uncheck("[name=done]");
  await asks(2);
  await page.selectOption("[name=s]", "b");
  await asks(3);
  assert.deepEqual(asked, [{ id: "7", done: "on" }, { id: "7" }, { s: "b" }]);
});

test("a change of a tick is answered by the server, also when it says no", async () => {
  const box = `<main id="m"><input type="checkbox" name="done" data-tanda-action="/go" data-tanda-event="change"></main>`;
  await visit(box);
  answers.push([200, box]);
  const done = updated();
  // check() would complain that the tick went away again.
  await page.click("[name=done]");
  await done;
  assert.equal(await page.isChecked("[name=done]"), false);
});

test("an action on a form hears its fields, and sends all of them", async () => {
  await visit(`<form id="f" data-tanda-action="/go" data-tanda-event="input" data-tanda-target="#n"><input name="a"><input name="b" value="2"></form><p id="n">0</p>`);
  answers.push([200, `<p id="n">1</p>`], [200, `<p id="n">2</p>`]);
  await page.fill("[name=a]", "1");
  await asks(1);
  // Enter sends what is waiting, and does not load the page again.
  await page.evaluate(() => (window.still = true));
  await page.fill("[name=a]", "3");
  await page.press("[name=a]", "Enter");
  await asks(2);
  await page.waitForTimeout(500);
  assert.deepEqual(asked, [{ a: "1", b: "2" }, { a: "3", b: "2" }]);
  assert.ok(await page.evaluate(() => window.still));
});

test("a submit takes the place of the typing that waits", async () => {
  await visit(`<form id="f" data-tanda-action="/go" data-tanda-event="submit">${field()}</form>`);
  answers.push([200, `<p id="f">sent</p>`]);
  // In one step: on a slow computer the wait of the typing could end between two, and its answer takes the field away.
  await page.evaluate(() => {
    const q = document.querySelector("[name=q]");
    q.value = "x";
    q.dispatchEvent(new Event("input", { bubbles: true }));
    q.form.requestSubmit();
  });
  await page.waitForTimeout(600);
  assert.equal(asked.length, 1);
});

// The answer says nothing about the value, or says what was sent. Either way what is typed stays.
for (const [name, echo] of [["no value", ""], ["the old value", ' value="ab"']]) {
  test(`an answer with ${name} leaves what was typed since, and the cursor`, async () => {
    await visit(`<main id="m">${field()}<p>0</p></main>`);
    const [wait, go] = held();
    answers.push([200, `<main id="m">${field(echo)}<p>1</p></main>`, wait], [200, `<main id="m">${field()}<p>2</p></main>`, new Promise(() => {})]);
    await page.locator("[name=q]").pressSequentially("ab");
    await asks(1);
    await page.locator("[name=q]").pressSequentially("cd");
    await page.evaluate(() => document.activeElement.setSelectionRange(1, 3));
    const done = await listen();
    go();
    await done();
    assert.equal(await page.textContent("p"), "1");
    assert.deepEqual(await caret(), ["q", "abcd", 1, 3]);
    // Also when what was typed has been sent since.
    await asks(2);
    assert.deepEqual(await caret(), ["q", "abcd", 1, 3]);
  });
}

test("an answer does not overwrite what a newer request has taken along", async () => {
  await visit(`<main id="m">${field()}<p>0</p></main>`);
  const [wait, go] = held();
  answers.push([200, `<main id="m">${field(' value="a"')}<p>1</p></main>`, wait], [200, "", new Promise(() => {})]);
  await page.fill("[name=q]", "a");
  await asks(1);
  await page.fill("[name=q]", "ab");
  await asks(2);
  const done = await listen();
  go();
  await done();
  assert.equal(await page.inputValue("[name=q]"), "ab");
});

test("a field that goes back to what it was, while its answer is under way, stays so", async () => {
  await visit(`<main id="m">${field()}</main>`);
  const [wait, go] = held();
  answers.push([200, `<main id="m">${field(' value="x"')}</main>`, wait], [200, "", new Promise(() => {})]);
  await page.fill("[name=q]", "x");
  await asks(1);
  await page.fill("[name=q]", "");
  const done = await listen();
  go();
  await done();
  assert.equal(await page.inputValue("[name=q]"), "");
});

test("what the server changes in a field that nobody touched since is taken", async () => {
  await visit(`<main id="m">${field("", "change")}</main>`);
  answers.push([200, `<main id="m">${field(' value="A"', "change")}</main>`]);
  const done = updated();
  await page.fill("[name=q]", "a");
  await page.press("[name=q]", "Tab");
  await done;
  assert.equal(await page.inputValue("[name=q]"), "A");
});

test("the late answer to older typing is left out", async () => {
  await visit(`${field(' data-tanda-target="#n"')}<p id="n">0</p>`);
  const [wait, go] = held();
  answers.push([200, `<p id="n">1</p>`, wait], [200, `<p id="n">2</p>`]);
  await page.fill("[name=q]", "a");
  await asks(1);
  const done = updated();
  await page.fill("[name=q]", "ab");
  await done;
  go();
  await page.waitForTimeout(200);
  assert.equal(await page.textContent("#n"), "2");
});

test("a mistake that is found while typing does not move the focus", async () => {
  await visit(`<main id="m">${field()}<input name="other"></main>`);
  answers.push([422, `<main id="m">${field()}<input name="other" aria-invalid="true"></main>`]);
  const done = updated();
  await page.fill("[name=q]", "a");
  await done;
  assert.equal((await caret())[0], "q");
});

test("a view with on:input and on:change asks its own server", async () => {
  const folder = mkdtempSync(join(tmpdir(), "tanda-typing-"));
  writeFileSync(join(folder, "v.tanda.html"), `@view found(q: Str, big: Bool)
<main id="m" data-tanda-island="m">
<input name="q" on:input="/search">
<form on:change="/search"><input type="checkbox" name="big" checked={big}></form>
<p>{q}:{str(big)}</p>
</main>
`);
  writeFileSync(join(folder, "app.tanda"), `needs listen
import web;
use "v.tanda.html";
struct Search { q: Str = "", big: Bool = false }
@page("/") fn home() -> HtmlNode { found("", false) }
@action("/search") fn search(s: Search) -> HtmlNode { found(s.q, s.big) }
web_serve("127.0.0.1:0");
`);
  const tanda = resolve(process.env.TANDA ?? fileURLToPath(new URL("../../../../target/debug/tanda", import.meta.url)));
  const child = spawn(tanda, ["--allow-listen=127.0.0.1:0", "--seconds", "0", "app.tanda"], { cwd: folder });
  try {
    const url = await new Promise((done, fail) => {
      child.stdout.on("data", (text) => /http:\S+/.test(text) && done(String(text).match(/http:\S+/)[0]));
      child.stderr.on("data", (text) => fail(new Error(String(text))));
    });
    await page.goto(url);
    await page.locator("[name=q]").pressSequentially("tea");
    await page.waitForFunction(() => document.querySelector("p").textContent === "tea:false");
    assert.deepEqual(await caret(), ["q", "tea", 3, 3]);
    await page.check("[name=big]");
    await page.waitForFunction(() => document.querySelector("p").textContent === ":true");
    assert.equal(await page.inputValue("[name=q]"), "tea");
  } finally {
    child.kill();
    rmSync(folder, { recursive: true, force: true });
  }
});

// Around the edges of the above.
const marks = (action, kind, target = "#o") => `data-tanda-action="${action}" data-tanda-event="${kind}" data-tanda-target="${target}"`;
const urls = () => page.evaluate(() => window.urls);
// What the page asked for, in the order in which it did.
const note = () =>
  page.evaluate(() => {
    window.urls = [];
    const ask = window.fetch;
    window.fetch = (url, how) => (window.urls.push(url), ask(url, how));
  });

for (const kind of ["input", "change"]) {
  test(`the buttons of a form with on:${kind} and no action still send it`, async () => {
    await visit(`<form method="post" ${marks("/go", kind)}><input name="q"><button name="b" value="save">Save</button><button formaction="/other">Other</button></form><p id="o"></p>`);
    const gone = [];
    page.on("request", (r) => r.isNavigationRequest() && gone.push([new URL(r.url()).pathname, r.postData()]));
    answers.push([200, "<i></i>"], [200, "<i></i>"], [200, "<i></i>"], [200, "<i></i>"]);
    await page.fill("[name=q]", "x");
    await Promise.all([page.waitForNavigation(), page.click("text=Save")]);
    assert.deepEqual(gone.at(-1), ["/", "q=x&b=save"]);
  });
}

test("a click sends the typing that waits first", async () => {
  await visit(`<input name="t" ${marks("/draft", "input")}><button id="pub" ${marks("/publish", "click")}>p</button><p id="o"></p>`);
  await note();
  answers.push([200, `<p id="o">1</p>`], [200, `<p id="o">2</p>`]);
  await page.fill("[name=t]", "final");
  await page.click("#pub");
  await asks(2);
  await page.waitForTimeout(500);
  assert.deepEqual(await urls(), ["/draft", "/publish"]);
  assert.deepEqual(asked, [{ t: "final" }, {}]);
});

test("typing that waits is sent when the page is left", async () => {
  await visit(`<input name="t" ${marks("/draft", "input")}><a href="/next">go</a><p id="o"></p>`);
  answers.push([200, `<p id="o">1</p>`]);
  await page.fill("[name=t]", "final");
  await Promise.all([page.waitForNavigation(), page.click("a")]);
  await asks(1);
  assert.deepEqual(asked, [{ t: "final" }]);
  // And without a click.
  await visit(`<input name="t" ${marks("/draft", "input")}><p id="o"></p>`);
  answers.push([200, `<p id="o">1</p>`]);
  await page.fill("[name=t]", "other");
  await page.reload();
  await asks(2);
});

test("a change around a field does not take its typing away", async () => {
  await visit(`<div ${marks("/save", "change")}><input name="q" ${marks("/search", "input")}></div><input name="other"><p id="o"></p>`);
  await note();
  answers.push([200, `<p id="o">1</p>`], [200, `<p id="o">2</p>`]);
  // In one step, so that no pause between two letters sends the search early.
  await page.fill("[name=q]", "abc");
  await page.keyboard.press("Tab");
  await asks(2);
  assert.deepEqual([await urls(), asked], [["/search", "/save"], [{ q: "abc" }, { q: "abc" }]]);
});

test("a later answer to something else does not empty a box that was searched in", async () => {
  const view = `<main id="m"><input name="q" value="" ${marks("/search", "input", "#found")}><p id="found"></p><button id="other" ${marks("/other", "click", "#m")}>o</button></main>`;
  await visit(view);
  answers.push([200, `<p id="found">r</p>`], [200, view]);
  await page.fill("[name=q]", "long search");
  await page.waitForFunction(() => document.querySelector("#found").textContent === "r");
  await page.click("#other");
  await page.waitForFunction(() => document.querySelector("#found").textContent === "");
  assert.equal(await page.inputValue("[name=q]"), "long search");
});

test("an older answer for a whole part does not overwrite newer results inside of it", async () => {
  const view = (title, found) => `<main id="m"><h1>${title}</h1><input name="q" ${marks("/search", "input", "#found")}><p id="found">${found}</p><button id="slow" ${marks("/slow", "click", "#m")}>s</button></main>`;
  await visit(view("a", "none"));
  const [wait, go] = held();
  answers.push([200, view("b", "OLD"), wait], [200, `<p id="found">NEW</p>`]);
  await page.click("#slow");
  await page.fill("[name=q]", "abc");
  await page.waitForFunction(() => document.querySelector("#found").textContent === "NEW");
  const done = await listen();
  go();
  await done();
  assert.deepEqual([await page.textContent("h1"), await page.textContent("#found")], ["b", "NEW"]);
  assert.equal(await page.inputValue("[name=q]"), "abc");
});

test("a password is not sent while it is typed", async () => {
  await visit(`<form action="/login" ${marks("/check", "input")}><input name="user"><input type="password" name="pw"></form><input type="password" name="alone" ${marks("/alone", "change")}><p id="o"></p>`);
  answers.push([200, `<p id="o">1</p>`]);
  await page.fill("[name=pw]", "secret");
  await page.fill("[name=alone]", "secret");
  await page.keyboard.press("Tab");
  await page.fill("[name=user]", "ann");
  await asks(1);
  await page.waitForTimeout(500);
  assert.deepEqual(asked, [{ user: "ann" }]);
  assert.equal(await page.inputValue("[name=pw]"), "secret");
});

// Without moveBefore a browser loses the focus of what is moved.
for (const moves of [true, false]) {
  test(`a message that comes and goes between fields leaves the next one alone, ${moves ? "with" : "without"} moveBefore`, async () => {
    const view = (wrong) => `<form id="f" ${marks("/v", "input", "#f")}><div><input name="a"></div>${wrong}<div><input name="b"></div></form>`;
    await visit(view(""));
    if (!moves) await page.evaluate(() => (Element.prototype.moveBefore = undefined));
    for (const wrong of ["<div>a is too short</div>", ""]) {
      const [wait, go] = held();
      answers.push([200, view(wrong), wait], [200, view(wrong), new Promise(() => {})]);
      const count = asked.length;
      await page.fill("[name=a]", wrong ? "x" : "xy");
      await asks(count + 1);
      await page.click("[name=b]");
      await page.fill("[name=b]", wrong ? "typed" : "typed more");
      await page.evaluate(() => document.activeElement.setSelectionRange(1, 3));
      const done = await listen();
      go();
      await done();
      assert.deepEqual(await caret(), ["b", wrong ? "typed" : "typed more", 1, 3]);
      assert.equal(await page.locator("#f > div").count(), wrong ? 3 : 2);
      await asks(count + 2);
    }
  });
}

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
