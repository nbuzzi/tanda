// Files of views, `x.tanda.html`. The language server reads no files and a view needs the ones that it uses, so `tanda check` looks at a
// view when it is opened and saved.
import { execFile } from "node:child_process";
import { basename, dirname, join, relative, resolve } from "node:path";
import * as vscode from "vscode";
import { place, read, type Mistake } from "./mistakes";

const VIEW = "tanda-html";

/** `command` gives the program, or nothing while the folder is not trusted. It is asked each time and shows no message. */
export function views(command: () => string | undefined): { all: () => void } & vscode.Disposable {
  const list = vscode.languages.createDiagnosticCollection("tanda views");
  const turns = new Map<string, number>();
  const check = (doc: vscode.TextDocument) => {
    if (doc.languageId !== VIEW || doc.uri.scheme !== "file") return;
    const program = command();
    if (!program) return;
    const file = doc.uri.fsPath;
    const root = vscode.workspace.getWorkspaceFolder(doc.uri)?.uri.fsPath ?? dirname(file);
    const turn = (turns.get(file) ?? 0) + 1;
    turns.set(file, turn);
    execFile(program, ["check", "--json", `--root=${root}`, file], { cwd: root, timeout: 20_000, maxBuffer: 8 << 20, windowsHide: true }, (_, out) => {
      // Of two that run at once only the later one counts. Text that changed meanwhile has other lines.
      if (turns.get(file) !== turn || doc.isClosed || doc.isDirty) return;
      const mistakes = read(out);
      if (mistakes) list.set(doc.uri, shown(doc, relative(root, file).replace(/\\/g, "/"), mistakes));
    });
  };
  const all = () => vscode.workspace.textDocuments.forEach(check);
  const parts = [
    list,
    vscode.workspace.onDidOpenTextDocument(check),
    // A record that changed can be the model of a view.
    vscode.workspace.onDidSaveTextDocument((doc) => (doc.languageId === "tanda" || doc.languageId === VIEW) && all()),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId !== VIEW) return;
      turns.delete(doc.uri.fsPath);
      list.delete(doc.uri);
    }),
    vscode.languages.registerCodeActionsProvider(VIEW, { provideCodeActions: repairs }, { providedCodeActionKinds: [vscode.CodeActionKind.QuickFix] }),
    vscode.languages.registerDocumentLinkProvider(VIEW, { provideDocumentLinks: links }),
  ];
  return { all, dispose: () => parts.forEach((part) => part.dispose()) };
}

class Shown extends vscode.Diagnostic {
  fix?: string;
}

function shown(doc: vscode.TextDocument, name: string, mistakes: Mistake[]): Shown[] {
  const make = (range: vscode.Range, { code, msg, fix }: Mistake) => {
    const one = new Shown(range, msg, vscode.DiagnosticSeverity.Error);
    [one.source, one.code] = ["tanda", code];
    if (fix) one.fix = fix;
    return one;
  };
  const own = mistakes.filter(({ file }) => file === name);
  if (own.length) {
    return own.map((mistake) => {
      const line = Math.min(mistake.line - 1, doc.lineCount - 1);
      const [from, to] = place(doc.lineAt(line).text, mistake.column);
      return make(new vscode.Range(line, from, line, to), mistake);
    });
  }
  // Nothing is wrong here, but in a file that this one uses: said once for each, on the line that uses it.
  const others = new Map(mistakes.map((mistake) => [mistake.file, mistake]).reverse() as [string, Mistake][]);
  return [...others.values()].map((mistake) => {
    const line = Math.max(0, uses(doc).find(({ path }) => basename(path) === basename(mistake.file))?.range.start.line ?? 0);
    const msg = `${mistake.file || "a file that this one uses"}, line ${mistake.line}: ${mistake.msg}`;
    return make(doc.lineAt(line).range, { ...mistake, msg, fix: undefined });
  });
}

/** The paths of `@use "..."` */
function uses(doc: vscode.TextDocument): { path: string; range: vscode.Range }[] {
  return [...doc.getText().matchAll(/^[ \t]*@use[ \t]+"([^"\n]+)"/gm)].map((found) => {
    const end = found.index + found[0].length - 1;
    return { path: found[1], range: new vscode.Range(doc.positionAt(end - found[1].length), doc.positionAt(end)) };
  });
}

function links(doc: vscode.TextDocument): vscode.DocumentLink[] {
  if (doc.uri.scheme !== "file") return [];
  return uses(doc).map(({ path, range }) => new vscode.DocumentLink(range, vscode.Uri.file(resolve(join(dirname(doc.uri.fsPath), path)))));
}

function repairs(doc: vscode.TextDocument, _: vscode.Range, context: vscode.CodeActionContext): vscode.CodeAction[] {
  return context.diagnostics.flatMap((one) => {
    const fix = (one as Shown).fix;
    // The answer says where a mistake begins and not where it ends, so only a name is put in the place of a name.
    if (one.source !== "tanda" || !fix || !/^\w+$/.test(fix) || !/^\w+$/.test(doc.getText(one.range))) return [];
    const action = new vscode.CodeAction(`Write ${fix}`, vscode.CodeActionKind.QuickFix);
    action.edit = new vscode.WorkspaceEdit();
    action.edit.replace(doc.uri, one.range, fix);
    [action.diagnostics, action.isPreferred] = [[one], true];
    return [action];
  });
}
