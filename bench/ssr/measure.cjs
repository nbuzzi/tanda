// render NAME PAGE WARM SECONDS: renders in this process and prints the time of each batch in ms. The data is PAGE.json in this folder.
// serve NAME PORT: answers /shop and /table with node:http.
const { readFileSync } = require("node:fs");
const { join } = require("node:path");

const [mode, name, ...rest] = process.argv.slice(2);
const { render } = require(join(__dirname, "dist", `${name}.cjs`));
const data = (page) => JSON.parse(readFileSync(`${page}.json`, "utf8"));

/** Renders for so many seconds. Each batch takes about 20 ms, so that the clock does not matter. */
async function batches(page, given, size, seconds) {
  const times = [];
  const end = performance.now() + seconds * 1000;
  while (performance.now() < end) {
    const start = performance.now();
    for (let i = 0; i < size; i++) {
      const html = render(page, given);
      // Only a promise is waited for: Vue and Angular give one.
      if (typeof html !== "string") await html;
    }
    times.push((performance.now() - start) / size);
  }
  return times;
}

if (mode === "serve") {
  const pages = { "/shop": "shop", "/table": "table" };
  const server = require("node:http").createServer(async (request, response) => {
    const page = pages[request.url];
    if (!page) return response.writeHead(404).end();
    const html = `<!DOCTYPE html><html><head></head><body>${await render(page, data(page))}</body></html>`;
    response.writeHead(200, { "Content-Type": "text/html; charset=utf-8", "Content-Length": Buffer.byteLength(html) }).end(html);
  });
  server.listen(Number(rest[0]), "127.0.0.1", () => console.log(`listening http://127.0.0.1:${server.address().port}`));
} else {
  (async () => {
    const [page, warm, seconds] = [rest[0], Number(rest[1]), Number(rest[2])];
    const given = data(page);
    const first = await batches(page, given, 1, warm);
    const last = first.slice(-9).sort((a, b) => a - b);
    const size = Math.max(1, Math.ceil(20 / last[last.length >> 1]));
    const times = await batches(page, given, size, seconds);
    console.log(JSON.stringify({ size, warm: first.length, times, html: await render(page, given) }));
  })();
}
