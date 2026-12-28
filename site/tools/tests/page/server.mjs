// Gives out dist/ as the host does: with the headers of vercel.json, and compressed.
import { createServer } from "node:http";
import { existsSync, readFileSync, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { constants, brotliCompressSync } from "node:zlib";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../../dist/", import.meta.url));
const { headers: rules } = JSON.parse(readFileSync(new URL("../../../vercel.json", import.meta.url), "utf8"));
/** What vercel.json says for an address. A later rule replaces the header of an earlier one. */
export const headersFor = (path) =>
  Object.fromEntries(rules.filter(({ source }) => new RegExp(`^${source}$`).test(path)).flatMap(({ headers }) => headers.map(({ key, value }) => [key, value])));
const small = new Map();
const types = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".png": "image/png", ".webp": "image/webp" };

/** @returns {Promise<{url: string, asked: string[], close: () => void}>} `asked` has every address that was asked for. */
export async function serve() {
  const asked = [];
  const server = createServer((request, response) => {
    asked.push(request.url);
    const path = normalize(decodeURIComponent(new URL(request.url, "http://x").pathname));
    let file = join(root, path);
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
    if (!file.startsWith(normalize(root)) || !existsSync(file)) return void response.writeHead(404).end();
    // The type of .wasm is left out on purpose: not every host knows it.
    const headers = { "Content-Type": types[extname(file)] ?? "application/octet-stream", ...headersFor(path.replace(/\\/g, "/")) };
    // The page of the playground does not need WebAssembly itself, only its worker does.
    let body = readFileSync(file);
    if (/playground.index\.html$/.test(file)) body = Buffer.from(body.toString().replace(" 'wasm-unsafe-eval'", ""));
    if (/\.(html|js|css|svg|json|wasm|md|txt)$/.test(file) && /\bbr\b/.test(request.headers["accept-encoding"] ?? "")) {
      headers["Content-Encoding"] = "br";
      if (!small.has(file)) small.set(file, brotliCompressSync(body, { params: { [constants.BROTLI_PARAM_QUALITY]: 5 } }));
      body = small.get(file);
    }
    response.writeHead(200, headers).end(body);
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return { url: `http://127.0.0.1:${server.address().port}`, asked, close: () => (server.closeAllConnections(), server.close()) };
}
