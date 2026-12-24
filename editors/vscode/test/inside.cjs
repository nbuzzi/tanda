// Runs inside of VS Code, once in a trusted folder and once in one that is not.
const assert = require("node:assert/strict");
const { existsSync, readFileSync, writeFileSync } = require("node:fs");
const { join } = require("node:path");
const vscode = require("vscode");

async function until(what, f) {
  for (let i = 0; i < 300; i++) {
    const value = await f();
    if (value) return value;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`waited too long for ${what}`);
}

exports.run = async () => {
  const folder = vscode.workspace.workspaceFolders[0].uri.fsPath;
  const path = join(folder, "a.tanda");
  const out = join(folder, "out.txt");
  writeFileSync(path, 'needs write("out.txt")\nlet rows = [1, 2];\nwrite("out.txt", "ñ {rows.len()}");\nrows.len()\ntest "a" { assert 1 + 1 == 2; }\n');
  const uri = vscode.Uri.file(path);
  const doc = await vscode.workspace.openTextDocument(uri);
  assert.equal(doc.languageId, "tanda");
  await vscode.window.showTextDocument(doc);
  const extension = vscode.extensions.getExtension("tandalang.tanda");
  await until("the extension", () => extension.isActive);

  const codes = [];
  vscode.tasks.onDidEndTaskProcess((e) => codes.push(e.exitCode));
  const command = async (name) => {
    const before = codes.length;
    await vscode.commands.executeCommand(`tanda.${name}`, uri.toString());
    await until(name, () => codes.length > before);
    return codes.at(-1);
  };

  if (process.env.TANDA_TRUSTED !== "true") {
    assert.equal(vscode.workspace.isTrusted, false);
    // It shows a message and waits for its buttons, so nobody waits for it here.
    void vscode.commands.executeCommand("tanda.run", uri.toString()).then(undefined, () => undefined);
    await new Promise((r) => setTimeout(r, 4000));
    assert.equal(codes.length, 0);
    assert.ok(!existsSync(out));
    const hovers = await vscode.commands.executeCommand("vscode.executeHoverProvider", uri, new vscode.Position(3, 1));
    assert.equal(hovers.length, 0);
    console.log("untrusted folder: ok");
    return;
  }

  const hover = await until("a hover", async () => {
    const all = await vscode.commands.executeCommand("vscode.executeHoverProvider", uri, new vscode.Position(3, 1));
    return all.length && all[0].contents.map((c) => c.value).join("\n");
  });
  assert.match(hover, /rows: \[Int\]/);
  const list = await vscode.commands.executeCommand("vscode.executeCompletionItemProvider", uri, new vscode.Position(3, 5));
  assert.ok(list.items.some((i) => (i.label.label ?? i.label) === "len"));
  const lenses = await vscode.commands.executeCommand("vscode.executeCodeLensProvider", uri, 10);
  assert.deepEqual(lenses.map((l) => l.command.command).sort(), ["tanda.plan", "tanda.run", "tanda.test"]);

  assert.equal(await command("plan"), 0);
  assert.ok(!existsSync(out), "a plan writes nothing");
  assert.equal(await command("test"), 0);
  assert.equal(await command("run"), 0);
  assert.equal(readFileSync(out, "utf8"), "ñ {rows.len()}");
  assert.equal(await command("undo"), 0);
  assert.ok(!existsSync(out), "undo takes the file away");

  // No permission was given, so no program is started. The text is saved before it runs.
  const edit = new vscode.WorkspaceEdit();
  edit.replace(uri, new vscode.Range(0, 0, 9, 0), 'needs exec("git")\nexec("git", ["--version"]).out');
  await vscode.workspace.applyEdit(edit);
  assert.notEqual(await command("run"), 0);
  assert.equal(doc.isDirty, false);
  await vscode.workspace.getConfiguration("tanda.permissions", uri).update("exec", ["git"], vscode.ConfigurationTarget.Workspace);
  assert.equal(await command("run"), 0);

  const wrong = new vscode.WorkspaceEdit();
  wrong.replace(uri, new vscode.Range(0, 0, 9, 0), "nope");
  await vscode.workspace.applyEdit(wrong);
  const messages = await until("a message", () => vscode.languages.getDiagnostics(uri).filter((d) => d.source === "tanda" && d.message.includes("nope")));
  assert.ok(messages);
  console.log("trusted folder: ok");
};
