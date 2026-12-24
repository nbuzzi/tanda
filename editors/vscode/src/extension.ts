// The part of Tanda that only VS Code needs. What is known about a program comes from `tanda lsp`.
import * as vscode from "vscode";
import { example } from "./example";
import { find } from "./program";
import { file, permissions, provider, undo } from "./run";
import { Server } from "./server";
import { setting } from "./setup";
import { tests, type Tests } from "./tests";

let server: Server | undefined;

/** Gives the test view to test/inside.cjs, and nothing to other extensions. */
export async function activate(context: vscode.ExtensionContext): Promise<Tests | undefined> {
  const own = (server = new Server());
  const view = tests(own);
  const agentsChanged = new vscode.EventEmitter<void>();
  context.subscriptions.push(
    own,
    agentsChanged,
    ...(["run", "plan", "test"] as const).map((name) => vscode.commands.registerCommand(`tanda.${name}`, (uri?: unknown, only?: unknown) => file(name, uri, only))),
    vscode.commands.registerCommand("tanda.undo", undo),
    vscode.commands.registerCommand("tanda.example", example),
    vscode.commands.registerCommand("tanda.walkthrough", async () => {
      await vscode.commands.executeCommand("workbench.action.openWalkthrough", `${context.extension.id}#start`, false);
      own.tell();
    }),
    vscode.commands.registerCommand("tanda.restart", async () => {
      await own.stop();
      await own.start(true);
    }),
    vscode.commands.registerCommand("tanda.stop", () => own.stop(true)),
    vscode.tasks.registerTaskProvider("tanda", provider),
    view,
    // Without a program, the first Tanda file that is opened is the moment to say so.
    vscode.workspace.onDidOpenTextDocument((doc) => {
      if (doc.languageId === "tanda") void own.start();
    }),
    vscode.workspace.onDidGrantWorkspaceTrust(async () => {
      agentsChanged.fire();
      await own.start();
    }),
    vscode.workspace.onDidChangeConfiguration(async (e) => {
      if (e.affectsConfiguration("tanda.inlayHints") || e.affectsConfiguration("tanda.codeLens")) own.refresh();
      if (e.affectsConfiguration("tanda.permissions") || e.affectsConfiguration("tanda.path")) agentsChanged.fire();
      if (e.affectsConfiguration("tanda.path")) {
        await own.stop();
        await own.start();
      }
    }),
  );
  // Editors made from VS Code may not have this part.
  if (typeof vscode.lm?.registerMcpServerDefinitionProvider === "function") {
    const definitions = { onDidChangeMcpServerDefinitions: agentsChanged.event, provideMcpServerDefinitions: agents };
    context.subscriptions.push(vscode.lm.registerMcpServerDefinitionProvider("tanda.mcp", definitions));
  }
  await own.start();
  return context.extensionMode === vscode.ExtensionMode.Test ? view : undefined;
}

export function deactivate() {
  return server?.stop();
}

/** `tanda mcp` for each open folder, with the same permissions as a run. The editor asks at any time, so a problem here is not shown. */
function agents(): vscode.McpStdioServerDefinition[] {
  const command = vscode.workspace.isTrusted && find(setting());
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
