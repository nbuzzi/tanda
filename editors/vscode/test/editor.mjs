// Starts a real VS Code with the extension. Needs a screen (xvfb-run on a server) and TANDA=/path/of/tanda.
// VSCODE=/path/of/Code takes a VS Code that is already there instead of downloading one.
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { runTests } from "@vscode/test-electron";

const here = fileURLToPath(new URL("..", import.meta.url));
for (const trusted of [true, false]) {
  const dir = mkdtempSync(join(tmpdir(), "tanda-"));
  const [folder, user] = [join(dir, "project"), join(dir, "user")];
  mkdirSync(join(folder, ".vscode"), { recursive: true });
  mkdirSync(join(user, "User"), { recursive: true });
  // What a folder says about the program is never used.
  writeFileSync(join(folder, ".vscode", "settings.json"), JSON.stringify({ "tanda.path": "/from/the/folder" }));
  const settings = { "tanda.path": process.env.TANDA, "security.workspace.trust.enabled": !trusted, "security.workspace.trust.startupPrompt": "never" };
  writeFileSync(join(user, "User", "settings.json"), JSON.stringify(settings));
  try {
    await runTests({
      extensionDevelopmentPath: here,
      vscodeExecutablePath: process.env.VSCODE,
      extensionTestsPath: join(here, "test", "inside.cjs"),
      extensionTestsEnv: { TANDA_TRUSTED: String(trusted) },
      enableWorkspaceTrust: true,
      launchArgs: [folder, `--user-data-dir=${user}`, `--extensions-dir=${join(dir, "extensions")}`, "--disable-extensions", "--disable-gpu"],
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
