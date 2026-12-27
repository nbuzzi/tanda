// Builds the program for the system that it runs on: the screen, the command `tanda`, the page, the licenses, the packages, and their sums in out/.
// Nobody starts it by hand: windows.ps1 and linux.sh do.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, cpSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = fileURLToPath(new URL("../../../", import.meta.url));
const windows = process.platform === "win32";
const target = process.env.CARGO_TARGET_DIR ?? `${here}target`;
const environment = { ...process.env, CARGO_TARGET_DIR: target, CI: "true" };

/** @param {string} folder @param {string} program @param {string[]} args */
function run(folder, program, ...args) {
  console.log(`\n> ${program} ${args.join(" ")}`);
  // npm and npx are scripts on Windows.
  const [name, all] = windows && /^np[mx]$/.test(program) ? ["cmd", ["/d", "/c", program, ...args]] : [program, args];
  execFileSync(name, all, { cwd: folder, stdio: "inherit", env: environment });
}

const { version } = JSON.parse(readFileSync(`${here}package.json`, "utf8"));
const same = (/** @type {string} */ path, /** @type {RegExp} */ what) => {
  if (what.exec(readFileSync(path, "utf8"))?.[1] !== version) throw new Error(`${path} has another version than ${version}`);
};
same(`${root}Cargo.toml`, /^version = "(.+)"$/m);
same(`${here}Cargo.toml`, /^version = "(.+)"$/m);

run(`${here}../ui`, "npm", "ci");
run(`${here}../ui`, "npm", "run", "build");
run(here, "npm", "ci");
run(here, "node", "page.mjs");

const triple = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))?.[1];
const exe = windows ? ".exe" : "";
run(root, "cargo", "build", "--release", "--locked", "-p", "tanda-cli");
run(root, "rustup", "target", "add", "wasm32-unknown-unknown");
run(root, "cargo", "build", "--release", "--locked", "-p", "tanda-wasm", "--target", "wasm32-unknown-unknown");
rmSync(`${here}bin`, { recursive: true, force: true });
mkdirSync(`${here}bin`);
copyFileSync(`${target}/release/tanda${exe}`, `${here}bin/tanda-${triple}${exe}`);
copyFileSync(`${target}/wasm32-unknown-unknown/release/tanda_wasm.wasm`, `${here}bin/tanda.wasm`);
run(here, "node", "licenses.mjs");

rmSync(`${target}/release/bundle`, { recursive: true, force: true });
run(here, "npx", "tauri", "build", "--bundles", windows ? "nsis" : "deb,appimage", "--", "--locked");

const out = `${here}out/`;
rmSync(out, { recursive: true, force: true });
mkdirSync(out);
const arch = process.arch === "arm64" ? "arm64" : "x64";
const name = `tanda-ide-${version}-${windows ? "windows" : "linux"}-${arch}`;
/** @param {string} kind @param {string} end */
const take = (kind, end) => {
  const folder = `${target}/release/bundle/${kind}/`;
  const [file, more] = readdirSync(folder).filter((one) => one.endsWith(end));
  if (!file || more) throw new Error(`${folder} has not exactly one ${end}`);
  copyFileSync(folder + file, `${out}${name}${windows ? "-setup" : ""}${end}`);
};
if (windows) {
  take("nsis", ".exe");
  // The same program without an installer. The folder `data` beside it says that everything stays there.
  const folder = `${target}/portable/${name}`;
  rmSync(`${target}/portable`, { recursive: true, force: true });
  mkdirSync(`${folder}/data`, { recursive: true });
  for (const one of ["tanda-ide.exe", "tanda.exe"]) copyFileSync(`${target}/release/${one}`, `${folder}/${one}`);
  copyFileSync(`${here}bin/tanda.wasm`, `${folder}/tanda.wasm`);
  copyFileSync(`${here}bin/LICENSES.txt`, `${folder}/LICENSES.txt`);
  copyFileSync(`${root}LICENSE`, `${folder}/LICENSE`);
  cpSync(`${here}installer/portable.txt`, `${folder}/data/README.txt`);
  // The tar of Windows writes zip files too.
  execFileSync(`${process.env.SystemRoot}\\System32\\tar.exe`, ["-a", "-c", "-f", `${out}${name}-portable.zip`, "-C", `${target}/portable`, name], { stdio: "inherit" });
} else {
  take("deb", ".deb");
  take("appimage", ".AppImage");
  chmodSync(`${out}${name}.AppImage`, 0o755);
}

const files = readdirSync(out).sort();
writeFileSync(`${out}SHA256SUMS`, files.map((file) => `${createHash("sha256").update(readFileSync(out + file)).digest("hex")}  ${file}\n`).join(""));
console.log(`\n${out}`);
for (const file of files) console.log(`${String(statSync(out + file).size).padStart(12)} bytes  ${file}`);
for (const one of ["tanda-ide", "tanda"]) console.log(`${String(statSync(`${target}/release/${one}${exe}`).size).padStart(12)} bytes  the program ${one}${exe} in them`);
