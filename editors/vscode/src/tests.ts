// The tests of all programs in the test view of the editor. Which tests a text has is known by the server; `tanda test` runs them.
import { spawn } from "node:child_process";
import * as vscode from "vscode";
import { answer, type Problem } from "./program";
import { permissions, project, saved } from "./run";
import type { Server } from "./server";
import { program } from "./setup";

const { t } = vscode.l10n;
const NOT = "**/{node_modules,target,dist,.git,.tanda}/**";
const MOST_FILES = 5000;

export type Tests = vscode.Disposable & { control: vscode.TestController };

export function tests(server: Server): Tests {
  const control = vscode.tests.createTestController("tanda", "Tanda");
  const waiting = new Map<string, ReturnType<typeof setTimeout>>();
  // A later question about the same file wins over an earlier answer.
  const asked = new Map<string, number>();

  async function read(uri: vscode.Uri): Promise<string | undefined> {
    const open = vscode.workspace.textDocuments.find((d) => d.uri.toString() === uri.toString());
    if (open) return open.getText();
    try {
      return new TextDecoder().decode(await vscode.workspace.fs.readFile(uri));
    } catch {
      return undefined;
    }
  }

  async function update(uri: vscode.Uri) {
    const id = uri.toString();
    const number = (asked.get(id) ?? 0) + 1;
    asked.set(id, number);
    const text = await read(uri);
    // Most programs have none, and nobody has to be asked about them.
    const list = text === undefined || !/\btest\b/.test(text) ? [] : await server.tests(text);
    if (!list || asked.get(id) !== number) return;
    if (!list.length) return control.items.delete(id);
    const file = control.items.get(id) ?? control.createTestItem(id, vscode.workspace.asRelativePath(uri), uri);
    const times = new Map<string, number>();
    file.children.replace(
      list.map(({ name, range }) => {
        // Two tests may have the same name.
        const time = times.get(name) ?? 0;
        times.set(name, time + 1);
        const item = control.createTestItem(`${time} ${name}`, name, uri);
        item.range = new vscode.Range(range.start.line, range.start.character, range.end.line, range.end.character);
        return item;
      }),
    );
    if (!control.items.get(id)) control.items.add(file);
  }

  async function all() {
    const files = await vscode.workspace.findFiles("**/*.tanda", NOT, MOST_FILES);
    const open = vscode.workspace.textDocuments.filter((d) => wanted(d)).map((d) => d.uri);
    const uris = new Map([...files, ...open].map((uri) => [uri.toString(), uri]));
    control.items.forEach((item) => uris.has(item.id) || control.items.delete(item.id));
    for (const uri of uris.values()) await update(uri);
  }

  const wanted = (doc: vscode.TextDocument) => doc.languageId === "tanda" && doc.uri.scheme === "file";

  function soon(uri: vscode.Uri) {
    const id = uri.toString();
    clearTimeout(waiting.get(id));
    waiting.set(
      id,
      setTimeout(() => {
        waiting.delete(id);
        void update(uri);
      }, 300),
    );
  }

  async function run(request: vscode.TestRunRequest, token: vscode.CancellationToken) {
    const command = await program();
    if (!command) return;
    const files = new Map<string, { file: vscode.TestItem; some?: string[] }>();
    const left = new Set(request.exclude?.map(key));
    const start: vscode.TestItem[] = [];
    control.items.forEach((item) => start.push(item));
    for (const item of request.include ?? start) {
      if (left.has(key(item))) continue;
      const file = item.parent ?? item;
      const entry = files.get(file.id) ?? { file, some: item.parent ? [] : undefined };
      if (!item.parent) entry.some = undefined;
      else entry.some?.push(item.id);
      files.set(file.id, entry);
    }
    const job = control.createTestRun(request);
    try {
      for (const { file, some } of files.values()) {
        if (token.isCancellationRequested) break;
        if (!file.uri || !(await saved(file.uri))) continue;
        await update(file.uri);
        const items: vscode.TestItem[] = [];
        file.children.forEach((item) => {
          if ((!some || some.includes(item.id)) && !left.has(key(item))) items.push(item);
        });
        if (items.length) await one(job, command, file.uri, items, items.length === file.children.size, token);
      }
    } finally {
      job.end();
    }
  }

  const watcher = vscode.workspace.createFileSystemWatcher("**/*.tanda");
  const ignored = /[\\/](node_modules|target|dist|\.git|\.tanda)[\\/]/;
  const outside = (uri: vscode.Uri) => ignored.test(vscode.workspace.asRelativePath(uri, false).replace(/^/, "/"));
  control.createRunProfile(t("Run"), vscode.TestRunProfileKind.Run, run, true);
  control.refreshHandler = all;
  void all();
  const parts = vscode.Disposable.from(
    control,
    watcher,
    server.onDidChange(() => void all()),
    watcher.onDidCreate((uri) => outside(uri) || soon(uri)),
    watcher.onDidChange((uri) => outside(uri) || soon(uri)),
    watcher.onDidDelete((uri) => control.items.delete(uri.toString())),
    vscode.workspace.onDidOpenTextDocument((doc) => wanted(doc) && soon(doc.uri)),
    vscode.workspace.onDidChangeTextDocument((e) => wanted(e.document) && soon(e.document.uri)),
    new vscode.Disposable(() => waiting.forEach((timer) => clearTimeout(timer))),
  );
  return Object.assign(parts, { control });
}

const key = (item: vscode.TestItem) => `${item.parent?.id ?? ""} ${item.id}`;

/** Runs these tests of one file, and says how each one ended. */
async function one(job: vscode.TestRun, command: string, uri: vscode.Uri, items: vscode.TestItem[], whole: boolean, token: vscode.CancellationToken) {
  items.forEach((item) => job.started(item));
  const wrong = (text: string) => items.forEach((item) => job.errored(item, new vscode.TestMessage(text)));
  const line = (text: string) => job.appendOutput(text.replace(/\r?\n/g, "\r\n") + "\r\n");
  let args: string[];
  try {
    const root = project(uri);
    const names = whole ? [] : [...new Set(items.map((item) => item.label))].map((name) => `--only=${name}`);
    args = ["--json", ...permissions(root), `--root=${root.fsPath}`, "test", ...names, uri.fsPath];
  } catch (e) {
    return wrong(e instanceof Error ? e.message : String(e));
  }
  line([command, ...args].map((a) => (/\s/.test(a) ? `"${a}"` : a)).join(" "));
  const { out, error } = await output(command, args, project(uri).fsPath, token);
  if (token.isCancellationRequested) return items.forEach((item) => job.skipped(item));
  const got = answer(out);
  const place = (p: Problem) => (p.line ? new vscode.Location(uri, new vscode.Position(p.line - 1, Math.max(0, (p.column ?? 1) - 1))) : undefined);
  const message = (p: Problem) => {
    const m = new vscode.TestMessage(`${p.code} ${p.msg}`);
    m.location = place(p);
    return m;
  };
  if (!got) {
    line(error || out);
    return wrong((error || out).trim() || t("tanda ended without an answer."));
  }
  if (!got.tests) {
    // The program was refused, so no test ran.
    const all = (got.errors ?? []).map(message);
    got.errors?.forEach((p) => line(`${p.code} ${p.line ?? ""}:${p.column ?? ""} ${p.msg}`));
    return items.forEach((item) => job.errored(item, all));
  }
  const times = new Map<string, number>();
  for (const test of got.tests) {
    const time = times.get(test.name) ?? 0;
    times.set(test.name, time + 1);
    const item = items.find((i) => i.id === `${time} ${test.name}`);
    if (!item) continue;
    test.printed?.forEach((text) => job.appendOutput(text.replace(/\r?\n/g, "\r\n") + "\r\n", undefined, item));
    if (test.ok) job.passed(item);
    else job.failed(item, test.error ? message(test.error) : new vscode.TestMessage(""));
    line(`${test.ok ? "ok    " : "FAILED"} ${test.name}${test.error ? `: ${test.error.code} ${test.error.msg}` : ""}`);
  }
}

function output(command: string, args: string[], cwd: string, token: vscode.CancellationToken): Promise<{ out: string; error: string }> {
  return new Promise((done) => {
    const [out, error]: [Buffer[], Buffer[]] = [[], []];
    const child = spawn(command, args, { cwd, windowsHide: true, stdio: ["ignore", "pipe", "pipe"] });
    const stop = token.onCancellationRequested(() => child.kill());
    const end = (more = "") => {
      stop.dispose();
      done({ out: Buffer.concat(out).toString("utf8"), error: Buffer.concat(error).toString("utf8") + more });
    };
    child.stdout.on("data", (b: Buffer) => out.push(b));
    child.stderr.on("data", (b: Buffer) => error.push(b));
    child.on("error", (e) => end(e.message));
    child.on("close", () => end());
  });
}
