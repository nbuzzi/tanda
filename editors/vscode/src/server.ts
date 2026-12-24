// The language server `tanda lsp`, and the line that says how it is.
import { homedir } from "node:os";
import * as vscode from "vscode";
import { LanguageClient, State } from "vscode-languageclient/node";
import { explain, look } from "./setup";

const { t } = vscode.l10n;

export interface Listed {
  name: string;
  range: { start: { line: number; character: number }; end: { line: number; character: number } };
}

export class Server implements vscode.Disposable {
  private client: LanguageClient | undefined;
  /** Starting and stopping, one after the other */
  private turn: Promise<unknown> = Promise.resolve();
  private told = false;
  /** A person stopped it, for example to replace the program. Then only a person starts it again. */
  private paused = false;
  /** The first steps were opened. */
  private steps = false;
  private readonly status = vscode.languages.createLanguageStatusItem("tanda.status", { language: "tanda" });
  private readonly changed = new vscode.EventEmitter<void>();
  /** It began or ended to answer. */
  readonly onDidChange = this.changed.event;

  constructor() {
    this.status.name = "Tanda";
    this.show(t("Tanda is starting"), "");
  }

  private show(text: string, detail: string, wrong = false) {
    this.status.text = text;
    this.status.detail = detail;
    this.status.severity = wrong ? vscode.LanguageStatusSeverity.Error : vscode.LanguageStatusSeverity.Information;
    this.status.command = { command: "tanda.restart", title: wrong ? t("Try Again") : t("Restart") };
  }

  private next(work: () => Promise<void>): Promise<void> {
    const mine = this.turn.then(work, work);
    this.turn = mine;
    return mine;
  }

  /** Without a program it says why, but only when a Tanda file is open, and once. `asked`: a person wants to know now. */
  start(asked = false): Promise<void> {
    return this.next(async () => {
      if (asked) this.paused = false;
      if (this.client || this.paused) return;
      const found = await look();
      if (!("file" in found)) {
        this.show(found.untrusted ? t("Tanda waits for your trust") : t("Tanda does not work here"), found.problem, true);
        const open = vscode.workspace.textDocuments.some((d) => d.languageId === "tanda");
        if (asked || (open && !this.told && !found.untrusted)) {
          this.told = true;
          void explain(found);
        }
        return;
      }
      const own = new LanguageClient(
        "tanda",
        "Tanda",
        // It reads no file, so it does not have to be started in the open folder.
        { command: found.file, args: ["lsp"], options: { cwd: homedir() } },
        {
          documentSelector: [{ language: "tanda" }],
          initializationOptions: { lenses: true },
          middleware: {
            provideInlayHints: (doc, range, token, next) => (wants("inlayHints.types", doc) ? next(doc, range, token) : []),
            provideCodeLenses: (doc, token, next) => (wants("codeLens", doc) ? next(doc, token) : []),
          },
        },
      );
      this.client = own;
      try {
        await own.start();
        own.onDidChangeState((e) => {
          if (this.client !== own) return;
          if (e.newState === State.Stopped) this.show(t("The language server stopped"), found.file, true);
          if (e.newState === State.Running) this.show(`Tanda ${found.version}`, found.file);
          this.changed.fire();
        });
        this.show(`Tanda ${found.version}`, found.file);
        if (asked || this.steps) this.tell();
      } catch (e) {
        this.client = undefined;
        const problem = t("{0} is not a working tanda: {1}", found.file, e instanceof Error ? e.message : String(e));
        this.show(t("Tanda does not work here"), problem, true);
        void explain({ problem });
      }
      this.changed.fire();
    });
  }

  stop(asked = false): Promise<void> {
    return this.next(async () => {
      this.paused ||= asked;
      const old = this.client;
      this.client = undefined;
      if (!old) return;
      // One that never started cannot be stopped, and that is no news.
      await old.stop().catch(() => undefined);
      await old.dispose().catch(() => undefined);
      this.show(t("The language server is stopped"), "");
      this.changed.fire();
    });
  }

  /** Marks the step "Install" of the first steps. The editor forgets it when this comes before it has read the steps, so not at every start. */
  tell() {
    this.steps = true;
    if (this.client) void vscode.commands.executeCommand("setContext", "tanda.ready", true);
  }

  /** The settings for hints and buttons changed: the editor asks again. */
  refresh() {
    const doc = vscode.workspace.textDocuments.find((d) => d.languageId === "tanda");
    if (!this.client || !doc) return;
    this.client.getFeature("textDocument/inlayHint").getProvider(doc)?.onDidChangeInlayHints.fire();
    this.client.getFeature("textDocument/codeLens").getProvider(doc)?.onDidChangeCodeLensEmitter.fire();
  }

  /** The tests in a text, or undefined when nobody answers. */
  async tests(text: string): Promise<Listed[] | undefined> {
    if (this.client?.state !== State.Running) return undefined;
    return this.client.sendRequest<Listed[]>("tanda/tests", { text }).catch(() => undefined);
  }

  dispose() {
    this.status.dispose();
    this.changed.dispose();
  }
}

function wants(name: string, doc: vscode.TextDocument): boolean {
  return vscode.workspace.getConfiguration("tanda", doc.uri).get<boolean>(name, true);
}
