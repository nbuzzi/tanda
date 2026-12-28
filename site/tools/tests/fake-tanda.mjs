// Stands in for the compiler. A program says in its first line what should happen: `// print TEXT`, `// cat FILE`, `// refuse CODE`, `// stop CODE`,
// `// ask ADDRESS`, and `// allowed`, which prints the options. `// serve` is a server that repeats what it is asked.
import { readFileSync } from "node:fs";
import { createServer } from "node:http";

const checking = process.argv[2] === "check";
const [, verb, rest] = readFileSync(process.argv[2] === "server.tanda" ? "server.tanda" : 0, "utf8").match(/^\/\/ (\w+) ?(.*)/m) ?? [];
if (verb === "refuse") {
  console.error(`${rest} 1:1 refused`);
  process.exit(2);
}
if (checking) process.exit(0);
if (verb === "stop") {
  console.error(`${rest} 1:1 stopped`);
  process.exit(1);
}
if (verb === "print") console.log(rest);
if (verb === "cat") process.stdout.write(readFileSync(rest, "utf8"));
if (verb === "ask") console.log(await (await fetch(rest)).text());
if (verb === "allowed") console.log(process.argv.slice(3).join(" "));
if (verb === "serve") {
  const server = createServer(async (request, response) => {
    let text = "";
    for await (const part of request) text += part;
    if (request.headers["x-name"]) response.setHeader("X-Name", request.headers["x-name"]);
    response.end(`${request.method} ${request.url} ${text}`.trim());
  });
  server.listen(0, "127.0.0.1", () => console.log(`listening http://127.0.0.1:${server.address().port}`));
}
