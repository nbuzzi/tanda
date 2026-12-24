// Gives out dist/ as a host does, with the policy in the headers that a strict host would send.
import { createServer } from "node:http";
import { existsSync, readFileSync, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../../dist/", import.meta.url));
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
    const headers = { "Content-Type": types[extname(file)] ?? "application/octet-stream", "X-Content-Type-Options": "nosniff" };
    if (/worker/.test(file)) headers["Content-Security-Policy"] = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'";
    // The page of the playground does not need WebAssembly itself, only its worker does.
    const body = readFileSync(file);
    response.writeHead(200, headers).end(/playground.index\.html$/.test(file) ? body.toString().replace(" 'wasm-unsafe-eval'", "") : body);
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return { url: `http://127.0.0.1:${server.address().port}`, asked, close: () => (server.closeAllConnections(), server.close()) };
}
