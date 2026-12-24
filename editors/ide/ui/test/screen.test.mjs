// The screen in a real browser without a window, with a strict content policy. CHROMIUM is the path of the browser; PICTURES a folder for pictures.
import assert from "node:assert/strict";
import { createReadStream, existsSync } from "node:fs";
import { createServer } from "node:http";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const CHROMIUM = process.env.CHROMIUM;
const skip = CHROMIUM && existsSync(CHROMIUM) ? false : "CHROMIUM is not set";
/** @type {Record<string, [string, string]>} */
const served = {
  "/": ["../dev/index.html", "text/html"],
  "/page.css": ["../dev/page.css", "text/css"],
  "/page.js": ["../dist/dev/page.js", "text/javascript"],
};
const server = createServer((request, response) => {
  const [path, type] = served[request.url ?? ""] ?? [];
  if (!path) return void response.writeHead(404).end();
  const policy = "default-src 'none'; script-src 'self'; style-src 'self'; base-uri 'none'; form-action 'none'";
  response.writeHead(200, { "content-type": `${type}; charset=utf-8`, "content-security-policy": policy });
  createReadStream(fileURLToPath(new URL(path, import.meta.url))).pipe(response);
});
/** @type {import("playwright-core").Browser} */
let browser;
before(async () => {
  if (skip) return;
  await new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(null)));
  browser = await chromium.launch({ executablePath: CHROMIUM });
});
after(async () => {
  await browser?.close();
  server.close();
});

test("opens, saves and leaves nothing behind", { skip }, async () => {
  const page = await browser.newPage({ viewport: { width: 700, height: 400 }, colorScheme: "dark" });
  /** @type {string[]} */
  const complaints = [];
  page.on("console", (message) => message.type() === "error" && !message.text().includes("404") && complaints.push(message.text()));
  page.on("pageerror", (error) => complaints.push(String(error)));
  await page.goto(`http://127.0.0.1:${/** @type {any} */ (server.address()).port}/`);
  const run = (/** @type {string} */ code) => page.evaluate(`(async () => { ${code} })()`);
  await run(`start({ files: { "src/prices.tanda": "let a = 1;\\r\\nprint(a);\\r\\n" } }, { language: "es" })`);
  await page.getByText("No hay ningún archivo abierto.").waitFor();
  await run(`await screen.open({ path: "src/prices.tanda", line: 2, column: 1 }); screen.focus()`);
  await page.keyboard.type("// hola ");
  await page.getByText("Sin guardar.").waitFor();
  if (process.env.PICTURES) await page.screenshot({ path: `${process.env.PICTURES}/screen.png` });
  await page.keyboard.press("Control+s");
  await page.getByText("Guardado.").waitFor();
  assert.equal(await run(`return control.text("src/prices.tanda")`), "let a = 1;\r\n// hola print(a);\r\n");

  // Somebody else writes: nothing is lost on either side.
  await run(`control.change("src/prices.tanda", "other")`);
  await page.keyboard.type("x");
  await page.keyboard.press("Control+s");
  await page.getByText("Alguien cambió este archivo").waitFor();
  assert.equal(await run(`return control.text("src/prices.tanda")`), "other");
  await run(`await screen.dispose()`);
  assert.equal(await run(`return document.querySelector("#ide").childNodes.length`), 0);
  assert.match(String(await run(`return (await host.drafts.list({})).drafts[0].text`)), /\/\/ hola xprint/);
  assert.deepEqual(complaints, []);
});
