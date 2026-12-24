// Which program tanda is used, and what a person can do when there is none.
import { statSync } from "node:fs";
import * as vscode from "vscode";
import { examine, find, type State } from "./program";

const { t } = vscode.l10n;
const INSTALL = "https://tandalang.dev/install/";

/** What was found out about a file, as long as the file is the same one */
const known = new Map<string, Promise<State>>();

export function setting(): string {
  return vscode.workspace.getConfiguration("tanda").get<string>("path", "").trim();
}

export type Found = { file: string; version: string } | { problem: string; untrusted?: true };

/** The program, when it can be used, or why not. Before the folder is trusted there is none. */
export async function look(): Promise<Found> {
  if (!vscode.workspace.isTrusted) return { problem: t("Nothing in this folder is run until you trust it."), untrusted: true };
  const [own, file] = [setting(), find(setting())];
  if (!file) {
    return {
      problem: own
        ? t("The setting tanda.path does not hold the full path of a program: {0}", own)
        : t("The program tanda is not installed, or it is not in the PATH that this editor knows. After installing it, restart the editor or set its path."),
    };
  }
  let state: State = { is: "broken", why: "" };
  try {
    const { mtimeMs, size } = statSync(file);
    const key = `${file}|${mtimeMs}|${size}`;
    const asked = known.get(key) ?? examine(file);
    known.set(key, asked);
    state = await asked;
    // It may only have been busy: ask again the next time.
    if (state.is === "broken") known.delete(key);
  } catch {
    // It went away in this moment.
  }
  if (state.is === "good") return { file, version: state.version };
  if (state.is === "old") return { problem: t("{0} is Tanda {1}, which is too old for this extension. Install the current one.", file, state.version) };
  return { problem: t("{0} is not a working tanda: {1}", file, state.why) };
}

export async function say(message: string, buttons: Record<string, () => unknown> = {}) {
  const chosen = await vscode.window.showErrorMessage(message, ...Object.keys(buttons));
  if (chosen) await buttons[chosen]();
}

export function explain(found: { problem: string; untrusted?: true }) {
  if (found.untrusted) {
    return say(found.problem, { [t("Manage Trust")]: () => vscode.commands.executeCommand("workbench.trust.manage") });
  }
  return say(found.problem, {
    [t("How to Install")]: () => vscode.env.openExternal(vscode.Uri.parse(INSTALL)),
    [t("Set Its Path")]: () => vscode.commands.executeCommand("workbench.action.openSettings", "tanda.path"),
    [t("Try Again")]: () => vscode.commands.executeCommand("tanda.restart"),
  });
}

/** The path of the program for something that the person asked for; says why there is none. */
export async function program(): Promise<string | undefined> {
  const found = await look();
  if ("file" in found) return found.file;
  void explain(found);
  return undefined;
}
