// Talks to the language server through the host. The server reads only what is sent from here: the open programs.
import type { Text } from "@codemirror/state";
import type { App } from "./app.ts";
import type { Doc } from "./docs.ts";
import { isTanda, isView, type Later, later, nameOf } from "./dom.ts";
import type { Path, Problem } from "./host";

export interface Place {
  line: number;
  character: number;
}
export interface Range {
  start: Place;
  end: Place;
}
export interface Edit {
  range: Range;
  newText: string;
}
export interface Mistake {
  range: Range;
  severity?: number;
  code?: string | number;
  message: string;
  repair?: { title: string; edits: Edit[] };
}
export interface Symbol {
  name: string;
  detail?: string;
  kind: number;
  range: Range;
  selectionRange: Range;
  children?: Symbol[];
}
interface Known {
  doc: Doc;
  version: number;
  /** The text that the server has */
  sent: unknown;
  send: Later;
}

/** A view, or a program with `use`: the language server reads no files, so the engine says what is wrong with these. */
const withFiles = (doc: Doc) => isView(doc.path) || (isTanda(doc.path) && /^[ \t]*use[ \t]+"/m.test(doc.state.doc.toString()));

/** The column of the engine counts letters, from 1, and the editor counts the halves of 😀. The mistake goes to the end of the word there. */
function range(text: Text, line: number, column: number): Range {
  const at = Math.min(Math.max(line, 1), text.lines);
  const written = text.line(at).text;
  const from = [...written].slice(0, column - 1).join("").length;
  const word = /^(?:@?\w+|<\/?\w+|\s*\S)/.exec(written.slice(from))?.[0].length ?? 0;
  return { start: { line: at - 1, character: from }, end: { line: at - 1, character: from + word } };
}

/** What the engine says about a file, as mistakes in its text */
function mistakesOf(text: Text, problems: Problem[]): Mistake[] {
  return problems.map(({ code, message, line, column, fix, file }) => {
    if (file) {
      // In a file that this one uses: on the line that uses it, or the first one.
      const lines = text.toString().split("\n");
      const used = lines.findIndex((one) => /^[ \t]*@?use[ \t]+"/.test(one) && one.includes(nameOf(file)));
      return { range: range(text, used + 1, 1), severity: 1, code, message: `${file}, line ${line}: ${message}` };
    }
    const where = range(text, line ?? 1, column ?? 1);
    const old = text.line(where.start.line + 1).text.slice(where.start.character, where.end.character);
    // The answer says where a mistake begins and not where it ends, so only a name is put in the place of a name.
    const repair = fix && /^\w+$/.test(fix) && /^\w+$/.test(old) ? { title: fix, edits: [{ range: where, newText: fix }] } : undefined;
    return { range: where, severity: 1, code, message, repair };
  });
}

export const address = (path: Path) => `file:///${path.split("/").map(encodeURIComponent).join("/")}`;
const pathOf = (uri: string) => {
  try {
    return uri.replace(/^file:\/\/\//, "").split("/").map(decodeURIComponent).join("/");
  } catch {
    return uri;
  }
};

export class Server {
  state: "off" | "starting" | "on" | "ended" = "off";
  /** What it can do */
  abilities: Record<string, any> = {};
  readonly mistakes = new Map<Path, Mistake[]>();
  readonly symbols = new Map<Path, Symbol[]>();
  /** Somebody has to show the mistakes in the text. */
  found: (doc: Doc) => void = () => {};
  private readonly known = new Map<Path, Known>();
  /** The open programs and views, and when the engine looks at them again */
  private readonly files = new Map<Path, { doc: Doc; turn: number; check: Later }>();
  private readonly waiting = new Map<number, { resolve: (value: any) => void; reject: (error: unknown) => void }>();
  private number = 0;

  constructor(private readonly app: App) {
    app.listen("language.message", ({ message }) => this.take(message));
    app.listen("language.ended", () => {
      this.fall("ended");
      app.layers.notice(app.t.helpEnded, { bad: true, key: "help", actions: [{ text: app.t.helpAgain, run: () => void this.start() }] });
    });
    // A file that another one uses may be another one now.
    app.listen("files.changed", () => this.checkAll());
    app.onEnd(() => {
      for (const { check } of this.files.values()) check.stop();
      return this.stop();
    });
  }

  private fall(state: "off" | "ended") {
    this.state = state;
    for (const { reject } of this.waiting.values()) reject(new Error("the language server has ended"));
    this.waiting.clear();
    this.abilities = {};
    for (const known of this.known.values()) known.send.stop();
    for (const [path, { doc }] of this.known) {
      if (!withFiles(doc)) this.mistakes.delete(path);
      this.symbols.delete(path);
      this.found(doc);
    }
    this.app.draw();
  }

  async start() {
    if (!this.app.can("language.start", "language.send") || !this.app.folder || this.state === "starting" || this.state === "on") return;
    this.state = "starting";
    this.app.draw();
    try {
      await this.app.host.language.start({});
      const { capabilities } = await this.ask("initialize", {
        processId: null,
        rootUri: null,
        capabilities: {
          general: { positionEncodings: ["utf-16"] },
          textDocument: {
            completion: { completionItem: { snippetSupport: true, documentationFormat: ["markdown"] } },
            hover: { contentFormat: ["markdown"] },
            signatureHelp: { signatureInformation: { documentationFormat: ["markdown"], parameterInformation: { labelOffsetSupport: true } } },
            documentSymbol: { hierarchicalDocumentSymbolSupport: true },
            codeAction: { codeActionLiteralSupport: { codeActionKind: { valueSet: ["quickfix"] } } },
            rename: { prepareSupport: true },
            publishDiagnostics: { versionSupport: true, codeDescriptionSupport: true },
          },
        },
      });
      this.abilities = capabilities ?? {};
      this.tell("initialized", {});
      this.state = "on";
      for (const known of this.known.values()) this.begin(known);
      this.app.draw();
    } catch (error) {
      if (this.state === "starting") this.fall("ended");
      this.app.fail(error, this.app.t.helpEnded);
    }
  }
  async stop() {
    const was = this.state;
    this.fall("off");
    if (was !== "off" && !this.app.ended) await this.app.host.language.stop({}).catch(() => {});
  }

  private take(message: any) {
    if (message.method === undefined) {
      const call = this.waiting.get(message.id);
      this.waiting.delete(message.id);
      if (message.error) call?.reject(Object.assign(new Error(message.error.message), { lsp: message.error.code }));
      else call?.resolve(message.result);
    } else if (message.id !== undefined) {
      this.send({ id: message.id, error: { code: -32601, message: "the screen does not know this" } });
    } else if (message.method === "textDocument/publishDiagnostics") {
      const { uri, diagnostics, version } = message.params;
      const path = pathOf(uri);
      const known = this.known.get(path);
      if (!known || (version !== undefined && version !== null && version !== known.version) || known.send.waiting()) return;
      if (withFiles(known.doc) && this.app.can("language.check")) return void this.outline(known);
      this.mistakes.set(path, diagnostics);
      this.found(known.doc);
      this.app.draw();
      if (diagnostics.length && this.abilities.codeActionProvider) void this.repairs(known, diagnostics);
      void this.outline(known);
    }
  }
  private async repairs(known: Known, mistakes: Mistake[]) {
    const { doc, version } = known;
    const lines = doc.state.doc.lines;
    const range = { start: { line: 0, character: 0 }, end: { line: lines - 1, character: doc.state.doc.line(lines).length } };
    const actions = await this.ask("textDocument/codeAction", { textDocument: { uri: address(doc.path) }, range, context: { diagnostics: mistakes, only: ["quickfix"] } }).catch(() => []);
    if (known.version !== version || known.send.waiting() || this.mistakes.get(doc.path) !== mistakes) return;
    const same = (a: Mistake, b: Mistake) => a.message === b.message && JSON.stringify(a.range) === JSON.stringify(b.range);
    for (const action of actions ?? []) {
      const edits = action.edit?.changes?.[address(doc.path)];
      if (!edits) continue;
      for (const mistake of mistakes) if ((action.diagnostics ?? []).some((one: Mistake) => same(one, mistake))) mistake.repair ??= { title: action.title, edits };
    }
    this.found(doc);
    this.app.draw();
  }
  private async outline({ doc }: Known) {
    if (!this.abilities.documentSymbolProvider) return;
    const all = await this.request<Symbol[]>(doc, "documentSymbol", {}).catch(() => null);
    if (!all || !this.known.has(doc.path)) return;
    this.symbols.set(doc.path, all.sort((a, b) => a.range.start.line - b.range.start.line));
    this.app.draw();
  }

  private send(message: object) {
    this.app.host.language.send({ message: { jsonrpc: "2.0", ...message } }).catch(() => {});
  }
  private tell(method: string, params: object) {
    this.send({ method, params });
  }
  private ask(method: string, params: object): Promise<any> {
    const id = ++this.number;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.app.host.language.send({ message: { jsonrpc: "2.0", id, method, params } }).catch((error) => {
        this.waiting.delete(id);
        reject(error);
      });
    });
  }
  /** Immediately sends pending document changes for `text` if the server has an older snapshot. */
  async sync(doc: Doc, text: Text = doc.state.doc): Promise<number> {
    const known = this.known.get(doc.path);
    if (this.state !== "on" || !known) throw new Error("there is no language server");
    known.send.stop();
    if (known.sent !== text) {
      known.version++;
      known.sent = text;
      this.tell("textDocument/didChange", {
        textDocument: { uri: address(doc.path), version: known.version },
        contentChanges: [{ text: text.toString() }],
      });
    }
    return known.version;
  }
  /** About one program, with the text of this moment (or the caller's snapshot). It ends with an error when the text changed in between. */
  async request<Answer>(doc: Doc, what: string, params: object, text?: Text): Promise<Answer> {
    const known = this.known.get(doc.path);
    if (this.state !== "on" || !known) throw new Error("there is no language server");
    const target = text ?? doc.state.doc;
    const version = await this.sync(doc, target);
    const answer = await this.ask(`textDocument/${what}`, { textDocument: { uri: address(doc.path) }, ...params });
    if (known.version !== version || known.sent !== target) throw new Error("the text changed");
    return answer;
  }
  has(doc: Doc | null, ability: string) {
    return Boolean(doc && this.state === "on" && this.known.has(doc.path) && this.abilities[`${ability}Provider`]);
  }

  // ---- The open programs

  private begin(known: Known) {
    known.version++;
    known.sent = known.doc.state.doc;
    this.tell("textDocument/didOpen", { textDocument: { uri: address(known.doc.path), languageId: "tanda", version: known.version, text: known.doc.state.doc.toString() } });
    if (this.abilities.documentSymbolProvider) void this.outline(known);
  }
  /** A file was saved, so those that use it may have other mistakes. */
  checkAll() {
    for (const { check } of this.files.values()) check();
  }
  private async check(path: Path) {
    const one = this.files.get(path);
    if (!one || !this.app.can("language.check")) return;
    const turn = ++one.turn;
    const text = one.doc.state.doc;
    const answer = withFiles(one.doc) ? await this.app.host.language.check({ path, text: text.toString() }).catch(() => null) : null;
    // Of two only the later one counts, and text that changed meanwhile has other lines.
    if (!answer || this.files.get(path) !== one || one.turn !== turn || one.doc.state.doc !== text) return;
    this.mistakes.set(path, mistakesOf(text, answer.problems));
    this.found(one.doc);
    this.app.draw();
  }

  open(doc: Doc) {
    if (isTanda(doc.path) || isView(doc.path)) {
      const check = later(300, () => void this.check(doc.path));
      this.files.set(doc.path, { doc, turn: 0, check });
      if (withFiles(doc)) check();
    }
    if (!isTanda(doc.path)) return;
    const known: Known = {
      doc,
      version: 0,
      sent: null,
      send: later(120, () => {
        if (known.sent === doc.state.doc || this.state !== "on") return;
        known.version++;
        known.sent = doc.state.doc;
        this.tell("textDocument/didChange", { textDocument: { uri: address(doc.path), version: known.version }, contentChanges: [{ text: doc.state.doc.toString() }] });
      }),
    };
    this.known.set(doc.path, known);
    if (this.state === "on") this.begin(known);
  }
  changed(doc: Doc) {
    if (withFiles(doc)) this.files.get(doc.path)?.check();
    // Nobody else takes away what was said about a view.
    else if (isView(doc.path)) this.mistakes.delete(doc.path);
    this.known.get(doc.path)?.send();
  }
  close(path: Path) {
    this.files.get(path)?.check.stop();
    if (this.files.delete(path)) this.mistakes.delete(path);
    const known = this.known.get(path);
    if (!known) return;
    known.send.stop();
    this.known.delete(path);
    this.mistakes.delete(path);
    this.symbols.delete(path);
    if (this.state === "on") this.tell("textDocument/didClose", { textDocument: { uri: address(path) } });
  }
  forget() {
    for (const path of new Set([...this.known.keys(), ...this.files.keys()])) this.close(path);
  }
}
