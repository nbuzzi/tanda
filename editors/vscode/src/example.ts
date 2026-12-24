// A first program that can be planned, run, tested and undone. test/units.mjs runs it.
import * as vscode from "vscode";
import { first } from "./first";
import { say } from "./setup";

const { t } = vscode.l10n;

/** Puts first.tanda into the open folder. One that is there already is only opened. */
export async function example() {
  const folder = vscode.workspace.workspaceFolders?.[0];
  if (!folder) {
    return say(t("Open a folder first: a program works inside of one folder."), {
      [t("Open Folder")]: () => vscode.commands.executeCommand("workbench.action.files.openFolder"),
    });
  }
  const uri = vscode.Uri.joinPath(folder.uri, "first.tanda");
  try {
    await vscode.workspace.fs.stat(uri);
  } catch {
    try {
      await vscode.workspace.fs.writeFile(uri, new TextEncoder().encode(first(vscode.env.language.startsWith("es"))));
    } catch (e) {
      return say(e instanceof Error ? e.message : String(e));
    }
  }
  await vscode.window.showTextDocument(uri);
}
