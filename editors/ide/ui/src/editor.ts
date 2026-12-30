// The editor of a file: CodeMirror 6, with everything that the language server knows about a Tanda program.
import { autocompletion, closeBrackets, closeBracketsKeymap, type Completion, type CompletionSource, completionKeymap, snippet } from "@codemirror/autocomplete";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap, indentOnInput, indentUnit, syntaxHighlighting } from "@codemirror/language";
import { type Diagnostic, forEachDiagnostic, lintGutter, nextDiagnostic, previousDiagnostic, setDiagnostics } from "@codemirror/lint";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import { Compartment, EditorState, type Extension, Prec, type Range as Mark, RangeSet, StateEffect, StateField, type Text } from "@codemirror/state";
import {
  Decoration,
  drawSelection,
  dropCursor,
  EditorView,
  gutter,
  GutterMarker,
  highlightActiveLine,
  highlightActiveLineGutter,
  highlightSpecialChars,
  hoverTooltip,
  keymap,
  lineNumbers,
  rectangularSelection,
  showTooltip,
  type Tooltip,
  tooltips,
  type ViewUpdate,
  ViewPlugin,
  WidgetType,
} from "@codemirror/view";
import type { App } from "./app.ts";
import type { Doc } from "./docs.ts";
import { h, icon, isTanda, later } from "./dom.ts";
import type { Tested } from "./host";
import { fits } from "./layers.ts";
import { ghostExtension } from "./ghost.ts";
import { folds, inks, languageOf } from "./languages.ts";
import { painted, rich } from "./rich.ts";
import type { Edit, Mistake, Place, Range } from "./server.ts";

const names = new Compartment();
const kind = new Compartment();

// ---- Places: the server counts lines and characters from 0, the editor counts characters of the whole text.

const offset = (doc: Text, { line, character }: Place) => {
  if (line >= doc.lines) return doc.length;
  const at = doc.line(line + 1);
  return Math.min(at.from + character, at.to);
};
const place = (doc: Text, at: number): Place => {
  const line = doc.lineAt(at);
  return { line: line.number - 1, character: at - line.from };
};
const changes = (doc: Text, edits: Edit[]) => edits.map(({ range, newText }) => ({ from: offset(doc, range.start), to: offset(doc, range.end), insert: newText }));

// ---- Results of tests, beside each test

const setTests = StateEffect.define<Tested[] | null>();
class Result extends WidgetType {
  constructor(
    readonly test: Tested,
    readonly old: boolean,
    readonly app: App,
  ) {
    super();
  }
  eq(other: Result) {
    return other.test === this.test && other.old === this.old && other.app.language === this.app.language;
  }
  toDOM() {
    const { t } = this.app;
    const { ok, problem } = this.test;
    return h(
      "span",
      { class: `tested ${ok ? "good" : "bad"} ${this.old ? "old" : ""}` },
      icon(ok ? "test" : "fail"),
      ok ? t.testOk : `${t.testBad}${problem ? `: ${problem.message}` : ""}`,
      this.old ? ` (${t.testOld})` : "",
    );
  }
}
const testField = (app: App) =>
  StateField.define<{ tests: { at: number; test: Tested }[]; old: boolean }>({
    create: () => ({ tests: [], old: false }),
    update(value, { changes, docChanged, effects, state }) {
      if (docChanged && value.tests.length) value = { old: true, tests: value.tests.map(({ at, test }) => ({ at: changes.mapPos(at), test })) };
      for (const effect of effects) {
        if (!effect.is(setTests)) continue;
        const tests = (effect.value ?? []).filter(({ line }) => line >= 1 && line <= state.doc.lines);
        value = { old: false, tests: tests.map((test) => ({ at: state.doc.line(test.line).from, test })) };
      }
      return value;
    },
    provide: (field) =>
      EditorView.decorations.compute([field], (state) => {
        const { tests, old } = state.field(field);
        const marks: Mark<Decoration>[] = tests.map(({ at, test }) => Decoration.widget({ widget: new Result(test, old, app), side: 1 }).range(state.doc.lineAt(at).to));
        return RangeSet.of(marks, true);
      }),
  });
export function showTests(app: App, doc: Doc, tests: Tested[] | null) {
  app.docs.change(doc, { effects: setTests.of(tests) });
}

// ---- Breakpoints and paused debug line

const setBpEffect = StateEffect.define<number[]>();
const setDebugLineEffect = StateEffect.define<number | null>();

class BpMarker extends GutterMarker {
  toDOM() {
    return h("span", { class: "bp-dot", "aria-hidden": "true" });
  }
}
const bpMarker = new BpMarker();

const bpField = (initial: number[]) =>
  StateField.define<RangeSet<GutterMarker>>({
    create(state) {
      const marks = initial
        .filter((line) => line >= 1 && line <= state.doc.lines)
        .map((line) => bpMarker.range(state.doc.line(line).from));
      return RangeSet.of(marks, true);
    },
    update(set, tr) {
      set = set.map(tr.changes);
      for (const effect of tr.effects) {
        if (!effect.is(setBpEffect)) continue;
        const marks = effect.value
          .filter((line) => line >= 1 && line <= tr.state.doc.lines)
          .map((line) => bpMarker.range(tr.state.doc.line(line).from));
        set = RangeSet.of(marks, true);
      }
      return set;
    },
  });

const debugLineField = StateField.define<number | null>({
  create: () => null,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setDebugLineEffect)) return effect.value;
    return value;
  },
  provide: (field) =>
    EditorView.decorations.compute([field], (state) => {
      const line = state.field(field);
      if (line === null || line < 1 || line > state.doc.lines) return Decoration.none;
      return Decoration.set([Decoration.line({ class: "debug-line" }).range(state.doc.line(line).from)]);
    }),
});

export function setBreakpoints(app: App, doc: Doc, lines: number[]) {
  app.docs.change(doc, { effects: setBpEffect.of(lines) });
}
export function setDebugLine(app: App, doc: Doc, line: number | null) {
  app.docs.change(doc, { effects: setDebugLineEffect.of(line) });
}

// ---- Help: one tooltip that was asked for, and the arguments of a call

type Help = { at: number; make: () => HTMLElement } | null;
const helpField = (effect: ReturnType<typeof StateEffect.define<Help>>, keep: boolean) =>
  StateField.define<Tooltip | null>({
    create: () => null,
    update(value, { docChanged, selection, effects, changes }) {
      if (value && (docChanged || selection)) value = keep ? { ...value, pos: changes.mapPos(value.pos) } : null;
      for (const one of effects) {
        if (!one.is(effect)) continue;
        const { value: help } = one;
        value = help && { pos: help.at, above: true, arrow: false, create: () => ({ dom: help.make() }) };
      }
      return value;
    },
    provide: (field) => showTooltip.from(field),
  });
const setHelp = StateEffect.define<Help>();
const setSignature = StateEffect.define<Help>();
const help = helpField(setHelp, false);
const signature = helpField(setSignature, true);

const words = (contents: any): string => (typeof contents === "string" ? contents : Array.isArray(contents) ? contents.map(words).join("\n\n") : (contents?.value ?? ""));

async function hoverAt(app: App, doc: Doc, at: number, text: Text = doc.state.doc) {
  if (!app.server.has(doc, "hover")) return null;
  const answer = await app.server.request<any>(doc, "hover", { position: place(text, at) }, text).catch(() => null);
  const say = answer && words(answer.contents);
  if (!say) return null;
  const [from, to] = answer.range ? [offset(text, answer.range.start), offset(text, answer.range.end)] : [at, at];
  return { from, to, say };
}

const signatures = (app: App, doc: Doc) => async (view: EditorView) => {
  const { doc: text, selection } = view.state;
  const at = selection.main.head;
  const answer = await app.server.request<any>(doc, "signatureHelp", { position: place(text, at) }, text).catch(() => undefined);
  if (answer === undefined || view.state.doc !== text) return;
  const one = answer?.signatures?.[answer.activeSignature ?? 0];
  if (!one && !view.state.field(signature, false)) return;
  const own = one?.parameters?.[one.activeParameter ?? answer.activeParameter ?? 0]?.label;
  const marks: [number, number][] = Array.isArray(own) ? [[own[0], own[1]]] : [];
  const make = () => h("div", { class: "help" }, h("code", {}, ...painted(one.label, [], marks, "argument")), one.documentation ? rich(words(one.documentation)) : null);
  view.dispatch({ effects: setSignature.of(one ? { at, make } : null) });
};

// ---- Completion

const completionKindLabel: Record<number, string> = {
  1: "txt",
  2: "method",
  3: "fn",
  4: "ctor",
  5: "field",
  6: "var",
  7: "type",
  8: "iface",
  9: "mod",
  10: "prop",
  11: "unit",
  12: "val",
  13: "enum",
  14: "kw",
  15: "snip",
  20: "member",
  21: "const",
  22: "struct",
  25: "tparam",
};

/** From the form of the server to the one of the editor: `f($1)$0` */
const template = (text: string) =>
  text.replace(/\\(.)|\$\{(\d+)(?::([^}]*))?\}|\$(\d+)|[{}]/g, (all, escaped, a, label, b) =>
    escaped !== undefined ? (/[{}]/.test(escaped) ? `\\${escaped}` : escaped) : a !== undefined ? `\${${a}${label ? `:${label}` : ""}}` : b !== undefined ? `\${${b}}` : `\\${all}`,
  );
const complete =
  (app: App, doc: Doc): CompletionSource =>
  async (context) => {
    const line = context.state.doc.lineAt(context.pos);
    const lineBefore = context.state.sliceDoc(line.from, context.pos);
    const word = context.matchBefore(/\w*/);
    const from = word ? word.from : context.pos;
    const before1 = context.state.sliceDoc(Math.max(0, from - 1), from);
    const before2 = context.state.sliceDoc(Math.max(0, from - 2), from);
    const dot = before1 === "." && before2 !== "..";
    const colon = before2 === "::";
    const afterNeeds = /\bneeds\s+\w*$/.test(lineBefore);
    const inStruct = /\b[A-Z]\w*\s*\{[^}]*$/.test(lineBefore) && /[{,]\s*\w*$/.test(lineBefore);
    const hasWord = from < context.pos;
    const at = before1 === "@";
    // `@guard("`: the name of a function stands here.
    const hook = /@(guard|middleware|interceptor|filter|limit)\(\s*"$/.test(context.state.sliceDoc(line.from, from));
    const sign = colon ? ":" : dot ? "." : at ? "@" : hook ? '"' : undefined;
    if (!context.explicit && !hasWord && !dot && !colon && !at && !hook && !afterNeeds && !inStruct) return null;
    if (!app.server.has(doc, "completion")) return null;
    const snapshot = context.state.doc;
    const position = place(snapshot, context.pos);
    const answer = await app.server
      .request<any>(
        doc,
        "completion",
        { position, context: sign ? { triggerKind: 2, triggerCharacter: sign } : { triggerKind: 1 } },
        snapshot,
      )
      .catch(() => null);
    if (context.aborted) return null;
    const items: any[] = (Array.isArray(answer) ? answer : (answer?.items ?? [])).slice();
    if (!items.length) return null;
    items.sort((a, b) => ((a.sortText ?? a.label) < (b.sortText ?? b.label) ? -1 : 1));
    const options = items.map((item, i): Completion => {
      const text: string = item.textEdit?.newText ?? item.insertText ?? item.label;
      const kind = completionKindLabel[item.kind] ?? "";
      return {
        label: item.label,
        type: kind || undefined,
        detail: item.detail?.startsWith(item.label) ? item.detail.slice(item.label.length) : item.detail,
        boost: Math.max(-99, 99 - i),
        info: item.documentation ? () => rich(words(item.documentation)) : undefined,
        apply: item.insertTextFormat === 2 && /[$\\]/.test(text) ? snippet(template(text)) : text,
      };
    });
    return { from, options, validFor: /^\w*$/ };
  };

// ---- What is under the cursor, everywhere

const setUses = StateEffect.define<Range[]>();
const uses = StateField.define({
  create: () => Decoration.none,
  update(marks, { changes, effects, state }) {
    marks = marks.map(changes);
    for (const effect of effects) {
      if (!effect.is(setUses)) continue;
      const all = effect.value.map(({ start, end }) => ({ from: offset(state.doc, start), to: offset(state.doc, end) })).filter(({ from, to }) => to > from);
      marks = Decoration.set(all.map(({ from, to }) => Decoration.mark({ class: "use" }).range(from, to)), true);
    }
    return marks;
  },
  provide: (field) => EditorView.decorations.from(field),
});

const watch = (app: App, doc: Doc) => {
  const ask = signatures(app, doc);
  return ViewPlugin.define((view) => {
    const look = later(180, async () => {
      if (!app.server.has(doc, "documentHighlight")) return;
      const { doc: text, selection } = view.state;
      const found = await app.server.request<any[]>(doc, "documentHighlight", { position: place(text, selection.main.head) }, text).catch(() => null);
      if (found && view.state.doc === text && app.docs.doc === doc) view.dispatch({ effects: setUses.of(found.length > 1 ? found.map(({ range }) => range) : []) });
    });
    return {
      update(update: ViewUpdate) {
        if (update.docChanged || update.selectionSet) look();
        const open = update.state.field(signature, false);
        const typed = update.transactions.some((tr) => tr.docChanged && tr.isUserEvent("input"));
        const { head } = update.state.selection.main;
        if ((typed && /[(,]/.test(update.state.sliceDoc(head - 1, head))) || (open && (update.docChanged || update.selectionSet))) {
          if (app.server.has(doc, "signatureHelp")) queueMicrotask(() => app.docs.doc === doc && void ask(view));
        }
      },
      destroy: () => look.stop(),
    };
  });
};

// ---- The state of a file

const label = (app: App, doc: Doc): Extension => [
  EditorState.phrases.of(app.t.phrases),
  EditorView.contentAttributes.of({ tabindex: "0", "aria-label": app.t.editorName(doc.path), "aria-describedby": "editor-keys" }),
];
const own = (app: App, doc: Doc): Extension => {
  const language = languageOf(doc.path);
  const reads = !language || language.name === "Markdown";
  return [
    language?.support ?? [],
    reads ? EditorView.lineWrapping : [],
    isTanda(doc.path)
      ? [
          bpField(app.debug.linesOf(doc.path)),
          debugLineField,
          gutter({
            class: "cm-bp-gutter",
            markers: (view) => {
              const field = bpField(app.debug.linesOf(doc.path));
              // Look up the installed bpField via state.facet/iteration isn't direct, so build directly from app.debug.
              void field;
              const marks = app.debug
                .linesOf(doc.path)
                .filter((line) => line >= 1 && line <= view.state.doc.lines)
                .map((line) => bpMarker.range(view.state.doc.line(line).from));
              return RangeSet.of(marks, true);
            },
            domEventHandlers: {
              mousedown(view, line) {
                const lineNum = view.state.doc.lineAt(line.from).number;
                app.debug.toggleBreakpoint(doc.path, lineNum);
                return true;
              },
            },
          }),
          autocompletion({
            override: [complete(app, doc)],
            icons: false,
            tooltipClass: () => "completion",
            addToOptions: [
              {
                render: (completion) => {
                  if (!completion.type) return null;
                  return h("span", { class: `cm-completionKind cm-kind-${completion.type}`, "aria-hidden": "true" }, completion.type);
                },
                position: 20,
              },
            ],
          }),
          lintGutter(),
          testField(app),
          help,
          signature,
          uses,
          watch(app, doc),
          hoverTooltip(async (_, at) => {
            const found = await hoverAt(app, doc, at);
            return found && { pos: found.from, end: found.to, above: true, create: () => ({ dom: h("div", { class: "help" }, rich(found.say)) }) };
          }),
          EditorView.domEventHandlers({
            blur: (_, view) => {
              if (view.state.field(signature, false)) setTimeout(() => view.hasFocus || view.dispatch({ effects: setSignature.of(null) }));
            },
            mousedown(event, view) {
              if (event.button !== 0 || !(event.ctrlKey || event.metaKey) || event.altKey) return false;
              const at = view.posAtCoords({ x: event.clientX, y: event.clientY });
              if (at === null) return false;
              event.preventDefault();
              view.dispatch({ selection: { anchor: at } });
              void definition(app, doc);
              return true;
            },
          }),
        ]
      : autocompletion({ icons: false }),
  ];
};
export const relabel = (app: App, doc: Doc) => [names.reconfigure(label(app, doc)), kind.reconfigure(own(app, doc))];
/** Only the words. The rest of the state stays, such as open results of tests. */
export const rename = (app: App, doc: Doc) => names.reconfigure(label(app, doc));

/** How a file is indented, from its first lines that are */
function indent(text: Text) {
  for (let n = 1; n <= Math.min(text.lines, 200); n++) {
    const found = /^(\t| {2,8})(?=\S)/.exec(text.line(n).text);
    if (found && !/^\s*\*/.test(text.line(n).text)) return found[1];
  }
  return "  ";
}

export function makeState(app: App, doc: Doc, text: Text) {
  const unit = indent(text);
  return EditorState.create({
    doc: text,
    extensions: [
      // A `\r` in the middle of a file with two kinds of lines stays what it is.
      EditorState.lineSeparator.of("\n"),
      EditorState.readOnly.of(!doc.writable),
      EditorState.tabSize.of(unit === "\t" ? 4 : unit.length),
      indentUnit.of(unit),
      lineNumbers(),
      highlightActiveLineGutter(),
      highlightSpecialChars(),
      history(),
      foldGutter({ markerDOM: (open) => h("span", { class: "fold", title: app.t.phrases[open ? "Fold line" : "Unfold line"] ?? (open ? "Fold line" : "Unfold line") }, icon(open ? "down" : "right")) }),
      folds,
      drawSelection(),
      dropCursor(),
      EditorState.allowMultipleSelections.of(true),
      indentOnInput(),
      syntaxHighlighting(inks),
      bracketMatching(),
      closeBrackets(),
      rectangularSelection(),
      highlightActiveLine(),
      highlightSelectionMatches(),
      search({ top: true }),
      tooltips({ position: "absolute", parent: app.layers.element, tooltipSpace: () => app.frame.getBoundingClientRect() }),
      names.of(label(app, doc)),
      kind.of(own(app, doc)),
      ghostExtension(app, doc),
      Prec.high(keymap.of([{ key: "Escape", run: (view) => view.state.field(help, false) || view.state.field(signature, false) ? (view.dispatch({ effects: [setHelp.of(null), setSignature.of(null)] }), true) : false }])),
      keymap.of([...closeBracketsKeymap, ...searchKeymap, ...historyKeymap, ...foldKeymap, ...completionKeymap, ...defaultKeymap, indentWithTab]),
      Prec.highest(
        EditorView.updateListener.of((update) => {
          // A view that is hidden still tells that it lost the focus, with a text that may be old.
          if (app.docs.doc === doc) app.docs.took(doc, update.state);
          if (update.selectionSet || update.focusChanged) app.draw();
        }),
      ),
    ],
  });
}

// ---- Mistakes and repairs

/** Without words of a language: what goes and what comes */
export function repairText(doc: Doc, { edits }: NonNullable<Mistake["repair"]>) {
  const cut = (text: string) => (text.length > 48 ? `${text.slice(0, 45)}…` : text).replace(/\s+/g, " ").trim();
  return edits
    .map(({ range, newText }) => [cut(doc.state.doc.sliceString(offset(doc.state.doc, range.start), offset(doc.state.doc, range.end))), cut(newText)])
    .map(([old, now]) => (old && now ? `${old} → ${now}` : now ? `+ ${now}` : `− ${old}`))
    .join(", ");
}
export function repair(app: App, doc: Doc, mistake: Mistake) {
  // The mistake may be of an older text. Then a new one is on its way.
  if (!mistake.repair || !app.server.mistakes.get(doc.path)?.includes(mistake)) return;
  app.docs.change(doc, { changes: changes(doc.state.doc, mistake.repair.edits), userEvent: "input.repair" });
}
export function showMistakes(app: App, doc: Doc) {
  const text = doc.state.doc;
  const all = (app.server.mistakes.get(doc.path) ?? []).map((mistake): Diagnostic => {
    const [from, to] = [offset(text, mistake.range.start), offset(text, mistake.range.end)];
    return {
      from,
      to: Math.max(from, to),
      severity: mistake.severity === 2 ? "warning" : (mistake.severity ?? 1) > 2 ? "info" : "error",
      message: mistake.message,
      renderMessage: () => h("span", {}, h("b", { class: "code" }, String(mistake.code ?? "")), " ", mistake.message),
      actions: mistake.repair ? [{ name: `${app.t.repair}: ${repairText(doc, mistake.repair)}`, apply: () => repair(app, doc, mistake) }] : [],
    };
  });
  app.docs.change(doc, setDiagnostics(doc.state, all));
}

// ---- What the commands do

const cursor = (doc: Doc) => doc.state.selection.main.head;

export async function explain(app: App, doc: Doc) {
  const { view } = app.docs;
  const at = cursor(doc);
  const all: HTMLElement[] = [];
  forEachDiagnostic(view.state, ({ message }, from, to) => from <= at && at <= to && all.push(h("p", { class: "wrong" }, message)));
  const found = await hoverAt(app, doc, at);
  if (app.docs.doc !== doc || (!found && !all.length)) return app.layers.say(app.t.nothingFound);
  const make = () => h("div", { class: "help" }, ...all, found ? rich(found.say) : null);
  view.dispatch({ effects: setHelp.of({ at: found?.from ?? at, make }) });
  app.layers.say(make().textContent ?? "");
}
export async function definition(app: App, doc: Doc) {
  const found = await app.server.request<any>(doc, "definition", { position: place(doc.state.doc, cursor(doc)) }).catch(() => null);
  const one = Array.isArray(found) ? found[0] : found;
  const range: Range | undefined = one?.range ?? one?.targetSelectionRange;
  if (!range) return void app.layers.notice(app.t.noDefinition, { key: "definition" });
  app.docs.go(range.start.line + 1, range.start.character + 1, range.end.character + 1);
  app.docs.focus();
}
export async function references(app: App, doc: Doc) {
  const text = doc.state.doc;
  const at = cursor(doc);
  const found = await app.server.request<any[]>(doc, "references", { position: place(text, at), context: { includeDeclaration: true } }).catch(() => null);
  if (!found?.length) return void app.layers.notice(app.t.nothingFound, { key: "references" });
  const { from, to } = doc.state.wordAt(at) ?? { from: at, to: at };
  app.layers.find({
    label: app.t.usesOf(text.sliceString(from, to)),
    rows: (typed) => ({
      rows: found.flatMap(({ range }) => {
        const line = text.line(range.start.line + 1);
        const fit = fits(typed, line.text.trim());
        const go = () => app.docs.go(line.number, range.start.character + 1, range.end.character + 1);
        return fit ? [{ text: line.text.trim(), marks: fit.marks, note: app.t.goToLine(line.number), run: go }] : [];
      }),
    }),
  });
}
export async function renameName(app: App, doc: Doc) {
  const { t } = app;
  const position = place(doc.state.doc, cursor(doc));
  const cannot = () => app.layers.notice(t.cannotRename, { key: "rename" });
  const word = doc.state.wordAt(cursor(doc));
  if (!word) return void cannot();
  const old = doc.state.sliceDoc(word.from, word.to);
  // The question comes at once, or the next keys would go into the program. It closes when the server says no.
  const no = new AbortController();
  app.server.request<any>(doc, "prepareRename", { position }).then((ready) => ready || no.abort(), () => no.abort());
  const input = h("input", { type: "text", value: old, spellcheck: "false", autocomplete: "off", class: "code" });
  const name = await app.layers.ask<string | null>({
    title: t.renameSymbol,
    body: [h("label", {}, t.newName, input)],
    choices: [
      { text: t.rename, value: "", look: "main" },
      { text: t.cancel, value: null },
    ],
    no: null,
    read: () => input.value.trim() || null,
    signal: no.signal,
  });
  if (no.signal.aborted) return void cannot();
  if (!name || name === old) return;
  try {
    const answer = await app.server.request<any>(doc, "rename", { position, newName: name });
    const edits: Edit[] = Object.values(answer?.changes ?? {}).flat() as Edit[];
    app.docs.change(doc, { changes: changes(doc.state.doc, edits), userEvent: "input.rename" });
    app.layers.notice(t.renamed(edits.length), { key: "rename" });
  } catch (error) {
    app.layers.notice(`${t.cannotRename} ${(error as { lsp?: number }).lsp ? (error as Error).message : ""}`.trim(), { bad: true, key: "rename" });
  }
}
export async function format(app: App, doc: Doc) {
  const unit = doc.state.facet(indentUnit);
  const options = { tabSize: doc.state.tabSize, insertSpaces: unit !== "\t" };
  const edits = await app.server.request<Edit[] | null>(doc, "formatting", { options }).catch(() => null);
  if (!edits) return;
  app.docs.change(doc, { changes: changes(doc.state.doc, edits), userEvent: "input.format" });
  app.layers.say(app.t.formatted);
}
/** The repairs at the cursor, or else all of the program */
export function repairs(app: App, doc: Doc) {
  const { t } = app;
  const at = cursor(doc);
  const text = doc.state.doc;
  const all = (app.server.mistakes.get(doc.path) ?? []).filter((mistake) => mistake.repair);
  const line = text.lineAt(at).number - 1;
  const here = all.filter(({ range }) => range.start.line <= line && line <= range.end.line);
  const shown = here.length ? here : all;
  if (!shown.length) return void app.layers.notice(t.noRepair, { key: "repairs" });
  const { left, bottom } = app.docs.view.coordsAtPos(at) ?? app.docs.view.dom.getBoundingClientRect();
  app.layers.menu({ x: left, y: bottom }, t.repairs, [
    shown.map((mistake) => ({ text: repairText(doc, mistake.repair!), note: `${mistake.code ?? ""} ${t.goToLine(mistake.range.start.line + 1)}`, run: () => (repair(app, doc, mistake), app.docs.focus()) })),
  ]);
}
export const nextProblem = nextDiagnostic;
export const previousProblem = previousDiagnostic;
