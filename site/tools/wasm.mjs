// Builds the WebAssembly of the playground from crates/playground, and puts it where the page and the tests take it.
// usage: node tools/wasm.mjs     Needs Rust with the target wasm32-unknown-unknown. README.md says what a host without Rust does.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { brotliCompressSync, gzipSync } from "node:zlib";

const root = fileURLToPath(new URL("../../", import.meta.url));
const out = fileURLToPath(new URL("../src/playground/tanda.wasm", import.meta.url));
const target = "wasm32-unknown-unknown";
const stop = (msg) => {
  console.error(`wasm: ${msg}`);
  process.exit(1);
};

/** Of everything that the module is made from. A file that was brought here says with it for which sources it was built. */
function sources() {
  const crates = ["core", "syntax", "check", "vm", "std", "playground", "cli", "host"].map((name) => `crates/${name}`);
  const inside = (folder) =>
    readdirSync(join(root, folder), { withFileTypes: true }).flatMap((item) => (item.isDirectory() ? inside(`${folder}/${item.name}`) : `${folder}/${item.name}`));
  const files = ["Cargo.toml", "Cargo.lock", ...crates.flatMap((crate) => [`${crate}/Cargo.toml`, ...inside(`${crate}/src`)]), "crates/playground/build.rs"];
  const hash = createHash("sha256");
  for (const file of files.sort()) hash.update(`${file}\0${readFileSync(join(root, file), "utf8").replace(/\r\n/g, "\n")}\0`);
  return hash.digest("hex");
}

const stamp = `${out}.sources`;
if (spawnSync("cargo", ["--version"]).status !== 0) {
  const how = "site/README.md says how a host without Rust gets it";
  if (!existsSync(out)) stop(`there is no Rust here and no site/src/playground/tanda.wasm: ${how}`);
  if (!existsSync(stamp) || readFileSync(stamp, "utf8").trim() !== sources()) stop(`tanda.wasm was built from other sources than these: ${how}`);
  console.log("wasm: there is no Rust here, and tanda.wasm was built from these sources");
  process.exit(0);
}

// Messages of errors inside of the module have the path of a source file, and it must not say on whose computer it was built.
const cargo = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
const hide = [[cargo, "/cargo"], [root.replace(/[\\/]$/, ""), "/tanda"]].map(([from, to]) => `--remap-path-prefix=${from}=${to}`);
const done = spawnSync("cargo", ["build", "-p", "tanda-playground", "--profile", "web", "--target", target, "--locked"], {
  cwd: root,
  stdio: "inherit",
  env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: hide.join("\x1f") },
});
if (done.status !== 0) stop(`it was not built. If the target is missing: rustup target add ${target}`);
copyFileSync(join(process.env.CARGO_TARGET_DIR ?? join(root, "target"), target, "web/tanda_playground.wasm"), out);
writeFileSync(stamp, `${sources()}\n`);

const bytes = readFileSync(out);
const kb = (n) => `${Math.round(n / 1000)} kB`;
console.log(`wasm: ${kb(bytes.length)}, ${kb(gzipSync(bytes, { level: 9 }).length)} with gzip, ${kb(brotliCompressSync(bytes).length)} with brotli`);
