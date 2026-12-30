// The part of Tanda that only VS Code needs. What is known about a program comes from `tanda lsp`.
import { homedir } from "node:os";
import { dirname } from "node:path";
import * as vscode from "vscode";
import { LanguageClient } from "vscode-languageclient/node";
import { find, flags, speed, type Permissions } from "./program";
import { views } from "./views";

const INSTALL = "https://tandalang.dev/install/";
let client: LanguageClient | undefined;

export async function activate(context: vscode.ExtensionContext) {
  const changed = new vscode.EventEmitter<void>();
  const looked = views(quiet);
  context.subscriptions.push(
    changed,
    looked,
    vscode.commands.registerCommand("tanda.run", (uri?: unknown) => file("Run", [], uri)),
    vscode.commands.registerCommand("tanda.plan", (uri?: unknown) => file("Plan", ["plan"], uri)),
    vscode.commands.registerCommand("tanda.watch", (uri?: unknown) => file("Watch", ["--watch"], uri)),
    vscode.commands.registerCommand("tanda.test", (uri?: unknown) => file("Test", ["test"], uri)),
    vscode.commands.registerCommand("tanda.undo", undo),
    vscode.workspace.onDidGrantWorkspaceTrust(async () => {
      changed.fire();
      looked.all();
      await serve();
    }),
    vscode.workspace.onDidChangeConfiguration(async (e) => {
      if (!e.affectsConfiguration("tanda")) return;
      changed.fire();
      if (e.affectsConfiguration("tanda.path")) {
        looked.all();
        await stop();
        await serve();
      }
    }),
  );
  // Editors made from VS Code may not have this part.
  if (typeof vscode.lm?.registerMcpServerDefinitionProvider === "function") {
    const provider = { onDidChangeMcpServerDefinitions: changed.event, provideMcpServerDefinitions: agents };
    context.subscriptions.push(vscode.lm.registerMcpServerDefinitionProvider("tanda.mcp", provider));
  }
  looked.all();
  await serve();
}

export function deactivate() {
  return stop();
}

/** The program, or undefined after saying why not. Before the folder is trusted there is none. */
function program(): string | undefined {
  if (!vscode.workspace.isTrusted) {
    void say("Nothing of this folder is run until you trust it.", { "Manage Trust": () => vscode.commands.executeCommand("workbench.trust.manage") });
    return;
  }
  const setting = vscode.workspace.getConfiguration("tanda").get<string>("path", "").trim();
  const found = find(setting);
  if (!found) {
    const why = setting ? `The setting tanda.path has no full path of a program: ${setting}` : "The program tanda was not found in PATH.";
    void say(why, {
      "How to Install": () => vscode.env.openExternal(vscode.Uri.parse(INSTALL)),
      "Set Its Path": () => vscode.commands.executeCommand("workbench.action.openSettings", "tanda.path"),
    });
  }
  return found;
}

/** The same without a message, for what nobody asked for by hand */
function quiet(): string | undefined {
  return vscode.workspace.isTrusted ? find(vscode.workspace.getConfiguration("tanda").get<string>("path", "").trim()) : undefined;
}

async function say(message: string, buttons: Record<string, () => unknown>) {
  const chosen = await vscode.window.showErrorMessage(message, ...Object.keys(buttons));
  if (chosen) await buttons[chosen]();
}

// ---- the language server ----

async function serve() {
  if (client || !vscode.workspace.isTrusted) return;
  const command = program();
  if (!command) return;
  const own = new LanguageClient(
    "tanda",
    "Tanda",
    // It reads no file, so it does not have to be started in the open folder.
    { command, args: ["lsp"], options: { cwd: homedir() } },
    { documentSelector: [{ language: "tanda" }], initializationOptions: { lenses: true } },
  );
  client = own;
  try {
    await own.start();
  } catch (e) {
    if (client === own) client = undefined;
    void say(`${command} does not answer to "tanda lsp". An older one does not have it. ${e instanceof Error ? e.message : e}`, {
      "How to Install": () => vscode.env.openExternal(vscode.Uri.parse(INSTALL)),
    });
  }
}

async function stop() {
  const old = client;
  client = undefined;
  // One that never started cannot be stopped, and that is no news.
  await old?.stop().catch(() => undefined);
}

// ---- running ----

function permissions(scope: vscode.Uri): string[] {
  const all = vscode.workspace.getConfiguration("tanda.permissions", scope);
  const list = (name: string) => all.get<string[]>(name, []);
  const p: Permissions = {
    exec: list("exec"),
    net: list("net"),
    env: list("env"),
    read: list("read"),
    write: list("write"),
    readOnly: all.get<boolean>("readOnly", false),
  };
  return flags(p);
}

/** The button of the server gives the address as text, the menu gives a Uri, and the palette gives nothing. */
async function file(title: string, words: string[], from: unknown) {
  const uri = typeof from === "string" ? vscode.Uri.parse(from) : from instanceof vscode.Uri ? from : vscode.window.activeTextEditor?.document.uri;
  if (!uri) return void vscode.window.showErrorMessage("Open a Tanda program first.");
  if (uri.scheme !== "file") return void vscode.window.showErrorMessage("Save the program as a file first.");
  const doc = await vscode.workspace.openTextDocument(uri);
  if (doc.isDirty && !(await doc.save())) return void vscode.window.showErrorMessage("The program could not be saved, so it was not run.");
  const folder = vscode.workspace.getWorkspaceFolder(uri);
  const own = vscode.workspace.getConfiguration("tanda", uri);
  const how = title.toLowerCase() as "run" | "watch" | "test" | "plan";
  let fast: string[];
  try {
    fast = speed(how, { native: own.get<boolean>("native", false), workers: own.get<number>("workers", 0) });
  } catch (e) {
    return void vscode.window.showErrorMessage(`Not run: ${e instanceof Error ? e.message : e}`);
  }
  return start(title, folder?.uri ?? vscode.Uri.file(dirname(uri.fsPath)), [...fast, ...words, uri.fsPath]);
}

async function undo() {
  const active = vscode.window.activeTextEditor?.document.uri;
  const folders = vscode.workspace.workspaceFolders ?? [];
  const folder = (active && vscode.workspace.getWorkspaceFolder(active)) ?? (folders.length === 1 ? folders[0] : undefined);
  const root = folder?.uri ?? (active?.scheme === "file" ? vscode.Uri.file(dirname(active.fsPath)) : undefined);
  if (!root) return void vscode.window.showErrorMessage("Open a file of the folder whose last run you want to undo.");
  return start("Undo", root, ["undo"]);
}

/** In a terminal, where the whole command with its permissions can be seen. */
async function start(title: string, root: vscode.Uri, words: string[]) {
  const command = program();
  if (!command) return;
  let args: string[];
  try {
    args = [...permissions(root), `--root=${root.fsPath}`, ...words];
  } catch (e) {
    return void vscode.window.showErrorMessage(`Not run: ${e instanceof Error ? e.message : e}`);
  }
  const run = new vscode.ProcessExecution(command, args, { cwd: root.fsPath });
  const scope = vscode.workspace.getWorkspaceFolder(root) ?? vscode.TaskScope.Workspace;
  const task = new vscode.Task({ type: "tanda", words }, scope, title, "tanda", run, []);
  task.presentationOptions = { echo: true, reveal: vscode.TaskRevealKind.Always, clear: true, showReuseMessage: false };
  return vscode.tasks.executeTask(task);
}

// ---- agents ----

/** `tanda mcp` for each open folder, with the same permissions as a run. The editor asks at any time, so a problem here is not shown. */
function agents(): vscode.McpStdioServerDefinition[] {
  const command = quiet();
  if (!command) return [];
  const folders = (vscode.workspace.workspaceFolders ?? []).filter((f) => f.uri.scheme === "file");
  return folders.flatMap((folder) => {
    try {
      const label = folders.length === 1 ? "Tanda" : `Tanda (${folder.name})`;
      const server = new vscode.McpStdioServerDefinition(label, command, [...permissions(folder.uri), `--root=${folder.uri.fsPath}`, "mcp"]);
      server.cwd = folder.uri;
      return [server];
    } catch {
      return [];
    }
  });
}
