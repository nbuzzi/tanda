// Runs inside of VS Code: see editor.mjs for the modes.
const assert = require("node:assert/strict");
const { existsSync, readFileSync, writeFileSync } = require("node:fs");
const { join } = require("node:path");
const vscode = require("vscode");

const mode = process.env.TANDA_MODE;

async function until(what, f) {
  for (let i = 0; i < 300; i++) {
    const value = await f();
    if (value) return value;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`waited too long for ${what}`);
}
const ask = (name, ...args) => vscode.commands.executeCommand(`vscode.${name}`, ...args);

exports.run = async () => {
  try {
    await all();
    console.log(`${mode}, ${vscode.env.appName} ${vscode.version}: ok`);
  } catch (e) {
    // Some versions show only that it failed.
    console.error(e);
    throw e;
  }
};

async function all() {
  const folder = vscode.workspace.workspaceFolders[0].uri.fsPath;
  const path = join(folder, "a program.tanda");
  const out = join(folder, "out.txt");
  writeFileSync(
    path,
    'needs write("out.txt")\nlet rows = [1, 2].map(|n| n * 2);\nwrite("out.txt", "ñ {rows.len()}");\nrows.len()\ntest "a" { assert 1 + 1 == 2; }\ntest "b, two" {\n  print("seen");\n  assert 1 == 2;\n}\n',
  );
  const uri = vscode.Uri.file(path);
  const doc = await vscode.workspace.openTextDocument(uri);
  assert.equal(doc.languageId, "tanda");
  await vscode.window.showTextDocument(doc);
  const extension = vscode.extensions.getExtension("tandalang.tanda");
  await until("the extension", () => extension.isActive);

  const codes = [];
  vscode.tasks.onDidEndTaskProcess((e) => codes.push(e.exitCode));
  const command = async (name, ...more) => {
    const before = codes.length;
    await vscode.commands.executeCommand(`tanda.${name}`, uri.toString(), ...more);
    await until(name, () => codes.length > before);
    return codes.at(-1);
  };
  const hovers = () => ask("executeHoverProvider", uri, new vscode.Position(3, 1));

  if (["untrusted", "missing", "old"].includes(mode)) {
    assert.equal(vscode.workspace.isTrusted, mode !== "untrusted");
    // It shows a message and waits for its buttons, so nobody waits for it here.
    void vscode.commands.executeCommand("tanda.run", uri.toString()).then(undefined, () => undefined);
    await new Promise((r) => setTimeout(r, 4000));
    assert.equal(codes.length, 0);
    assert.ok(!existsSync(out));
    assert.equal((await hovers()).length, 0);
    assert.equal(doc.getText(), readFileSync(path, "utf8"));
    if (mode !== "missing") return;
    // The path is put right, and everything works without a new start.
    const settings = vscode.workspace.getConfiguration("tanda");
    const program = settings.get("path").replace(/nothing$/, process.platform === "win32" ? "tanda.exe" : "tanda");
    await settings.update("path", program, vscode.ConfigurationTarget.Global);
    await until("a hover after the path was set", async () => (await hovers()).length);
    assert.equal(await command("run"), 0);
    return;
  }

  // ---- what the server knows ----
  const hover = await until("a hover", async () => {
    const list = await hovers();
    return list.length && list[0].contents.map((c) => c.value).join("\n");
  });
  assert.match(hover, /rows: \[Int\]/);
  const list = await ask("executeCompletionItemProvider", uri, new vscode.Position(3, 5));
  assert.ok(list.items.some((i) => (i.label.label ?? i.label) === "len"));
  const lenses = () => ask("executeCodeLensProvider", uri, 10);
  assert.deepEqual((await lenses()).map((l) => l.command.command).sort(), ["tanda.plan", "tanda.run", "tanda.test", "tanda.test", "tanda.test"]);
  const window = new vscode.Range(0, 0, 9, 0);
  const hints = async () => (await ask("executeInlayHintProvider", uri, window)).map((h) => (typeof h.label === "string" ? h.label : h.label[0].value));
  assert.deepEqual(await hints(), [": [Int]", ": Int"]);
  const symbols = await ask("executeDocumentSymbolProvider", uri);
  assert.ok(symbols.some((s) => s.name.includes("b, two")), JSON.stringify(symbols));
  const legend = await ask("provideDocumentSemanticTokensLegend", uri);
  assert.ok(legend.tokenTypes.includes("method"));
  const tokens = await ask("provideDocumentSemanticTokens", uri);
  assert.ok(tokens.data.length >= 5 * 6);
  const folds = await ask("executeFoldingRangeProvider", uri);
  assert.ok(folds.some((f) => f.start === 5 && f.end === 7), JSON.stringify(folds));
  const settings = () => vscode.workspace.getConfiguration("tanda", uri);
  await settings().update("inlayHints.types", false, vscode.ConfigurationTarget.Workspace);
  await settings().update("codeLens", false, vscode.ConfigurationTarget.Workspace);
  assert.deepEqual(await hints(), []);
  assert.deepEqual(await lenses(), []);

  // ---- running ----
  assert.equal(await command("plan"), 0);
  assert.ok(!existsSync(out), "a plan writes nothing");
  assert.equal(await command("test"), 1);
  assert.equal(await command("test", "a"), 0);
  assert.equal(await command("test", "b, two"), 1);
  assert.equal(await command("run"), 0);
  assert.equal(readFileSync(out, "utf8"), "ñ {rows.len()}");
  assert.equal(await command("undo"), 0);
  assert.ok(!existsSync(out), "undo takes the file away");

  // ---- tasks ----
  const offered = await vscode.tasks.fetchTasks({ type: "tanda" });
  assert.deepEqual(offered.map((x) => x.definition.command).sort(), ["check", "plan", "run", "test"]);
  const tasks = { version: "2.0.0", tasks: [{ label: "mine", type: "tanda", command: "test", file: "${file}", only: ["a"] }] };
  writeFileSync(join(folder, ".vscode", "tasks.json"), JSON.stringify(tasks));
  const mine = await until("the task of the folder", async () => (await vscode.tasks.fetchTasks()).find((x) => x.name === "mine"));
  const before = codes.length;
  await vscode.window.showTextDocument(doc);
  await vscode.tasks.executeTask(mine);
  await until("the task", () => codes.length > before);
  assert.equal(codes.at(-1), 0);

  // ---- errors of a run are marked in the file ----
  const change = async (text) => {
    const edit = new vscode.WorkspaceEdit();
    edit.replace(uri, new vscode.Range(0, 0, doc.lineCount, 0), text);
    await vscode.workspace.applyEdit(edit);
  };
  const tests = doc.getText().slice(doc.getText().indexOf('test "a"'));
  await change("let xs = [1];\nxs[5]\n");
  const marks = () => vscode.languages.getDiagnostics(uri);
  // An editor sometimes loses the output of a program that ends at once. The terminal shows it, but no mark comes, so it is run again.
  let mark;
  for (let i = 1; !mark && i <= 3; i++) {
    assert.equal(await command("run"), 1);
    for (let j = 0; !mark && j < 50; j++) {
      mark = marks().find((d) => (d.code?.value ?? d.code) === "R002");
      await new Promise((r) => setTimeout(r, 100));
    }
    if (!mark) console.log(`no mark after run ${i}`);
  }
  assert.ok(mark, "the error of a run is marked");
  assert.equal(mark.range.start.line, 1);

  // ---- permissions: none was given, so no program is started. The text is saved before it runs ----
  await change('needs exec("git")\nexec("git", ["--version"]).out');
  assert.notEqual(await command("run"), 0);
  assert.equal(doc.isDirty, false);
  await settings().update("permissions.exec", ["git"], vscode.ConfigurationTarget.Workspace);
  assert.equal(await command("run"), 0);

  // ---- mistakes and formatting ----
  await change("nope");
  const known = await until("a message", () => marks().filter((d) => d.source === "tanda" && d.message.includes("nope")).length && marks());
  assert.ok(known.length);
  await change("let  a=1;\r\nif a==1{\r\na\r\n}");
  const edits = await until("the formatted text", async () => {
    const found = await ask("executeFormatDocumentProvider", uri, { tabSize: 4, insertSpaces: false });
    return found?.length && found;
  });
  const formatted = new vscode.WorkspaceEdit();
  formatted.set(uri, edits);
  await vscode.workspace.applyEdit(formatted);
  assert.equal(doc.getText().replace(/\r\n/g, "\n"), "let a = 1;\nif a == 1 {\n  a\n}\n");

  // ---- the test view ----
  await change(tests);
  await doc.save();
  const view = extension.exports?.control;
  if (view) {
    const file = await until("the tests", () => {
      const item = view.items.get(uri.toString());
      return item?.children.size === 2 && item;
    });
    const ended = [];
    const create = view.createTestRun.bind(view);
    view.createTestRun = (...args) => {
      const run = create(...args);
      const get = (_, how) => {
        if (typeof run[how] !== "function") return run[how];
        return (item, ...more) => {
          if (["passed", "failed", "errored", "skipped"].includes(how)) ended.push([item.label, how, more[0]]);
          return run[how](item, ...more);
        };
      };
      return new Proxy({}, { get });
    };
    // The editor learns about tests only when somebody looks at them.
    await vscode.commands.executeCommand("workbench.view.testing.focus");
    await new Promise((r) => setTimeout(r, 2000));
    await vscode.commands.executeCommand("testing.runAll");
    await until("the end of the tests", () => ended.length === 2);
    assert.deepEqual(ended.map((e) => e.slice(0, 2)), [["a", "passed"], ["b, two", "failed"]]);
    assert.match(ended[1][2].message, /^R005 .*left is 1, right is 2/);
    assert.equal(ended[1][2].location.range.start.line, file.children.get("0 b, two").range.start.line + 2);
    ended.length = 0;
    await change("nope;\n" + tests);
    await vscode.commands.executeCommand("testing.runAll");
    await until("the end of the refused tests", () => ended.length === 2);
    assert.deepEqual(ended.map((e) => e[1]), ["errored", "errored"]);
  }

  // ---- the first program, and the server ----
  await vscode.commands.executeCommand("tanda.example");
  const example = vscode.window.activeTextEditor.document;
  assert.ok(example.uri.path.endsWith("/first.tanda"));
  await until("a clean first program", async () => (await ask("executeCodeLensProvider", example.uri, 10)).length === 0);
  assert.equal(vscode.languages.getDiagnostics(example.uri).length, 0);
  await vscode.commands.executeCommand("tanda.stop");
  assert.equal((await ask("executeHoverProvider", example.uri, new vscode.Position(4, 8))).length, 0);
  await vscode.commands.executeCommand("tanda.restart");
  await until("a hover after the restart", async () => (await ask("executeHoverProvider", example.uri, new vscode.Position(4, 8))).length);
}
