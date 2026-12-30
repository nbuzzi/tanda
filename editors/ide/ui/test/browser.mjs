// What the tests of the screen share: a server with a strict content policy, a browser without a window, and a real language server.
import { spawn } from "node:child_process";
import { createReadStream, existsSync } from "node:fs";
import { createServer } from "node:http";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

export const CHROMIUM = process.env.CHROMIUM;
export const skip = CHROMIUM && existsSync(CHROMIUM) ? false : "CHROMIUM is not set";
const built = fileURLToPath(new URL(`../../../../target/debug/tanda${process.platform === "win32" ? ".exe" : ""}`, import.meta.url));
export const TANDA = process.env.TANDA ?? built;
export const noTanda = existsSync(TANDA) ? false : "there is no tanda: cargo build -p tanda-cli, or TANDA=path";

/** @type {Record<string, [string, string]>} */
const served = {
  "/": ["../dev/index.html", "text/html"],
  "/page.css": ["../dev/page.css", "text/css"],
  "/ide.css": ["../dist/ide.css", "text/css"],
  "/page.js": ["../dist/dev/page.js", "text/javascript"],
};
const POLICY = "default-src 'none'; script-src 'self'; style-src 'self'; font-src data:; base-uri 'none'; form-action 'none'; require-trusted-types-for 'script'";

/** `tanda lsp`, one message at a time. @param {(message: any) => void} take */
function languageServer(take) {
  const child = spawn(TANDA, ["lsp"], { stdio: ["pipe", "pipe", "inherit"] });
  let rest = Buffer.alloc(0);
  child.stdout.on("data", (part) => {
    rest = Buffer.concat([rest, part]);
    for (;;) {
      const at = rest.indexOf("\r\n\r\n");
      const length = Number(/Content-Length: (\d+)/i.exec(rest.subarray(0, Math.max(at, 0)).toString())?.[1]);
      if (at < 0 || rest.length < at + 4 + length) return;
      take(JSON.parse(rest.subarray(at + 4, at + 4 + length).toString()));
      rest = rest.subarray(at + 4 + length);
    }
  });
  return {
    /** @param {string} text */
    send: (text) => void child.stdin.write(`Content-Length: ${Buffer.byteLength(text)}\r\n\r\n${text}`),
    end: () => void child.kill(),
  };
}

export async function openBrowser() {
  const server = createServer((request, response) => {
    const [path, type] = served[request.url ?? ""] ?? [];
    if (!path) return void response.writeHead(404).end();
    response.writeHead(200, { "content-type": `${type}; charset=utf-8`, "content-security-policy": POLICY });
    createReadStream(fileURLToPath(new URL(path, import.meta.url))).pipe(response);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(null)));
  const address = `http://127.0.0.1:${/** @type {any} */ (server.address()).port}`;
  // A server that goes on listening would keep the run of the tests from ending.
  const browser = await chromium.launch({ executablePath: CHROMIUM }).catch((error) => {
    server.close();
    throw error;
  });
  /** @type {(() => void)[]} */
  const ends = [];

  /**
   * A page with a screen. `complaints` has every error of the page and of the content policy, and every request that leaves it.
   * @param {any} [options] of the fake host @param {any} [more]
   */
  async function open(options = {}, { width = 1200, height = 760, dark = false, language = "en", start = true } = {}) {
    const context = await browser.newContext({ viewport: { width, height }, colorScheme: dark ? "dark" : "light", reducedMotion: "reduce" });
    const page = await context.newPage();
    page.setDefaultTimeout(5000);
    /** @type {string[]} */
    const complaints = [];
    page.on("console", (message) => message.type() === "error" && !message.location().url.endsWith("/favicon.ico") && complaints.push(message.text()));
    page.on("pageerror", (error) => complaints.push(String(error.stack ?? error)));
    page.on("request", (request) => !request.url().startsWith(address) && !request.url().startsWith("data:") && complaints.push(`request to ${request.url()}`));
    if (options.server) {
      const real = languageServer((message) => void page.evaluate((m) => /** @type {any} */ (window).fromServer?.(m), message).catch(() => {}));
      ends.push(real.end);
      await page.exposeFunction("toServer", real.send);
    }
    await page.goto(`${address}/`);
    const run = (/** @type {string} */ code) => /** @type {Promise<any>} */ (page.evaluate(`(async () => { ${code} })()`));
    if (start) await run(`start(${JSON.stringify(options)}, { language: "${language}" })`);
    if (start) await page.waitForTimeout(100);
    return { page, run, complaints };
  }
  return {
    open,
    async close() {
      ends.forEach((end) => end());
      await browser.close();
      server.close();
    },
  };
}
