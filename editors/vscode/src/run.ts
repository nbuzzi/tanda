// Runs programs as tasks: in a terminal, where the whole command with its permissions can be seen.
import { dirname, isAbsolute, join } from "node:path";
import * as vscode from "vscode";
import { flags } from "./program";
import { look, program, say } from "./setup";

const { t } = vscode.l10n;

export const COMMANDS = ["run", "plan", "check", "test"] as const;
export type Command = (typeof COMMANDS)[number];

interface Definition extends vscode.TaskDefinition {
  type: "tanda";
  command: Command | "undo";
  file?: string;
  only?: string[];
}

/** The permissions of the settings, as options. Throws when a setting has a value that is none. */
export function permissions(scope: vscode.Uri): string[] {
  const all = vscode.workspace.getConfiguration("tanda.permissions", scope);
  const list = (name: string) => all.get<string[]>(name, []);
  try {
    const [exec, net, env, read, write] = ["exec", "net", "env", "read", "write"].map(list);
    return flags({ exec, net, env, read, write, readOnly: all.get<boolean>("readOnly", false) });
  } catch (e) {
    throw new Error(t("Not run, because a setting has a value that cannot be used: {0}", e instanceof Error ? e.message : String(e)));
  }
}

/** The project of a file: the open folder with it, or else its own folder */
export function project(file: vscode.Uri): vscode.Uri {
  return vscode.workspace.getWorkspaceFolder(file)?.uri ?? vscode.Uri.file(dirname(file.fsPath));
}

/** Saves a file that is open and was changed. False after saying that it did not work. */
export async function saved(uri: vscode.Uri): Promise<boolean> {
  const doc = vscode.workspace.textDocuments.find((d) => d.uri.toString() === uri.toString());
  if (!doc?.isDirty || (await doc.save())) return true;
  // When the editor is saving it in the same moment, `save` does nothing and gives false.
  for (let i = 0; doc.isDirty && i < 20; i++) await new Promise((done) => setTimeout(done, 100));
  if (!doc.isDirty || (await doc.save())) return true;
  void say(t("The program could not be saved, so it was not run."));
  return false;
}

/** The button of the server gives the address as text, the menus give a Uri, and the palette gives nothing. */
export async function file(command: Command, from: unknown, only: unknown) {
  const uri = typeof from === "string" ? vscode.Uri.parse(from) : from instanceof vscode.Uri ? from : vscode.window.activeTextEditor?.document.uri;
  if (!uri || (!uri.path.endsWith(".tanda") && vscode.window.activeTextEditor?.document.languageId !== "tanda")) {
    return void say(t("Open a Tanda program first."));
  }
  if (uri.scheme !== "file") return void say(t("Save the program as a file first."));
  if (!(await saved(uri))) return;
  const definition: Definition = { type: "tanda", command, file: uri.fsPath };
  if (typeof only === "string") definition.only = [only];
  return start(definition, project(uri));
}

export async function undo() {
  const active = vscode.window.activeTextEditor?.document.uri;
  const folders = vscode.workspace.workspaceFolders ?? [];
  const inside = active && vscode.workspace.getWorkspaceFolder(active);
  const root = inside?.uri ?? (folders.length === 1 ? folders[0].uri : active?.scheme === "file" ? vscode.Uri.file(dirname(active.fsPath)) : undefined);
  if (!root) return void say(t("Open a file of the folder whose last run you want to undo."));
  return start({ type: "tanda", command: "undo" }, root);
}

async function start(definition: Definition, root: vscode.Uri) {
  const command = await program();
  if (!command) return;
  try {
    return await vscode.tasks.executeTask(task(command, definition, root));
  } catch (e) {
    void say(e instanceof Error ? e.message : String(e));
  }
}

const TITLES: Record<Definition["command"], () => string> = {
  run: () => t("run"),
  plan: () => t("plan"),
  check: () => t("check"),
  test: () => t("test"),
  undo: () => t("undo"),
};

function task(command: string, definition: Definition, root: vscode.Uri, name?: string): vscode.Task {
  const { file, only = [] } = definition;
  const words = definition.command === "run" ? [] : [definition.command];
  // Such as ${file}, which the editor fills in later, stays as it is.
  const full = file && (isAbsolute(file) || file.startsWith("${") ? file : join(root.fsPath, file));
  const args = ["--file-names", ...permissions(root), `--root=${root.fsPath}`, ...words, ...only.map((n) => `--only=${n}`), ...(full ? [full] : [])];
  const run = new vscode.ProcessExecution(command, args, { cwd: root.fsPath });
  const scope = vscode.workspace.getWorkspaceFolder(root) ?? vscode.TaskScope.Workspace;
  const title = name ?? TITLES[definition.command]();
  const out = new vscode.Task(definition, scope, title, "tanda", run, ["$tanda", "$tanda-run"]);
  out.presentationOptions = { echo: true, reveal: vscode.TaskRevealKind.Always, clear: true, showReuseMessage: false };
  if (definition.command === "test") out.group = vscode.TaskGroup.Test;
  return out;
}

/** The tasks of the program in front, and those that a folder has in its tasks.json */
export const provider: vscode.TaskProvider = {
  async provideTasks() {
    const active = vscode.window.activeTextEditor?.document;
    const found = await look();
    if (!("file" in found) || active?.languageId !== "tanda" || active.uri.scheme !== "file") return [];
    const root = project(active.uri);
    const inside = vscode.workspace.getWorkspaceFolder(active.uri);
    const file = inside ? vscode.workspace.asRelativePath(active.uri, false) : active.uri.fsPath;
    try {
      return COMMANDS.map((command) => task(found.file, { type: "tanda", command, file }, root, `${TITLES[command]()} ${file}`));
    } catch {
      return [];
    }
  },
  async resolveTask(given) {
    const definition = given.definition as Definition;
    const scope = given.scope;
    const folder = typeof scope === "object" ? scope : vscode.workspace.workspaceFolders?.[0];
    if (!folder || !COMMANDS.includes(definition.command as Command) || typeof definition.file !== "string") return undefined;
    const command = await program();
    try {
      return command ? task(command, definition, folder.uri, given.name) : undefined;
    } catch (e) {
      return void say(e instanceof Error ? e.message : String(e));
    }
  },
};
