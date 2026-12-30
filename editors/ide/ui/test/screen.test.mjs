// The screen in a real browser without a window, with a strict content policy. CHROMIUM is the path of the browser.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { noTanda, openBrowser, skip } from "./browser.mjs";
import { needs, programs } from "./programs.mjs";

/** @type {Awaited<ReturnType<typeof openBrowser>>} */
let browser;
before(async () => {
  if (!skip) browser = await openBrowser();
});
after(() => browser?.close());

/** @typedef {Awaited<ReturnType<typeof browser.open>>} Opened */
/** The words that a person sees @param {Opened["page"]} page @param {string} text */
const sees = (page, text) => page.getByText(text, { exact: false }).first().waitFor({ timeout: 5000 });
/** Waits until something is true in the page @param {Opened["page"]} page @param {string} what */
async function until(page, what) {
  const end = Date.now() + 5000;
  while (!(await page.evaluate(what))) {
    if (Date.now() > end) throw new Error(`never: ${what}`);
    await page.waitForTimeout(20);
  }
}
/** Says yes to what a program asks for, with the keyboard @param {Opened["page"]} page */
async function yes(page) {
  await page.locator(".ask .want").first().waitFor();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
}
/** The name of what has the focus, also inside of the screen */
const FOCUS = `(() => { let e = document.activeElement; while (e?.shadowRoot?.activeElement) e = e.shadowRoot.activeElement; return e?.getAttribute("aria-label") || e?.textContent.trim() || e?.tagName; })()`;

test("opens, edits, saves, and leaves nothing behind", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "src/prices.tanda": "let a = 1;\r\nprint(a);\r\n" } }, { language: "es" });
  await run(`await screen.open({ path: "src/prices.tanda", line: 2, column: 1 }); screen.focus()`);
  await page.keyboard.type("// hola ");
  await sees(page, "1 archivo sin guardar");
  await page.keyboard.press("Control+s");
  await until(page, `control.text("src/prices.tanda") === "let a = 1;\\r\\n// hola print(a);\\r\\n"`);
  await page.keyboard.type("x");
  await run(`await screen.dispose()`);
  assert.equal(await run(`return document.querySelector("#ide").childNodes.length`), 0);
  assert.equal(await run(`return document.adoptedStyleSheets.length + document.head.querySelectorAll("style").length`), 0);
  assert.equal(await run(`return control.running()`), 0);
  assert.match(await run(`return (await host.drafts.list({})).drafts[0].text`), /\/\/ hola xprint/);
  assert.deepEqual(complaints, []);
});

test("what was not saved is back after a crash", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.txt": "one\n" } });
  await run(`await screen.open({ path: "a.txt" }); screen.focus()`);
  await page.keyboard.type("new ");
  await until(page, `control.calls.some((call) => call.method === "drafts.save")`);
  // The page ends without a word; another one begins on the same engine.
  await run(`document.querySelector("#ide").replaceChildren(); again()`);
  await sees(page, "Nothing was lost");
  await page.getByRole("button", { name: "a.txt", exact: false }).first().waitFor();
  await run(`await screen.open({ path: "a.txt" }); screen.focus()`);
  await page.keyboard.press("Control+s");
  await until(page, `control.text("a.txt") === "new one\\n"`);
  assert.deepEqual(complaints, []);
});

test("a window that closes asks about what is not saved", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.txt": "one\n", "b.txt": "two\n" } }, { language: "es" });
  assert.equal(await run(`return await screen.leave()`), true);
  await run(`await screen.open({ path: "a.txt" }); screen.focus()`);
  await page.keyboard.type("x");
  await run(`window.left = []; for (const n of [1, 2]) void screen.leave().then((yes) => window.left.push(yes))`);
  await page.getByRole("dialog", { name: "¿Cerrar la ventana?" }).waitFor();
  assert.equal(await page.getByRole("dialog").count(), 1);
  await page.keyboard.press("Escape");
  await until(page, `window.left.join() === "false,false"`);
  await run(`window.left = []; void screen.leave().then((yes) => window.left.push(yes))`);
  await page.getByRole("button", { name: "dejar el texto para la próxima" }).click();
  await until(page, `window.left.join() === "true"`);
  assert.equal(await run(`return control.text("a.txt")`), "one\n");
  await run(`window.left = []; void screen.leave().then((yes) => window.left.push(yes))`);
  await page.getByRole("dialog").waitFor();
  await page.keyboard.press("Enter");
  await until(page, `window.left.join() === "true"`);
  assert.equal(await run(`return control.text("a.txt")`), "xone\n");
  assert.deepEqual(complaints, []);
});

test("nobody's text is lost when a file changes outside", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.txt": "one\ntwo\n", "b.txt": "b\n" } });
  await run(`await screen.open({ path: "a.txt" }); screen.focus()`);
  await run(`control.change("a.txt", "from outside\\n")`);
  await page.locator(".cm-content", { hasText: "from outside" }).waitFor();
  await page.keyboard.type("mine ");
  await run(`control.change("a.txt", "again\\n")`);
  await page.getByRole("button", { name: "See the two" }).click();
  await page.getByRole("heading", { name: "Two versions of a.txt" }).waitFor();
  assert.equal(await run(`return control.text("a.txt")`), "again\n");
  await page.getByRole("button", { name: "Keep mine" }).click();
  await run(`await screen.open({ path: "a.txt" }); screen.focus()`);
  await page.keyboard.press("Control+s");
  await until(page, `control.text("a.txt") === "mine from outside\\n"`);
  await page.keyboard.type("x");
  await run(`control.change("a.txt", null)`);
  await page.getByRole("button", { name: "Save it again" }).click();
  await until(page, `control.text("a.txt")?.includes("x")`);
  assert.deepEqual(complaints, []);
});

test("only with the keyboard: trust, permission, plan, chosen files, take back", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ examples: "en", programs });
  const before = await run(`return control.text("services/stock.json")`);
  await run(`await screen.open({ path: "services/port.tanda" }); screen.focus()`);
  await page.keyboard.press("Control+Enter");
  await sees(page, "Do you trust");
  assert.match(await page.evaluate(FOCUS), /^No/);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await sees(page, "port.tanda wants to do this");
  await sees(page, "Write files in “services”.");
  await sees(page, "Inside of this folder");
  assert.equal(await page.evaluate(FOCUS), "No");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await sees(page, "Nothing is written yet");
  assert.equal(await page.evaluate(FOCUS), "Run it");
  assert.equal(await run(`return control.text("services/stock.json")`), before);

  await page.getByRole("checkbox", { name: "Write services/orders.json" }).focus();
  await page.keyboard.press("Space");
  await page.getByRole("button", { name: "Write only these 2" }).focus();
  await page.keyboard.press("Enter");
  await sees(page, "2 files written.");
  assert.match(await run(`return control.text("services/stock.json")`), /9000/);
  assert.match(await run(`return control.text("services/orders.json")`), /8080/);
  await page.getByRole("button", { name: "Take these changes back" }).first().focus();
  await page.keyboard.press("Enter");
  await until(page, `control.text("services/stock.json") === ${JSON.stringify(before)}`);
  assert.deepEqual(complaints, []);
});

test("a run writes, tells the open files, and is undone", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ examples: "en", programs, trusted: true });
  await run(`await screen.open({ path: "services/stock.json" }); await screen.open({ path: "services/port.tanda" }); screen.focus()`);
  await page.keyboard.press("Control+Shift+Enter");
  await page.getByRole("button", { name: "Yes, always in this folder" }).click();
  await sees(page, "port.tanda finished");
  await sees(page, "Files with the new port: 3");
  await run(`await screen.open({ path: "services/stock.json" })`);
  await page.locator(".cm-content", { hasText: "9000" }).waitFor();
  await page.keyboard.press("Control+Alt+z");
  await sees(page, "These files are as before the run");
  await run(`await screen.open({ path: "services/stock.json" })`);
  await page.locator(".cm-content", { hasText: "8081" }).waitFor();
  assert.equal(await page.locator(".tab .dot").count(), 0);
  // The permission of the folder is seen, and can be taken away.
  await page.keyboard.press("Control+,");
  await page.getByRole("button", { name: "Forget: Write files in “services”." }).click();
  await sees(page, "No program has a permission that lasts.");
  assert.deepEqual(complaints, []);
});

test("a no changes nothing, and an error is shown with its place", { skip }, async () => {
  const problem = { code: "R014", message: "no file \"x\"", line: 2, column: 1, fix: null };
  const { page, run, complaints } = await browser.open({
    files: { "no.tanda": "1", "bad.tanda": "let a = 1;\nread(\"x\")" },
    trusted: true,
    programs: { "no.tanda": { needs: needs("exec", "all", "Start any program.", "Iniciar cualquier programa."), writes: { "no.tanda": "2" } }, "bad.tanda": { problems: [problem] } },
  });
  await run(`await screen.open({ path: "no.tanda" }); screen.focus()`);
  await page.keyboard.press("Control+Shift+Enter");
  await sees(page, "Tanda cannot limit what a started program does.");
  await page.keyboard.press("Escape");
  await sees(page, "You said no, so nothing ran.");
  assert.equal(await run(`return control.text("no.tanda")`), "1");
  await run(`await screen.open({ path: "bad.tanda" }); screen.focus()`);
  await page.keyboard.press("Control+Shift+Enter");
  await sees(page, "bad.tanda stopped with an error. No file changed.");
  await sees(page, "R014");
  await page.getByRole("button", { name: "line 2" }).click();
  await sees(page, "Line 2, column 1");
  assert.deepEqual(complaints, []);
});

test("a long run can be stopped", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.tanda": "1" }, trusted: true, programs: { "a.tanda": { milliseconds: 60000, writes: { b: "1" } } } });
  await run(`await screen.open({ path: "a.tanda" }); screen.focus()`);
  await page.keyboard.press("Control+Shift+Enter");
  await sees(page, "a.tanda is running");
  await page.getByRole("button", { name: "Stop" }).first().click();
  await sees(page, "Stopped. No file changed.");
  assert.equal(await run(`return control.text("b") === undefined`), true);
  assert.deepEqual(complaints, []);
});

test("tests: the result stands beside each one", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ examples: "en", programs, trusted: true });
  await run(`await screen.open({ path: "prices/raise.tanda" }); screen.focus()`);
  await page.keyboard.press("Control+Alt+Enter");
  await yes(page);
  await sees(page, "0 passed, 1 failed");
  const line = page.locator(".cm-line", { hasText: "test \"ten percent more\"" });
  await line.locator(".tested.bad", { hasText: "1100 == 1101" }).waitFor();
  await run("screen.focus()");
  await page.keyboard.type(" ");
  await line.locator(".tested.old").waitFor();
  assert.deepEqual(complaints, []);
});

test("files: make, rename, delete, bring back", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "data/a.json": "{}\n", "b.txt": "b\n" } });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Alt+1");
  await page.getByRole("treeitem", { name: "data" }).waitFor();
  await page.keyboard.press("Home");
  await page.keyboard.press("ArrowRight");
  await page.getByRole("treeitem", { name: "a.json" }).waitFor();
  await page.keyboard.press("ArrowDown");
  // The name is chosen, and not its folder or its ending.
  await page.keyboard.press("F2");
  await page.keyboard.type("c");
  await page.keyboard.press("Enter");
  await until(page, `control.text("data/c.json") === "{}\\n"`);
  await page.getByRole("treeitem", { name: "c.json" }).click();
  await page.locator(".tab", { hasText: "c.json" }).waitFor();
  await page.keyboard.press("Alt+1");
  await page.keyboard.press("Delete");
  await sees(page, "Delete “c.json”?");
  await page.getByRole("button", { name: "Delete", exact: true }).click();
  await until(page, `control.text("data/c.json") === undefined`);
  await page.getByRole("button", { name: "Bring it back" }).click();
  await until(page, `control.text("data/c.json") === "{}\\n"`);
  await page.keyboard.press("Alt+n");
  await page.keyboard.type("new/x.tanda");
  await page.keyboard.press("Enter");
  await until(page, `control.text("new/x.tanda") === ""`);
  await page.locator(".tab.on", { hasText: "x.tanda" }).waitFor();
  assert.equal(await run(`return control.text("b.txt")`), "b\n");
  assert.deepEqual(complaints, []);
});

test("finds files, commands, lines, and text in all files", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ examples: "en" });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Control+p");
  await page.keyboard.type("stck");
  await page.keyboard.press("Enter");
  await page.locator(".tab.on", { hasText: "stock.json" }).waitFor();
  await page.keyboard.press("Control+g");
  await page.keyboard.type("5");
  await page.keyboard.press("Enter");
  await sees(page, "Line 5, column 1");
  await page.keyboard.press("Control+Shift+f");
  await page.keyboard.type("getUserName");
  const hit = page.getByRole("region", { name: "users/src/names.ts" }).getByRole("button").first();
  await hit.waitFor();
  await hit.click();
  await page.locator(".tab.on", { hasText: ".ts" }).waitFor();
  assert.equal(await run(`const s = document.querySelector(".tanda-ide").shadowRoot; return (s.getSelection?.() ?? getSelection()).toString()`), "getUserName");
  await page.keyboard.press("Control+Shift+p");
  await page.keyboard.type("settings");
  await page.keyboard.press("Enter");
  await page.getByRole("heading", { name: "Settings" }).waitFor();
  assert.deepEqual(complaints, []);
});

test("the terminal has its keys, its colors, and F6 leaves it", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.txt": "" }, trusted: true });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Alt+7");
  await page.locator(".xterm").waitFor();
  await until(page, `control.calls.some((call) => call.method === "terminal.open")`);
  await page.keyboard.type("echo hola");
  await page.keyboard.press("Control+p");
  const written = await run(`return control.calls.filter((call) => call.method === "terminal.write").map((call) => call.input.text).join("")`);
  assert.equal(written, "echo hola\u0010");
  await run(`const { terminal } = control.calls.find((call) => call.method === "terminal.write").input; control.tell("terminal.data", { terminal, text: "\\x1b[38;2;200;0;0mred <b>no</b>", bytes: 10 })`);
  const red = page.locator(".xterm-rows span", { hasText: "red" });
  await red.waitFor();
  assert.equal(await red.evaluate((e) => getComputedStyle(e).color.startsWith("rgb(")), true);
  await page.keyboard.press("F6");
  assert.equal(await run(`return !document.querySelector(".tanda-ide").shadowRoot.activeElement?.closest(".xterm")`), true);
  await run("await screen.dispose()");
  assert.equal(await run(`return control.running()`), 0);
  assert.deepEqual(complaints, []);
});

test("text from outside is never HTML", { skip }, async () => {
  const bad = `<img src=x onerror="window.broken=1"><b>x</b>`;
  const { page, run, complaints } = await browser.open({
    folder: bad,
    trusted: true,
    files: { "a.tanda": `test "${bad.replaceAll('"', "'")}" { }`, "<b>x.txt": bad, "p.md": bad },
    programs: {
      "a.tanda": {
        needs: needs("write", "folder", bad, bad),
        printed: [bad],
        value: bad,
        writes: { "<b>x.txt": `${bad}${bad}`, [`<i>`]: bad },
        ran: [bad],
        tests: [{ name: bad, line: 1, ok: false, printed: bad, problem: { code: "R002", message: bad, line: 1, column: 1, fix: null } }],
      },
    },
  });
  await run(`await screen.open({ path: "a.tanda" }); screen.focus()`);
  for (const key of ["Control+Alt+Enter", "Control+Shift+Enter"]) {
    await run("screen.focus()");
    await page.keyboard.press(key);
    await page.getByRole("button", { name: "Yes, this time" }).click();
    await page.waitForTimeout(200);
  }
  await page.getByRole("button", { name: "See 2 changed files" }).click();
  await sees(page, "These files changed");
  await run(`await screen.open({ path: "<b>x.txt" }); await screen.open({ path: "p.md" })`);
  await page.keyboard.press("Control+Shift+f");
  await page.keyboard.type("onerror");
  await page.locator(".hit-lines button").first().waitFor();
  const made = await run(`return document.querySelector(".tanda-ide").shadowRoot.querySelectorAll("img, b:not([class]), i:not(.rule, [hidden])").length`);
  assert.equal(made, 0);
  assert.equal(await run("return window.broken"), undefined);
  assert.deepEqual(complaints, []);
});

test("two screens on one page do not know of each other", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.txt": "first\n" } }, { height: 1000 });
  await run(`start({ files: { "b.txt": "second\\n" }, trusted: true }, { language: "es" }, "#other")`);
  await run(`await screen.open({ path: "a.txt" }); await second.screen.open({ path: "b.txt" }); second.screen.focus()`);
  await page.keyboard.type("x");
  await page.keyboard.press("Control+s");
  await until(page, `second.control.text("b.txt") === "xsecond\\n"`);
  assert.equal(await run(`return control.text("a.txt")`), "first\n");
  await run(`await second.screen.dispose(); screen.focus()`);
  await page.keyboard.type("y");
  await page.keyboard.press("Control+s");
  await until(page, `control.text("a.txt") === "yfirst\\n"`);
  assert.deepEqual(complaints, []);
});

test("an engine that ends, and one that can do little", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.tanda": "1\n" }, trusted: true });
  await run(`await screen.open({ path: "a.tanda" })`);
  await run("control.end()");
  await sees(page, "The engine of the IDE closed.");
  await page.locator(".cm-content", { hasText: "1" }).waitFor();

  const missing = ["program.plan", "program.run", "program.test", "program.undo", "terminal.open", "search.run", "language.start", "settings.set", "trust.ask", "files.write", "files.create", "files.remove", "files.rename", "drafts.list"];
  const little = await browser.open({ files: { "a.tanda": "1\n" }, missing });
  await little.run(`await screen.open({ path: "a.tanda" })`);
  await little.page.locator(".cm-content", { hasText: "1" }).waitFor();
  for (const name of ["Run", "Plan", "Test", "Search", "Terminal", "New file"]) assert.equal(await little.page.getByRole("button", { name, exact: true }).count(), 0, name);
  assert.deepEqual([...complaints, ...little.complaints], []);
});

test("examples and the tour", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.txt": "" } }, { language: "es" });
  await page.getByRole("tab", { name: "El mismo ajuste" }).click();
  await page.getByRole("button", { name: "Agregar a esta carpeta" }).click();
  await page.locator(".tab.on", { hasText: "puerto.tanda" }).waitFor();
  assert.match(await run(`return control.text("servicios/puerto.tanda")`), /needs write/);
  await page.keyboard.press("Control+Shift+p");
  await page.keyboard.type("recorrido");
  await page.keyboard.press("Enter");
  for (let i = 1; i <= 6; i++) {
    await sees(page, `${i} de 6`);
    await page.keyboard.press("Enter");
  }
  assert.equal(await page.locator(".tour").count(), 0);
  assert.deepEqual(complaints, []);
});

test("the window around it gives colors, and gets no style back", { skip }, async () => {
  const { run, complaints } = await browser.open({ files: { "a.txt": "" } });
  await run(`document.querySelector("#ide").style.setProperty("--ide-back", "rgb(1, 2, 3)")`);
  assert.equal(await run(`return getComputedStyle(document.querySelector(".tanda-ide").shadowRoot.querySelector(".frame")).backgroundColor`), "rgb(1, 2, 3)");
  assert.equal(await run(`return document.adoptedStyleSheets.length + document.querySelectorAll("style").length`), 0);
  assert.deepEqual(complaints, []);
});

test("settings work at once", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.txt": "" } });
  await page.keyboard.press("Tab");
  await page.keyboard.press("Control+,");
  await page.getByLabel("Colors").selectOption("dark");
  await until(page, `getComputedStyle(document.querySelector(".tanda-ide")).colorScheme === "dark"`);
  await page.getByLabel("Size of the text").fill("150");
  await page.keyboard.press("Enter");
  await until(page, `parseFloat(getComputedStyle(document.querySelector(".tanda-ide").shadowRoot.querySelector(".frame")).fontSize) === 21`);
  await page.getByLabel("Language").selectOption("es");
  await page.getByRole("heading", { name: "Ajustes" }).waitFor();
  assert.equal(await run(`return document.querySelector(".tanda-ide").lang || document.querySelector(".tanda-ide").shadowRoot.querySelector("[lang]")?.lang`), "es");
  assert.deepEqual(complaints, []);
});

test("the real language server: errors, repair, completion, hover, arguments, rename, definition, uses, outline", { skip: skip || noTanda }, async () => {
  const text = "fn twice(n: Int) -> Int {\n  n * 2\n}\nlet a = twice(4);\nprint(twise(a));\n";
  const { page, run, complaints } = await browser.open({ files: { "a.tanda": text }, trusted: true, server: true });
  await run(`await screen.open({ path: "a.tanda", line: 5, column: 8 }); screen.focus()`);
  await page.locator(".cm-lintRange-error").waitFor();
  await sees(page, "1 problem");
  await page.keyboard.press("Control+.");
  await page.keyboard.press("Enter");
  await page.locator(".cm-line", { hasText: "print(twice(a));" }).waitFor();
  await sees(page, "No problems");
  await page.keyboard.press("F12");
  await sees(page, "Line 1, column 9");
  await page.keyboard.press("Control+i");
  await page.locator(".help", { hasText: "fn twice(n: Int) -> Int" }).waitFor();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Shift+F12");
  await page.getByRole("dialog", { name: "Uses of twice" }).waitFor();
  assert.equal(await page.getByRole("option").count(), 3);
  await page.keyboard.press("Escape");
  await page.keyboard.press("F2");
  await page.keyboard.press("Control+a");
  await page.keyboard.type("double");
  await page.keyboard.press("Enter");
  await sees(page, "Changed in 3 places.");
  await page.locator(".cm-line", { hasText: "print(double(a));" }).waitFor();
  await page.keyboard.press("Alt+3");
  await page.locator(".outline button", { hasText: "double" }).waitFor();
  await run("screen.focus()");
  await page.keyboard.press("Control+End");
  await page.keyboard.type("double(");
  await page.locator(".help .argument", { hasText: "n: Int" }).waitFor();
  await page.keyboard.type("1);\ndou");
  await page.getByRole("option", { name: "double" }).first().waitFor();
  assert.deepEqual(complaints, []);
});

test("formats when the language server can", { skip: skip || noTanda }, async (own) => {
  const { page, run, complaints } = await browser.open({ files: { "a.tanda": "let   a=1;\nprint( a );\n" }, trusted: true, server: true });
  await run(`await screen.open({ path: "a.tanda" }); screen.focus()`);
  await page.waitForTimeout(500);
  await page.keyboard.press("Control+Shift+p");
  await page.keyboard.type("format");
  await page.waitForTimeout(200);
  const row = page.getByRole("option", { name: "Format", exact: false }).first();
  if (!(await row.count())) return own.skip("this tanda does not format");
  await row.click();
  await page.locator(".cm-line", { hasText: /^let a = 1;$/ }).waitFor();
  assert.deepEqual(complaints, []);
});

test("autocomplete triggers cleanly while typing dot completions with real lsp", { skip: skip || noTanda }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.tanda": 'let x = "hi";\n' }, trusted: true, server: true });
  await run(`await screen.open({ path: "a.tanda" }); screen.focus()`);
  // The language server has read the file; on a busy computer a fixed wait was too short for that.
  await until(page, `control.calls.some((call) => call.method === "language.send" && call.input.message.method === "textDocument/didOpen")`);
  await page.keyboard.press("Control+End");
  await page.keyboard.type("x.");
  await page.locator(".cm-tooltip-autocomplete").waitFor({ timeout: 5000 });
  await page.locator(".cm-tooltip-autocomplete .cm-completionKind").first().waitFor({ timeout: 5000 });
  const options = await page.getByRole("option").allTextContents();
  assert.ok(options.some((text) => text.includes("len") || text.includes("upper") || text.includes("trim")), `expected string method completion, got: ${options.slice(0, 10)}`);
  assert.deepEqual(complaints, []);
});

test("a view shows its mistake, and a program with use shows none that only the language server would see", { skip: skip || noTanda }, async () => {
  const wrong = { if: "nme", code: "C020", message: "no field nme", line: 2, column: 11, fix: "name" };
  const { page, run, complaints } = await browser.open({ files: { "views/a.tanda.html": "@view row(item: Str)\n<li>{item.nme}</li>\n", "lib.tanda": "const A: Int = 1;\n", "main.tanda": 'use "lib.tanda";\nA\n' }, checks: { "views/a.tanda.html": [wrong] }, trusted: true, server: true });
  await run(`await screen.open({ path: "views/a.tanda.html" }); screen.focus()`);
  await page.locator(".cm-lintRange-error").waitFor();
  assert.equal(await page.locator(".cm-lintRange-error").textContent(), "nme");
  await sees(page, "1 problem");
  // Written right, it goes away.
  await run(`await screen.open({ path: "views/a.tanda.html", line: 2, column: 11 }); screen.focus()`);
  for (let i = 0; i < 3; i++) await page.keyboard.press("Delete");
  await page.keyboard.type("name");
  await page.locator(".cm-lintRange-error").waitFor({ state: "detached" });
  // The language server reads no files and would say that there are none here.
  await run(`await screen.open({ path: "main.tanda" }); screen.focus()`);
  await page.waitForTimeout(1000);
  assert.equal(await page.locator(".cm-lintRange-error").count(), 0);
  await sees(page, "No problems");
  assert.deepEqual(complaints, []);
});

test("an at sign opens the list of annotations of the real language server", { skip: skip || noTanda }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.tanda": "let x = 1;\n" }, trusted: true, server: true });
  await run(`await screen.open({ path: "a.tanda" }); screen.focus()`);
  await page.waitForTimeout(300);
  await page.keyboard.press("Control+End");
  await page.keyboard.type("@");
  await page.locator(".cm-tooltip-autocomplete .cm-completionKind").first().waitFor({ timeout: 5000 });
  const options = await page.getByRole("option").allTextContents();
  assert.ok(options.some((text) => text.includes("guard")), `expected annotations, got: ${options.slice(0, 10)}`);
  // And inside of the quotes, the functions that one can name
  await page.keyboard.press("Escape");
  await page.keyboard.type('limit("');
  await page.getByRole("option", { name: "body" }).waitFor({ timeout: 5000 });
  assert.deepEqual(complaints, []);
});

test("defaults to dark and English with 1-click theme and language toggles and breakpoint gutter", { skip }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.tanda": "let a = 1;\nlet b = 2;\nb\n" }, trusted: true });
  // Defaults
  const theme = await run(`return document.querySelector(".tanda-ide").dataset.theme`);
  assert.equal(theme, "dark");
  const lang = await run(`return document.querySelector(".tanda-ide").shadowRoot.querySelector(".frame").lang`);
  assert.equal(lang, "en");
  // Toggle light mode with 1 click
  await page.locator('[data-key="theme-toggle"]').click();
  await until(page, `document.querySelector(".tanda-ide").dataset.theme === "light"`);
  // Toggle ES/EN with 1 click
  await page.locator('[data-key="lang-toggle"]').click();
  await until(page, `document.querySelector(".tanda-ide").shadowRoot.querySelector(".frame").lang === "es"`);
  await page.locator('[data-key="lang-toggle"]').click();
  await until(page, `document.querySelector(".tanda-ide").shadowRoot.querySelector(".frame").lang === "en"`);
  // Toggle breakpoint in gutter and see it in Debug tab
  await run(`await screen.open({ path: "a.tanda" }); screen.focus()`);
  await page.locator(".cm-bp-gutter .cm-gutterElement").first().click();
  await page.locator(".cm-bp-gutter .bp-dot").first().waitFor();
  await page.keyboard.press("Alt+8");
  await sees(page, "a.tanda:1");
  assert.deepEqual(complaints, []);
});

test("no ruled-paper stripes, ghost text works with Tab, fonts and opacity update CSS vars", { skip: skip || noTanda }, async () => {
  const { page, run, complaints } = await browser.open({ files: { "a.tanda": 'let x = "hi";\n' }, trusted: true, server: true });
  await run(`await screen.open({ path: "a.tanda" }); screen.focus()`);
  // 1. Flat editor background (zero repeating-linear-gradient!)
  const bg = await run(`const sr = document.querySelector(".tanda-ide").shadowRoot; return getComputedStyle(sr.querySelector(".cm-content")).backgroundImage`);
  assert.equal(bg, "none", `expected clean flat .cm-content background, got: ${bg}`);

  // 2. Ghost text on Tanda starter (`struct `) and Tab accept
  await page.keyboard.press("Control+End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("struct ");
  await page.locator(".cm-ghost").waitFor({ timeout: 5000 });
  const ghostText = await page.locator(".cm-ghost").textContent();
  assert.ok(ghostText && ghostText.includes("Name {"), `expected struct ghost text, got: ${ghostText}`);
  await page.keyboard.press("Tab");
  await page.locator(".cm-line", { hasText: "struct Name {" }).waitFor({ timeout: 5000 });

  // 3. Inline ghost preview on typing `x.l` (LSP completion suffix)
  await page.keyboard.press("Control+End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("x.l");
  await page.waitForTimeout(350);
  const dotGhost = (await page.locator(".cm-ghost").count()) > 0 ? ((await page.locator(".cm-ghost").textContent()) ?? "") : "";
  const popupVisible = (await page.locator(".cm-tooltip-autocomplete").count()) > 0;
  assert.ok(dotGhost.length > 0 || popupVisible, "expected inline ghost preview or completion popup for x.l");

  // 4. Changing uiFont / codeFont updates CSS vars
  await page.keyboard.press("Control+,");
  await page.locator('[data-key="uiFont"]').selectOption("Geist");
  await until(page, `document.querySelector(".tanda-ide").style.getPropertyValue("--ide-font").includes("Tanda Geist")`);
  await page.locator('[data-key="codeFont"]').selectOption("Fira Code");
  await until(page, `document.querySelector(".tanda-ide").style.getPropertyValue("--ide-code").includes("Tanda Fira Code")`);

  // 5. Changing opacity via glass popover updates --window-opacity
  await page.locator('[data-key="glass-toggle"]').click();
  await page.getByRole("button", { name: /Clear 80%/ }).click();
  await until(page, `document.querySelector(".tanda-ide").style.getPropertyValue("--window-opacity") === "80%"`);
  assert.deepEqual(complaints, []);
});

test("native code is a setting that is off until the person turns it on", { skip }, async () => {
  for (const [language, label] of /** @type {["en" | "es", string][]} */ ([["en", "Run and test as native code (--native)"], ["es", "Ejecutar y probar como código nativo (--native)"]])) {
    const { page, run, complaints } = await browser.open({ trusted: true }, { language });
    await page.keyboard.press("Tab");
    await page.keyboard.press("Control+,");
    const box = page.getByRole("checkbox", { name: label });
    assert.equal(await box.isChecked(), false);
    await box.check();
    await until(page, `control.calls.some((call) => call.method === "settings.set")`);
    assert.equal(await run(`return (await host.settings.get({})).settings.native`), true);
    assert.deepEqual(complaints, []);
  }
});

const axe = readFileSync(fileURLToPath(new URL("../node_modules/axe-core/axe.min.js", import.meta.url)), "utf8");
for (const [language, dark, width, textSize] of /** @type {["en" | "es", boolean, number, number][]} */ ([["en", false, 1200, 100], ["es", true, 1200, 100], ["es", false, 700, 150], ["en", true, 700, 100]])) {
  test(`accessible: ${language}, ${dark ? "dark" : "light"}, ${width} px, text ${textSize} %`, { skip }, async () => {
    const { page, run, complaints } = await browser.open({ examples: language, programs, trusted: true, settings: { textSize } }, { language, dark, width });
    await page.evaluate(axe);
    const look = async (/** @type {string} */ where) => {
      await page.waitForTimeout(150);
      const found = await run(`const { violations } = await axe.run(document, { rules: { "page-has-heading-one": { enabled: false }, region: { enabled: false } } }); return violations.map(({ id, nodes }) => [id, ...nodes.slice(0, 4).map((n) => n.target.flat().join(" ") + " " + (n.any[0]?.message ?? ""))])`);
      assert.deepEqual(found, [], where);
      const wide = await run(`const f = document.querySelector(".tanda-ide").shadowRoot.querySelector(".frame"); return [document.documentElement.scrollWidth > innerWidth, f.scrollWidth > f.clientWidth, [...f.querySelectorAll(".top, .view:not([hidden], .code-view)")].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className)]`);
      assert.deepEqual(wide, [false, false, []], where);
    };
    const [program, prices] = language === "en" ? ["services/port.tanda", "prices/raise.tanda"] : ["servicios/puerto.tanda", "precios/aumento.tanda"];
    await look("first screen");
    await run(`await screen.open({ path: ${JSON.stringify(program)} }); screen.focus()`);
    await look("editor");
    await page.keyboard.press("Control+Enter");
    await page.getByRole("dialog").or(page.getByRole("alertdialog")).waitFor();
    await look("permission");
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    await page.locator(".gather").waitFor();
    await look("plan");
    await run(`await screen.open({ path: ${JSON.stringify(prices)} }); screen.focus()`);
    await page.keyboard.press("Control+Alt+Enter");
    await yes(page);
    await page.locator(".test-list").waitFor();
    await look("tests");
    await page.keyboard.press("Alt+7");
    await page.locator(".xterm").waitFor();
    await look("terminal");
    await page.keyboard.press("F6");
    await page.keyboard.press("Control+Shift+f");
    await page.keyboard.type("port");
    await page.locator(".hit-lines button").first().waitFor();
    await look("search");
    await page.keyboard.press("Alt+1");
    await look("files");
    await page.keyboard.press("Control+,");
    await look("settings");
    await page.keyboard.press("Control+Shift+p");
    await look("commands");
    await page.keyboard.press("Escape");
    assert.deepEqual(complaints, []);
  });
}
