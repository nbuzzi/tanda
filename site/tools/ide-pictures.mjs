// Takes the pictures of the IDE for the website: its real screen, with the real engine and the real language server behind it, and a small project
// in a folder of its own. In both languages, light and dark. Nothing of the person who runs it is read or shown.
// usage: IDE=../editors/ide/ui TANDA=path/of/tanda CHROMIUM=path/of/chrome npm run pictures [-- name...]
//   IDE       the folder of the screen, with its node_modules (npm ci there). Nothing is written into it
//   TANDA     a `tanda` with `ide-server` and `lsp`; without it, the debug build of this repository
//   CHROMIUM  a browser, when Playwright has none of its own
import { spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, unlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir, userInfo } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "playwright-core";
import sharp from "sharp";

const site = fileURLToPath(new URL("../", import.meta.url));
const ide = resolve(process.env.IDE ?? join(site, "../editors/ide/ui"));
const tanda = resolve(process.env.TANDA ?? join(site, `../target/debug/tanda${process.platform === "win32" ? ".exe" : ""}`));
const out = resolve(process.env.OUT ?? join(site, "src/assets/ide"));
for (const [what, path] of [["the screen of the IDE (IDE)", join(ide, "build.mjs")], ["its libraries: npm ci in the folder IDE", join(ide, "node_modules")], ["a tanda (TANDA)", tanda]]) {
  if (!existsSync(path)) throw new Error(`${what} is not there: ${path}`);
}
const temp = realpathSync.native(mkdtempSync(join(tmpdir(), "tanda-pictures-")));

/** A copy of the screen, built here, so that the pictures are never of an old build. */
const copy = join(temp, "repo/editors/ide/ui");
const libraries = join(copy, "node_modules");
cpSync(ide, copy, { recursive: true, filter: (path) => dirname(path) !== ide || !["node_modules", "dist"].includes(basename(path)) });
// The screen takes its protocol and its texts from the engine.
cpSync(join(ide, "../../../crates/ide"), join(temp, "repo/crates/ide"), { recursive: true });
symlinkSync(join(ide, "node_modules"), libraries, "junction");
const built = spawnSync(process.execPath, ["build.mjs"], { cwd: copy, encoding: "utf8" });
// Taken away alone and first: what is behind the link belongs to somebody else.
unlinkSync(libraries);
if (lstatSync(libraries, { throwIfNoEntry: false })) throw new Error(`${libraries} is still there`);
if (built.status !== 0) {
  rmSync(temp, { recursive: true, force: true });
  throw new Error(`the screen does not build: ${built.stderr}`);
}
const { examples } = await import(pathToFileURL(join(copy, "src/examples.ts")).href);

const PAGE = `<!doctype html><html><head><meta charset="utf-8"><title>Tanda</title><link rel="stylesheet" href="ide.css"><link rel="stylesheet" href="page.css"><script type="module" src="page.js"></script></head><body><main id="ide"></main></body></html>`;
const SCRIPT = `
import { mount } from "./ide.js";
import { connect } from "./wire.js";
let take;
window.fromEngine = (line) => take(line);
window.start = async (about, language) => {
  const host = connect({ about, send: (line) => void window.toEngine(line), receive: (line) => (take = line), choose: async () => null });
  window.screenOfIde = mount(document.querySelector("#ide"), host, { language });
};`;
const served = {
  "/": [() => PAGE, "text/html"],
  "/page.css": [() => ":root { color-scheme: light dark; } body { margin: 0; } #ide { height: 100vh; }", "text/css"],
  "/page.js": [() => SCRIPT, "text/javascript"],
  "/ide.css": [() => readFileSync(join(copy, "dist/ide.css")), "text/css"],
  "/ide.js": [() => readFileSync(join(copy, "dist/ide.js")), "text/javascript"],
  "/wire.js": [() => readFileSync(join(copy, "dist/wire.js")), "text/javascript"],
};
const POLICY = "default-src 'none'; script-src 'self'; style-src 'self'; font-src data:; base-uri 'none'; form-action 'none'";
const server = createServer((request, response) => {
  const [body, type] = served[request.url] ?? [];
  if (!body) return void response.writeHead(404).end();
  response.writeHead(200, { "content-type": `${type}; charset=utf-8`, "content-security-policy": POLICY }).end(body());
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));

const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
const engines = [];

/** A window with an engine of its own, which has the examples of the IDE as its project. */
async function open(language, theme) {
  const home = mkdtempSync(join(temp, "home-"));
  const project = join(mkdtempSync(join(temp, "work-")), language === "es" ? "tienda" : "shop");
  for (const [path, text] of examples[language].flatMap(({ files }) => files)) {
    mkdirSync(dirname(join(project, path)), { recursive: true });
    writeFileSync(join(project, path), text);
  }
  const env = { ...process.env, APPDATA: home, LOCALAPPDATA: home, XDG_CONFIG_HOME: home, HOME: home, USERPROFILE: home };
  const engine = spawn(tanda, ["ide-server"], { stdio: ["pipe", "pipe", "inherit"], env });
  engines.push(engine);
  const lines = createInterface({ input: engine.stdout });
  const answers = [];
  let page;
  lines.on("line", (line) => (page ? void page.evaluate((line) => window.fromEngine(line), line).catch(() => {}) : answers.push(JSON.parse(line))));
  const ask = async (id, method, params) => {
    engine.stdin.write(`${JSON.stringify({ id, method, params })}\n`);
    for (let i = 0; i < 200; i++) {
      const found = answers.find((answer) => answer.id === id);
      if (found?.error) throw new Error(found.error.message);
      if (found) return found.result;
      await wait(50);
    }
    throw new Error(`no answer to ${method}`);
  };
  const about = await ask(9e9, "hello", { protocols: [1] });
  // As its window does it: the page cannot name a folder.
  await ask(9e9 + 1, "folder.open", { path: project });
  const { token } = await ask(9e9 + 2, "trust.ask", {});
  await ask(9e9 + 3, "trust.answer", { token, trust: true });

  const context = await browser.newContext({ viewport: { width: 1200, height: 750 }, deviceScaleFactor: 1.6, colorScheme: theme, reducedMotion: "reduce", locale: language });
  const window = await context.newPage();
  window.setDefaultTimeout(8000);
  const complaints = [];
  window.on("console", (message) => message.type() === "error" && !message.location().url.endsWith("/favicon.ico") && complaints.push(message.text()));
  window.on("pageerror", (error) => complaints.push(String(error)));
  await window.exposeFunction("toEngine", (line) => void engine.stdin.write(`${line}\n`));
  await window.goto(`http://127.0.0.1:${server.address().port}/`);
  page = window;
  await window.evaluate(([about, language]) => window.start(about, language), [about, language]);
  await wait(500);
  const own = {
    page: window,
    complaints,
    show: (path, line = 1, column = 1) => window.evaluate(async (place) => (await window.screenOfIde.open(place), window.screenOfIde.focus()), { path, line, column }),
    async keys(...all) {
      for (const key of all) {
        if (key.startsWith("'")) await window.keyboard.type(key.slice(1), { delay: 8 });
        else await window.keyboard.press(key);
        await wait(300);
      }
    },
    /** Says yes to a question, when there is one. */
    async yes() {
      const button = window.locator(".ask .button.main");
      await button.waitFor();
      await button.click();
      await wait(500);
    },
    async close() {
      await context.close();
      engine.stdin.end();
    },
  };
  return own;
}

const program = { en: { port: "services/port.tanda", rename: "users/rename.tanda", prices: "prices/raise.tanda" }, es: { port: "servicios/puerto.tanda", rename: "usuarios/renombrar.tanda", prices: "precios/aumento.tanda" } };

/** What each picture shows. The texts beside them are in src/data/shots.json, under the same names. */
const scenes = {
  async plan(own, language) {
    await own.show(program[language].rename);
    await own.keys("Control+Enter");
    await own.yes();
  },
  async mistake(own, language) {
    await own.show(program[language].prices);
    const [name, field, file] = language === "es" ? ["caras", "preci", "lista.txt"] : ["dear", "prise", "list.txt"];
    await own.keys("Control+End", `'let ${name} = old.filter(|p| p.${field} > 20000);`, "Enter", `'write("${file}", ${name}.len());`, "Alt+5");
    await wait(600);
    await own.keys("Control+End");
    await own.page.locator(".cm-content").click();
    await own.keys("Control+End");
  },
  async question(own, language) {
    await own.show(program[language].port);
    await own.keys("Control+Shift+Enter");
    await own.page.locator(".ask .button.main").waitFor();
  },
  async tests(own, language) {
    await own.show(program[language].prices);
    await own.keys("Control+Alt+Enter");
    await own.yes();
  },
  async complete(own, language) {
    await own.show(program[language].prices);
    await own.keys("Control+End", "'let all = old.");
  },
};

const names = process.argv.length > 2 ? process.argv.slice(2) : Object.keys(scenes);
mkdirSync(out, { recursive: true });
let failed = false;
const person = [homedir(), userInfo().username, temp].flatMap((text) => [text, text.replaceAll("\\", "/")]);
try {
  for (const name of names) {
    if (!scenes[name]) throw new Error(`there is no picture ${name}, only ${Object.keys(scenes).join(", ")}`);
    for (const language of ["en", "es"]) {
      for (const theme of ["light", "dark"]) {
        const own = await open(language, theme);
        try {
          await scenes[name](own, language);
          await wait(700);
          // A path or a name of the person must not be in a picture.
          const text = await own.page.evaluate(() => document.body.innerText);
          const seen = person.find((one) => text.toLowerCase().includes(one.toLowerCase()));
          if (seen) throw new Error("the picture would show a path or a name of this computer");
          await sharp(await own.page.screenshot()).webp({ quality: 86 }).toFile(join(out, `${name}-${language}-${theme}.webp`));
          console.log(`${name}-${language}-${theme}.webp${own.complaints.length ? `  ${own.complaints.join("; ")}` : ""}`);
        } catch (error) {
          failed = true;
          console.error(`${name}-${language}-${theme}: ${error.message}`);
          if (process.env.DEBUG) await own.page.screenshot({ path: join(process.env.DEBUG, `${name}-${language}-${theme}.png`) });
        }
        await own.close();
      }
    }
  }
} finally {
  await browser.close();
  server.close();
  for (const engine of engines) engine.kill();
  await wait(300);
  rmSync(temp, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
}
process.exit(failed ? 1 : 0);
