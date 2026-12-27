// Drives the built program as a person does: keys, clicks, and what one sees. On Windows over the remote debugging of WebView2 and on a desktop that
// nobody sees, on Linux with the WebDriver of WebKitGTK, which needs a display (Xvfb) and a session bus.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const windows = process.platform === "win32";
export const pause = (/** @type {number} */ ms) => new Promise((resolve) => setTimeout(resolve, ms));
const port = () =>
  new Promise((resolve) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = /** @type {import("node:net").AddressInfo} */ (server.address());
      server.close(() => resolve(port));
    });
  });

/** In the page. The screen lives in a shadow root. */
const HELP = `
const deep = (at = document) => [...at.querySelectorAll("*")].flatMap((e) => (e.shadowRoot ? [e, ...deep(e.shadowRoot)] : [e]));
const seen = (e) => e.getClientRects().length > 0 && getComputedStyle(e).visibility !== "hidden";
const find = (css) => deep().find((e) => e.matches(css) && seen(e));
const words = () => find(".frame")?.innerText ?? "";
`;

/** All processes below of one, with itself @param {number} pid */
export function family(pid) {
  /** @type {[number, number, string][]} */
  let all;
  if (windows) {
    const text = execFileSync("powershell", ["-NoProfile", "-Command", "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId) $($_.ParentProcessId) $($_.Name)\" }"], { encoding: "utf8" });
    all = text.trim().split(/\r?\n/).map((line) => [Number(line.split(" ")[0]), Number(line.split(" ")[1]), line.split(" ").slice(2).join(" ")]);
  } else {
    all = readdirSync("/proc").filter((name) => /^\d+$/.test(name)).flatMap((name) => {
      try {
        const text = readFileSync(`/proc/${name}/stat`, "utf8");
        const after = text.slice(text.lastIndexOf(")") + 2).split(" ");
        return after[0] === "Z" ? [] : [/** @type {[number, number, string]} */ ([Number(name), Number(after[1]), text.slice(text.indexOf("(") + 1, text.lastIndexOf(")"))])];
      } catch {
        return []; // it ended just now
      }
    });
  }
  const found = all.filter(([id]) => id === pid);
  for (let i = 0; i < found.length; i++) found.push(...all.filter(([id, parent]) => parent === found[i][0] && !found.some(([known]) => known === id)));
  return found.map(([id, , name]) => ({ id, name }));
}
export const alive = (/** @type {number} */ pid) => family(pid).length > 0;

/** What the processes use alone, and their part of what they share. Megabytes @param {number} pid */
export function memory(pid) {
  const all = family(pid);
  let bytes = 0;
  if (windows) {
    const ids = all.map(({ id }) => id).join(",");
    bytes = Number(execFileSync("powershell", ["-NoProfile", "-Command", `(Get-CimInstance Win32_PerfRawData_PerfProc_Process | Where-Object { @(${ids}) -contains $_.IDProcess } | Measure-Object WorkingSetPrivate -Sum).Sum`], { encoding: "utf8" }));
  } else for (const { id } of all) bytes += Number(/^Pss:\s+(\d+)/m.exec(readFileSync(`/proc/${id}/smaps_rollup`, "utf8"))?.[1] ?? 0) * 1024;
  return { megabytes: Math.round(bytes / 1e6), processes: all.map(({ name }) => name) };
}

/** @typedef {{ eval(code: string): Promise<any>, press(keys: string): Promise<void>, type(text: string): Promise<void>, click(x: number, y: number): Promise<void>, shot(): Promise<Buffer>, close(): Promise<void>, again(...args: string[]): Promise<void>, folder(path: string): Promise<void>, kill(): Promise<void>, exit: Promise<number | null>, pid: number, began: number }} Driver */

/** @param {string} program @param {string[]} args @returns {Promise<Driver>} */
async function onWindows(program, args) {
  const debug = await port();
  const environment = { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${debug}` };
  const began = Date.now();
  const desk = spawn("python", ["-X", "utf8", fileURLToPath(new URL("desk.py", import.meta.url)), program, ...args], { env: environment, stdio: ["pipe", "pipe", "inherit"] });
  /** @type {((value: any) => void)[]} */
  const waiting = [];
  let done = (/** @type {number | null} */ _code) => {};
  const exit = /** @type {Promise<number | null>} */ (new Promise((resolve) => (done = resolve)));
  const first = new Promise((resolve) => waiting.push(resolve));
  createInterface({ input: desk.stdout }).on("line", (line) => {
    const value = JSON.parse(line);
    if ("exit" in value) done(value.exit);
    else waiting.shift()?.(value);
  });
  const ask = (/** @type {any[]} */ ...what) => {
    const answer = new Promise((resolve) => waiting.push(resolve));
    desk.stdin.write(`${JSON.stringify(what)}\n`);
    return answer;
  };
  const { pid } = await first;
  let browser;
  for (let i = 0; !browser; i++) {
    try {
      browser = await chromium.connectOverCDP(`http://127.0.0.1:${debug}`);
    } catch (error) {
      if (i > 150) throw error;
      await pause(100);
    }
  }
  const page = browser.contexts()[0].pages()[0];
  /** @type {string[]} */
  const complaints = [];
  page.on("console", (message) => message.type() === "error" && complaints.push(message.text()));
  page.on("pageerror", (error) => complaints.push(String(error)));
  return {
    pid,
    began,
    exit,
    eval: (code) => page.evaluate(code),
    press: (keys) => page.keyboard.press(keys),
    type: (text) => page.keyboard.type(text),
    click: (x, y) => page.mouse.click(x, y),
    shot: () => page.screenshot(),
    close: async () => void (await ask("close")),
    again: async (...more) => void (await ask("again", ...more)),
    folder: async (path) => {
      if (!(await ask("folder", path)).answered) throw new Error("there was no dialog for folders");
    },
    kill: async () => void desk.stdin.end(),
  };
}

/** The names of keys in WebDriver @type {Record<string, string>} */
const KEYS = { Control: "\uE009", Shift: "\uE008", Alt: "\uE00A", Enter: "\uE007", Escape: "\uE00C", Tab: "\uE004", Home: "\uE011", End: "\uE010", Backspace: "\uE003", ArrowDown: "\uE015", F1: "\uE031" };

/** @param {string} program @param {string[]} args @returns {Promise<Driver>} */
async function onLinux(program, args) {
  const own = await port();
  const driver = spawn("WebKitWebDriver", [`--port=${own}`], { env: { ...process.env, TAURI_WEBVIEW_AUTOMATION: "true" }, stdio: ["ignore", "inherit", "inherit"] });
  const ask = async (/** @type {string} */ method, /** @type {string} */ path, /** @type {any} */ body) => {
    const answer = await fetch(`http://127.0.0.1:${own}${path}`, { method, body: body && JSON.stringify(body) });
    const { value } = await answer.json();
    if (!answer.ok) throw new Error(`${path}: ${value.error} ${value.message}`);
    return value;
  };
  for (let i = 0; !(await ask("GET", "/status").catch(() => undefined)); i++) {
    if (i > 300) throw new Error("WebKitWebDriver does not answer");
    await pause(100);
  }
  const began = Date.now();
  const { sessionId } = await ask("POST", "/session", { capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary: program, args } } } });
  const session = `/session/${sessionId}`;
  await ask("POST", `${session}/timeouts`, { script: 30000 });
  const pid = family(/** @type {number} */ (driver.pid)).slice(1).find(({ name }) => /tanda|AppRun/i.test(name))?.id ?? 0;
  if (!pid) throw new Error("the program does not run");
  const act = (/** @type {any[]} */ actions, type = "key", more = {}) => ask("POST", `${session}/actions`, { actions: [{ type, id: type, ...more, actions }] });
  const exit = (async () => {
    while (alive(pid)) await pause(50);
    driver.kill();
    // The driver keeps the code for itself.
    return null;
  })();
  const line = (/** @type {string} */ command, /** @type {string[]} */ ...rest) => execFileSync(command, rest, { encoding: "utf8" });
  return {
    pid,
    began,
    exit,
    eval: (code) => ask("POST", `${session}/execute/sync`, { script: `return (${code})`, args: [] }),
    press: async (keys) => {
      const all = keys.split("+").map((key) => KEYS[key] ?? key.toLowerCase());
      await act([...all.map((value) => ({ type: "keyDown", value })), ...all.reverse().map((value) => ({ type: "keyUp", value }))]);
    },
    type: async (text) => void (await act([...text].map((key) => (key === "\n" ? KEYS.Enter : key)).flatMap((value) => [{ type: "keyDown", value }, { type: "keyUp", value }]))),
// The mouse of the display, which belongs to this test alone. What WebDriver sends moves over a button, but does not click it.
    click: async (x, y) => {
      const id = line("xdotool", "search", "--onlyvisible", "--name", "Tanda$").trim().split("\n")[0];
      line("xdotool", "mousemove", "--window", id, String(Math.round(x)), String(Math.round(y)), "sleep", "0.1", "click", "1");
      await pause(100);
    },
    shot: async () => Buffer.from(await ask("GET", `${session}/screenshot`), "base64"),
    close: async () => void line("wmctrl", "-c", "Tanda"),
    again: async (...more) => void execFileSync(program, more, { timeout: 20000, stdio: "inherit" }),
    folder: async (path) => {
      for (let i = 0; !/Open a folder|Abrir una carpeta/.test(line("wmctrl", "-l")); i++) {
        if (i > 100) throw new Error("there was no dialog for folders");
        await pause(100);
      }
      await pause(700);
      line("xdotool", "type", "--delay", "20", path);
      await pause(500);
      line("xdotool", "key", "Return");
    },
    kill: async () => process.kill(pid, "SIGKILL"),
  };
}

/** @type {Driver[]} */
const started = [];
/** Also after a test that failed, nothing stays. */
export async function endAll() {
  for (const one of started) {
    if (!alive(one.pid)) continue;
    await one.kill().catch(() => {});
    await Promise.race([one.exit, pause(5000)]);
  }
}

/** @param {string} program @param {string[]} args @param {string} [pictures] */
export async function start(program, args, pictures) {
  await endAll(); // one that stayed after a failed test would answer for the new one
  const driver = await (windows ? onWindows : onLinux)(program, args);
  started.push(driver);
  const run = (/** @type {string} */ code) => driver.eval(`(async () => { ${HELP} ${code} })()`);
  /** Waits until something is true in the page @param {string} what @param {number} [ms] */
  const until = async (what, ms = windows ? 15000 : 40000) => {
    const end = Date.now() + ms;
    let last;
    while (Date.now() < end) {
      try {
        const value = await run(`return ${what}`);
        if (value) return value;
      } catch (error) {
        last = error; // the page may still be loading
      }
      await pause(50);
    }
    if (pictures) {
      mkdirSync(pictures, { recursive: true });
      writeFileSync(`${pictures}/failed.png`, await driver.shot().catch(() => Buffer.of()));
    }
    throw new Error(`never: ${what}${last ? `\n${last}` : ""}\n${await run("return words()").catch(() => "")}`);
  };
  const window = {
    ...driver,
    run,
    until,
    /** @param {string} css */
    async click(css) {
      await until(`find(${JSON.stringify(css)}) !== undefined`);
      const [x, y] = await run(`const e = find(${JSON.stringify(css)}); e.scrollIntoView({ block: "nearest" }); const { x, y, width, height } = e.getBoundingClientRect(); return [x + width / 2, y + height / 2]`);
      await driver.click(x, y);
    },
    /** @param {string} name */
    async picture(name) {
      if (!pictures) return;
      mkdirSync(pictures, { recursive: true });
      await pause(400);
      writeFileSync(`${pictures}/${name}.png`, await driver.shot());
    },
  };
  await until(`performance.getEntriesByName("ready").length && find(".frame") && true`, 40000);
  return window;
}
