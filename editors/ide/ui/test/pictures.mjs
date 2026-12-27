// Pictures of the screen, to look at: CHROMIUM=path PICTURES=folder node --experimental-strip-types test/pictures.mjs [name...]
import { mkdirSync } from "node:fs";
import { noTanda, openBrowser } from "./browser.mjs";
import { programs } from "./programs.mjs";

const folder = process.env.PICTURES;
if (!folder || !process.env.CHROMIUM) throw new Error("PICTURES and CHROMIUM are needed");
mkdirSync(folder, { recursive: true });
const browser = await openBrowser();
const server = !noTanda;

/** @typedef {Awaited<ReturnType<typeof browser.open>>} Opened */
/** @param {Opened} opened @param {string} name */
async function picture({ page, complaints }, name) {
  await page.waitForTimeout(450);
  await page.screenshot({ path: `${folder}/${name}.png` });
  if (complaints.length) console.log(name, complaints);
}
/** @param {Opened} opened @param {...string} all */
async function keys({ page }, ...all) {
  for (const key of all) {
    await page.waitForTimeout(250);
    if (key.startsWith("'")) await page.keyboard.type(key.slice(1));
    else await page.keyboard.press(key);
  }
}
const openFile = (/** @type {Opened} */ { run }, /** @type {string} */ path, line = 1, column = 1) => run(`await screen.open(${JSON.stringify({ path, line, column })}); screen.focus()`);

/** @type {Record<string, () => Promise<void>>} */
const scenes = {
  async first() {
    await picture(await browser.open({ folder: null }, { language: "es" }), "first");
    await picture(await browser.open({ examples: "en" }, { width: 700, height: 700, dark: true }), "first-700");
    await picture(await browser.open({ examples: "es", settings: { textSize: 150 } }, { width: 700, language: "es" }), "first-150");
  },
  async editor() {
    const own = await browser.open({ examples: "es", server }, { language: "es" });
    await openFile(own, "precios/productos.csv");
    await openFile(own, "servicios/puerto.tanda", 4);
    await keys(own, "End", "Enter", '\'let x = red("a");', "Alt+5");
    await picture(own, "problems");
    await openFile(own, "servicios/puerto.tanda", 5, 18);
    await keys(own, "Enter", "'x.");
    await picture(own, "completion");
    await keys(own, "Escape", "Backspace", "Backspace", "Backspace", "'\nservi.replace(");
    await picture(own, "arguments");
    await keys(own, "Control+f", "'conf");
    await picture(own, "find");
  },
  async plan() {
    const own = await browser.open({ examples: "es", programs, server }, { language: "es" });
    await openFile(own, "servicios/puerto.tanda");
    await keys(own, "Control+Enter");
    await picture(own, "trust");
    await keys(own, "Tab", "Enter");
    await picture(own, "permission");
    await keys(own, "Tab", "Enter");
    await picture(own, "plan");
    await own.page.locator(".gather-files input").first().click();
    await picture(own, "plan-chosen");
    const wide = await browser.open({ examples: "es", programs, server, trusted: true }, { language: "es", dark: true });
    await openFile(wide, "precios/aumento.tanda");
    await keys(wide, "Control+Shift+Enter");
    await picture(wide, "permissions-dark");
  },
  async panel() {
    const own = await browser.open({ examples: "en", programs, server, trusted: true }, { dark: true });
    await openFile(own, "prices/raise.tanda");
    await keys(own, "Control+Alt+Enter", "Tab", "Enter");
    await picture(own, "tests-dark");
    await keys(own, "Alt+7", "'npm test", "Enter");
    await own.run(`control.tell("terminal.data", { terminal: control.calls.findLast((call) => call.method === "terminal.write").input.terminal, text: "\\x1b[32mok\\x1b[0m 12  \\x1b[31mfailed\\x1b[0m 1  \\x1b[38;5;244m0.3 s\\x1b[0m\\r\\n", bytes: 1 })`);
    await picture(own, "terminal-dark");
    await keys(own, "Control+Shift+p");
    await picture(own, "commands-dark");
  },
  async small() {
    const own = await browser.open({ examples: "es", programs, server, trusted: true, settings: { textSize: 150 } }, { width: 700, language: "es" });
    await openFile(own, "servicios/puerto.tanda");
    await picture(own, "small-editor");
    await keys(own, "Control+Enter");
    await picture(own, "small-permission");
    await keys(own, "Tab", "Enter");
    await picture(own, "small-plan");
    await keys(own, "Control+j", "PageDown");
    await picture(own, "small-differences");
    await keys(own, "Alt+1");
    await picture(own, "small-files");
    await keys(own, "Control+,");
    await picture(own, "small-settings");
  },
  async rest() {
    const own = await browser.open({ examples: "en", programs, server, trusted: true });
    await keys(own, "Tab", "Control+Shift+f", "'port");
    await picture(own, "search");
    await keys(own, "Control+,");
    await picture(own, "settings");
    await openFile(own, "prices/raise.tanda", 9, 5);
    await keys(own, "Alt+3");
    await own.run("screen.focus()");
    await keys(own, "Control+i");
    await picture(own, "hover");
    await keys(own, "Escape", "'x");
    const text = await own.run(`return control.text("prices/raise.tanda").replace("10;", "15;")`);
    await own.run(`control.change("prices/raise.tanda", ${JSON.stringify(text)})`);
    await picture(own, "changed-outside");
    await own.page.getByRole("button", { name: "See the two" }).click();
    await picture(own, "two-versions");
    await own.page.getByRole("button", { name: "More actions" }).first().click();
    await picture(own, "menu");
    await keys(own, "Escape", "Control+Shift+p", "'tour", "Enter");
    await picture(own, "tour");
  },
};
for (const name of process.argv.length > 2 ? process.argv.slice(2) : Object.keys(scenes)) await scenes[name]();
await browser.close();
