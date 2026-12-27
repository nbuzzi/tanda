// The built program from its start to its end, with a real folder, a real engine and a real window.
// PROGRAM=path of tanda-ide, PICTURES=folder for pictures to look at. On Linux: dbus-run-session xvfb-run node --test test/app.test.mjs
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { after, test } from "node:test";
import { alive, endAll, family, memory, pause, start } from "./window.mjs";

const PROGRAM = resolve(process.env.PROGRAM ?? "");
if (!process.env.PROGRAM || !existsSync(PROGRAM)) throw new Error("PROGRAM is the path of tanda-ide");
const pictures = process.env.PICTURES;
const windows = process.platform === "win32";

const temp = realpathSync.native(mkdtempSync(join(tmpdir(), "tanda-window-")));
// Nothing of the person is read or changed.
for (const [name, folder] of Object.entries({ APPDATA: "roaming", LOCALAPPDATA: "local", XDG_CONFIG_HOME: "config", XDG_DATA_HOME: "share", XDG_CACHE_HOME: "cache" })) {
  process.env[name] = join(temp, folder);
  mkdirSync(join(temp, folder));
}
after(async () => {
  await endAll();
  await pause(500);
  rmSync(temp, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
});

const PROGRAM_TEXT = `// Raises all prices by ten percent.
needs write("data")

fn raised(price: Int) -> Int {
  price + price * 10 / 100
}

test "ten percent more" {
  assert raised(1000) == 1100;
}

let mut all = read("data/prices.json").json();
all.mate = raised(all.mate.int());
write("data/prices.json", all.to_json_pretty() + "\\n");
all.mate.int()
`;
const PRICES = '{\n  "mate": 1000,\n  "yerba": 2500\n}\n';
const shop = join(temp, "shop");
const other = join(temp, "año nuevo");
mkdirSync(join(shop, "data"), { recursive: true });
mkdirSync(other);
writeFileSync(join(shop, "raise.tanda"), PROGRAM_TEXT);
writeFileSync(join(shop, "data/prices.json"), PRICES);
writeFileSync(join(shop, "cart.ts"), "export const items: string[] = [];\n");
writeFileSync(join(other, "notes.tanda"), "1 + 1\n");
const prices = () => readFileSync(join(shop, "data/prices.json"), "utf8");
const mate = () => JSON.parse(prices()).mate;

/** @typedef {Awaited<ReturnType<typeof start>>} Window */
/** @param {() => unknown} what @param {string} name */
async function wait(what, name, ms = windows ? 15000 : 40000) {
  const end = Date.now() + ms;
  while (!what()) {
    if (Date.now() > end) throw new Error(`never: ${name}`);
    await pause(50);
  }
}
/** Answers the question on the screen with its main button @param {Window} window @param {string} title */
async function yes(window, title) {
  await window.until(`/${title}/.test(find(".ask h2")?.textContent)`);
  await window.click(".ask .button.main");
}
const tab = (/** @type {string} */ name) => `find(".tab.on .tab-name")?.textContent.includes(${JSON.stringify(name)})`;
/** @param {Window} window */
async function ended(window) {
  const code = await Promise.race([window.exit, pause(15000).then(() => "still there")]);
  assert.equal(code, windows ? 0 : null);
}

test("a day with the program", async (t) => {
  const window = await start(PROGRAM, [join(shop, "raise.tanda")], pictures);
  const began = await window.run(`return performance.timeOrigin + performance.getEntriesByName("ready")[0].startTime`);
  t.diagnostic(`first start, until the page is drawn: ${Math.round(began - window.began)} ms`);

  await window.until(tab("raise.tanda"));
  assert.match(await window.run(`return find(".folder-name").textContent`), /shop/);
  await window.until(`find(".status [data-key=problems]") !== undefined`); // the language server answers
  await window.picture("open");

  await t.test("edits and saves", async () => {
    await window.click(".cm-content");
    await window.press("Control+Home");
    await window.type("// x\n");
    await window.press("Control+s");
    await wait(() => readFileSync(join(shop, "raise.tanda"), "utf8") === `// x\n${PROGRAM_TEXT}`, "the text on the disk");
    await window.type("let a = red(1);\n");
    await window.until(`find(".status .wrong") !== undefined`);
    await window.picture("mistake");
    for (let i = 0; i < 10 && (await window.run(`return !find(".cm-content .cm-line:nth-child(2)").textContent.startsWith("// Raises")`)); i++) await window.press("Control+z");
    await window.until(`find(".status .wrong") === undefined`);
    await window.press("Control+s");
    await wait(() => readFileSync(join(shop, "raise.tanda"), "utf8") === `// x\n${PROGRAM_TEXT}`, "the text without the mistake");
  });

  await t.test("a plan changes nothing", async () => {
    await window.click(".top [data-key=plan]");
    await window.until(`find(".ask") !== undefined`);
    await window.picture("trust");
    await yes(window, "shop");
    await window.until(`find(".ask .wants") !== undefined`);
    await window.picture("permission");
    await window.click(".ask .button.main");
    await window.until(`/1100/.test(words()) && find("[data-key=do]") !== undefined`);
    await window.picture("plan");
    assert.equal(prices(), PRICES);
  });

  await t.test("run, and undo", async () => {
    await window.click(".top [data-key=run]");
    await window.until(`find(".ask .wants") !== undefined || find("[data-key=undo]") !== undefined`);
    if (await window.run(`return find(".ask .wants") !== undefined`)) await window.click(".ask .button.main");
    await wait(() => mate() === 1100, "the new price");
    await window.until(`find("[data-key=undo]") !== undefined`);
    await window.picture("run");
    await window.click("[data-key=undo]");
    await wait(() => prices() === PRICES, "the old price");
  });

  await t.test("tests", async () => {
    await window.click(".top [data-key=test]");
    await window.until(`find(".test-name")?.textContent.includes("ten percent more") || find(".ask .wants") !== undefined`);
    if (await window.run(`return find(".ask .wants") !== undefined`)) await window.click(".ask .button.main");
    await window.until(`find(".test-name")?.textContent.includes("ten percent more")`);
    await window.picture("tests");
  });

  await t.test("terminal", async () => {
    await window.click(".panel [data-key=terminal]");
    await window.until(`find(".xterm") !== undefined || find(".panel .button") !== undefined`);
    if (!(await window.run(`return find(".xterm") !== undefined`))) await window.click(".panel .button");
    await window.until(`find(".xterm-helper-textarea, .xterm") !== undefined`);
    await pause(2500); // a shell reads its settings
    await window.click(".xterm-screen");
    await window.type("echo from-the-terminal > said.txt");
    await window.press("Enter");
    await wait(() => existsSync(join(shop, "said.txt")), "the file of the terminal", 30000);
    await window.until(`[...deep()].some((e) => e.matches(".side *") && e.textContent === "said.txt")`);
    await window.picture("terminal");
    if (windows) return;
    // The variables of an AppImage for its own libraries would break the programs of the person.
    await window.type("env > env.txt; python3 -c 'open(\"python.txt\", \"w\")'\n");
    await wait(() => existsSync(join(shop, "python.txt")), "the file of Python in the terminal");
    assert.doesNotMatch(readFileSync(join(shop, "env.txt"), "utf8"), /^(APPDIR|APPIMAGE|PYTHONHOME|LD_LIBRARY_PATH|GTK_PATH)=/m);
  });

  await t.test("a second start shows its file in this window", async () => {
    const before = family(window.pid).length;
    await window.again(join(shop, "cart.ts"));
    await window.until(tab("cart.ts"));
    await window.again(join(other, "notes.tanda"));
    await window.until(tab("notes.tanda"));
    assert.match(await window.run(`return find(".folder-name").textContent`), /año nuevo/);
    await window.picture("other-folder");
    assert.ok(family(window.pid).length <= before, "nothing of the first folder runs any more");
  });

  await t.test("another folder, with the dialog of the system", async () => {
    await window.click(".top [data-key=folder]");
    await window.until(`find("[role=menu]") !== undefined`);
    await window.press("Enter");
    await window.folder(shop);
    await window.until(`/shop/.test(find(".folder-name")?.textContent)`);
  });

  await t.test("the page cannot do more than it should", async () => {
    const api = "window.__TAURI_INTERNALS__.invoke";
    const refused = await window.run(`return ${api}("send", { lines: ['{"id":900001,"method":"folder.open","params":{"path":"/"}}', '{"id":900002,"method":"shutdown"}'] })`);
    assert.deepEqual(refused.map((/** @type {string} */ line) => JSON.parse(line).error.code), ["E_METHOD", "E_METHOD"]);
    for (const call of ["plugin:window|close", "plugin:event|listen", "plugin:dialog|open", "plugin:webview|create_webview"]) {
      assert.match(await window.run(`return ${api}("${call}", {}).then(() => "allowed", String)`), /not allowed|not found|denied/i, call);
    }
    // In a timer: what a debugger evaluates itself is not held by the policy.
    assert.match(await window.run(`return new Promise((resolve) => setTimeout(() => { try { resolve("allowed " + (0, eval)("1")); } catch (error) { resolve(String(error)); } }))`), /EvalError|TrustedScript|Content Security|unsafe-eval|Refused|blocked/i);
    assert.match(await window.run(`return fetch("https://example.com/").then(() => "allowed", String)`), /TypeError|Refused|blocked|not allowed/i);
    await window.run(`location.href = "https://example.com/"; return 0`);
    await pause(500);
    assert.match(await window.run(`return location.href`), /^(tauri:|http:\/\/tauri\.localhost)/);
  });

  await t.test("closing asks about what is not saved", async () => {
    await window.again(join(shop, "cart.ts"));
    await window.until(tab("cart.ts"));
    await window.click(".cm-content");
    await window.press("Control+Home");
    await window.type("// mine\n");
    await window.close();
    await window.until(`find(".ask h2") !== undefined`);
    await window.picture("closing");
    await window.press("Escape");
    await window.until(`find(".ask") === undefined`);
    await pause(3500);
    assert.ok(alive(window.pid), "the window stays when somebody says so");
    const used = memory(window.pid);
    t.diagnostic(`memory with a folder, a file and the language server: ${used.megabytes} MB in ${used.processes.length} processes (${used.processes.join(", ")})`);
    const all = family(window.pid).map(({ id }) => id);
    await window.close();
    await window.until(`find(".ask h2") !== undefined`);
    await window.click(".ask .button:not(.main)");
    await ended(window);
    await wait(() => all.every((id) => !alive(id)), "the end of all processes");
    assert.equal(readFileSync(join(shop, "cart.ts"), "utf8"), "export const items: string[] = [];\n");
  });
});

test("the next day: the text is back, and what is killed leaves nothing", async (t) => {
  const window = await start(PROGRAM, [], pictures && `${pictures}/next`);
  const ready = await window.run(`return performance.timeOrigin + performance.getEntriesByName("ready")[0].startTime`);
  t.diagnostic(`second start, without a folder, until the page is drawn: ${Math.round(ready - window.began)} ms`);
  const used = memory(window.pid);
  t.diagnostic(`memory without a folder: ${used.megabytes} MB in ${used.processes.length} processes`);
  await window.until(`deep().some((e) => e.matches("button.link") && e.textContent === "shop")`);
  await window.picture("recent");
  await window.run(`deep().find((e) => e.matches("button.link") && e.textContent === "shop").click(); return 0`);
  await window.until(tab("cart.ts"));
  await window.until(`/mine/.test(find(".cm-content").textContent)`);
  await window.picture("back");
  const all = family(window.pid).map(({ id }) => id);
  await window.kill();
  await wait(() => all.every((id) => !alive(id)), "the end of all processes after the window was killed", 20000);
});

test("without a question it closes at once", async (t) => {
  const window = await start(PROGRAM, [other], pictures && `${pictures}/last`);
  await window.until(`/año nuevo/.test(find(".folder-name")?.textContent)`);
  const from = Date.now();
  await window.close();
  await ended(window);
  t.diagnostic(`from the button until the process is gone: ${Date.now() - from} ms`);
  if (!windows) return;
  const state = JSON.parse(readFileSync(join(temp, "local/Tanda/window/window.json"), "utf8"));
  assert.ok(state.width >= 420 && state.height >= 320 && !state.maximized, JSON.stringify(state));
  assert.equal(spawnSync(join(PROGRAM, "../tanda.exe"), ["-e", "(1..=10).sum()"], { encoding: "utf8" }).stdout.trim(), "55");
});

test("Spanish, dark, 700 wide and text at 150 %", async () => {
  const set = (/** @type {object} */ settings) => `window.__TAURI_INTERNALS__.invoke("send", { lines: [${JSON.stringify(JSON.stringify({ id: 900010, method: "settings.set", params: { settings } }))}] })`;
  /** The text of the first day is still not saved. */
  const keep = async (/** @type {Window} */ window) => {
    await window.close();
    await window.until(`find(".ask h2") !== undefined`);
    await window.picture("closing");
    await window.click(".ask .button:not(.main)");
    await ended(window);
  };
  const file = join(temp, windows ? "local/Tanda/window/window.json" : "share/tanda/window/window.json");
  const state = JSON.parse(readFileSync(file, "utf8"));
  const wide = await start(PROGRAM, [join(shop, "raise.tanda")], pictures && `${pictures}/spanish`);
  await wide.run(`return ${set({ language: "es", theme: "dark" })}`);
  await wide.until(`/Archivos/.test(words())`);
  await wide.until(tab("raise.tanda"));
  await wide.picture("dark");
  await wide.run(`return ${set({ textSize: 150 })}`);
  await keep(wide);
  const scale = state.width / 1200;
  writeFileSync(file, JSON.stringify({ ...state, width: Math.round(700 * scale) }));
  const narrow = await start(PROGRAM, [join(shop, "raise.tanda")], pictures && `${pictures}/spanish`);
  await narrow.until(tab("raise.tanda"));
  assert.ok(Math.abs((await narrow.run(`return innerWidth`)) - 700) <= 2, "the size of the last time");
  await narrow.picture("narrow");
  assert.equal(await narrow.run(`return document.documentElement.scrollWidth <= innerWidth`), true, "nothing hangs over the side");
  await keep(narrow);
});

test("with a folder data beside it, everything stays there", { skip: windows ? false : "a package for Linux is not a folder" }, async () => {
  const folder = join(temp, "carried");
  mkdirSync(join(folder, "data"), { recursive: true });
  for (const name of ["tanda-ide.exe", "tanda.exe"]) copyFileSync(join(PROGRAM, "..", name), join(folder, name));
  const usual = () => [join(temp, "roaming/Tanda/ide"), join(temp, "local/Tanda/window/window.json")].map((path) => statSync(path).mtimeMs);
  const before = usual();
  const window = await start(join(folder, "tanda-ide.exe"), [shop]);
  await window.until(`/shop/.test(find(".folder-name")?.textContent)`);
  assert.equal(await window.run(`return find(".status [data-key=trust].careful") !== undefined`), true, "it does not know the trust of the other one");
  await window.close();
  await ended(window);
  for (const name of ["ide", "webview", "window.json"]) assert.ok(existsSync(join(folder, "data", name)), name);
  assert.deepEqual(usual(), before);
});
