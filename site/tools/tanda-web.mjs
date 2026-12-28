// The WebAssembly of the playground with the options of the command `tanda`, so that the same tests can run both:
//   node tools/check-examples.mjs tools/tanda-web.mjs
// Runs `tanda [run|check|plan|test] -` or `-e PROGRAM` with the files of the folder where it is started. It changes none of them.
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { engine } from "../src/playground/engine.mjs";

const args = process.argv.slice(2);
const request = { do: "run", source: undefined, files: [], cut: true };
const allowed = [];
for (let i = 0; i < args.length; i++) {
  const arg = args[i];
  if (["check", "plan", "run", "test"].includes(arg)) request.do = arg;
  else if (arg === "--plan") request.do = "plan";
  else if (arg === "--all") request.cut = false;
  else if (arg === "--seconds" || arg === "--steps") request[arg.slice(2)] = Number(args[++i]);
  else if (arg.startsWith("--allow-")) allowed.push(arg);
  else if (arg === "-") request.source = readFileSync(0, "utf8");
  else if (arg === "-e") request.source = args[++i];
  else {
    console.error(`tanda-web has no option ${arg}`);
    process.exit(3);
  }
}

for (const item of readdirSync(".", { recursive: true, withFileTypes: true })) {
  if (!item.isFile()) continue;
  const path = `${item.parentPath}/${item.name}`.replace(/\\/g, "/").replace(/^\.\//, "");
  const bytes = readFileSync(path);
  const text = bytes.toString("utf8");
  request.files.push(Buffer.from(text).equals(bytes) ? { path, text } : { path, base64: bytes.toString("base64") });
}

const file = new URL("../src/playground/tanda.wasm", import.meta.url);
if (!existsSync(file)) {
  console.error("there is no tanda.wasm yet: node site/tools/wasm.mjs");
  process.exit(3);
}
const answer = engine(new WebAssembly.Module(readFileSync(file)))(request);
const say = (stream, text) => text && stream.write(text.endsWith("\n") ? text : `${text}\n`);
say(process.stdout, answer.out);
say(process.stderr, answer.error);
// 2 for a program that was refused, 1 for one that failed, as the command.
process.exitCode = answer.ok ? 0 : answer.problems.some(({ code }) => /^[PC]/.test(code)) ? 2 : 1;
