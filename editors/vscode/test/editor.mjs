// Starts a real VS Code with the extension, with its own folders for the user and for extensions. Needs a screen (xvfb-run on a server).
//   TANDA=/path/of/tanda npm run test:editor [trusted untrusted missing old packed]
// `old` needs TANDA_OLD, a tanda without a language server, and `packed` the file of `npm run package`.
// CODE=/path/of/an/editor uses that one (CLI is its command when that is not bin/code), and VSCODE_VERSION=1.101.0 another version than the newest.
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";
import { downloadAndUnzipVSCode, resolveCliArgsFromVSCodeExecutablePath, runTests } from "@vscode/test-electron";

const here = fileURLToPath(new URL("..", import.meta.url));
const vsix = join(here, "dist", "tanda.vsix");
const { TANDA, TANDA_OLD, CODE, CLI, VSCODE_VERSION } = process.env;
if (!TANDA) throw new Error("TANDA has to be the full path of the program");
const editor = CODE ?? (await downloadAndUnzipVSCode(VSCODE_VERSION));
const all = ["trusted", "untrusted", "missing", ...(TANDA_OLD ? ["old"] : []), ...(existsSync(vsix) ? ["packed"] : [])];
const wanted = process.argv.slice(2);

for (const mode of wanted.length ? wanted : all) {
  // Spaces and letters that are not ASCII, as in the folders of people
  const dir = mkdtempSync(join(tmpdir(), "tanda ñ "));
  const [folder, user, extensions, programs] = ["my project", "user", "extensions", "my programs"].map((name) => join(dir, name));
  mkdirSync(join(folder, ".vscode"), { recursive: true });
  mkdirSync(join(user, "User", "globalStorage"), { recursive: true });
  mkdirSync(programs);
  const tanda = join(programs, basename(TANDA));
  copyFileSync(mode === "old" ? TANDA_OLD : TANDA, tanda);
  // What a folder says about the program is never used.
  writeFileSync(join(folder, ".vscode", "settings.json"), JSON.stringify({ "tanda.path": "/from/the/folder" }));
  const settings = {
    "tanda.path": mode === "missing" ? join(programs, "nothing") : tanda,
    "security.workspace.trust.enabled": mode === "untrusted",
    "security.workspace.trust.startupPrompt": "never",
    "telemetry.telemetryLevel": "off",
    "update.mode": "none",
    "extensions.autoUpdate": false,
    "workbench.startupEditor": "none",
    "chat.disableAIFeatures": true,
  };
  writeFileSync(join(user, "User", "settings.json"), JSON.stringify(settings));
  const profile = [`--user-data-dir=${user}`, `--extensions-dir=${extensions}`];
  // A small window
  const window = { mode: 1, x: 20, y: 20, width: Number(process.env.WIDTH ?? 720), height: 520 };
  writeFileSync(join(user, "User", "globalStorage", "storage.json"), JSON.stringify({ windowsState: { lastActiveWindow: { uiState: window }, openedWindows: [] } }));
  try {
    if (mode === "packed") {
      const [cli, ...args] = resolveCliArgsFromVSCodeExecutablePath(editor, { reuseMachineInstall: true });
      if (CLI) args.splice(0);
      const quote = (s) => (process.platform === "win32" ? `"${s}"` : s);
      const done = spawnSync(quote(CLI ?? cli), [...args, ...profile, "--install-extension", vsix].map(quote), { encoding: "utf8", shell: process.platform === "win32" });
      if (done.status !== 0) throw new Error(`not installed: ${done.stdout}${done.stderr}${done.error ?? ""}`);
    }
    await runTests({
      vscodeExecutablePath: editor,
      extensionDevelopmentPath: mode === "packed" ? join(here, "test", "empty") : here,
      extensionTestsPath: join(here, "test", "inside.cjs"),
      extensionTestsEnv: { TANDA_MODE: mode },
      enableWorkspaceTrust: true,
      launchArgs: [folder, ...profile, ...(mode === "packed" ? [] : ["--disable-extensions"]), "--disable-gpu", "--skip-welcome", "--skip-release-notes"],
    });
  } finally {
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
  }
}
