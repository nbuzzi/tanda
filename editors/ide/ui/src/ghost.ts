// Copilot-style inline ghost text: instant offline Tanda starters + LSP completion suffix preview, plus optional Rust-backed AI FIM completions.
import { completionStatus } from "@codemirror/autocomplete";
import { type Extension, Prec, RangeSet, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, keymap, ViewPlugin, type ViewUpdate, WidgetType } from "@codemirror/view";
import type { App } from "./app.ts";
import type { Doc } from "./docs.ts";
import { isTanda, later } from "./dom.ts";

interface GhostState {
  text: string;
  pos: number;
  source: "local" | "lsp" | "ai";
}

export const setGhost = StateEffect.define<GhostState | null>();

class GhostWidget extends WidgetType {
  constructor(readonly text: string) {
    super();
  }
  eq(other: GhostWidget) {
    return other.text === this.text;
  }
  toDOM() {
    const span = document.createElement("span");
    span.className = "cm-ghost";
    span.setAttribute("aria-hidden", "true");
    span.textContent = this.text;
    return span;
  }
  ignoreEvent() {
    return true;
  }
}

export const ghostField = StateField.define<GhostState | null>({
  create: () => null,
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setGhost)) return effect.value;
    }
    if (!value) return null;
    if (tr.docChanged) {
      let matched: GhostState | null = null;
      let count = 0;
      tr.changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
        count++;
        if (count === 1 && fromA === value.pos && toA === value.pos) {
          const text = inserted.toString();
          if (text.length > 0 && value.text.startsWith(text)) {
            const rest = value.text.slice(text.length);
            matched = rest ? { text: rest, pos: value.pos + text.length, source: value.source } : null;
          }
        }
      });
      return count === 1 ? matched : null;
    }
    if (tr.selection) {
      const head = tr.selection.main.head;
      if (head !== value.pos || !tr.selection.main.empty) return null;
    }
    return value;
  },
  provide: (field) =>
    EditorView.decorations.compute([field], (state): DecorationSet => {
      const ghost = state.field(field);
      if (!ghost || !ghost.text || ghost.pos > state.doc.length) return Decoration.none;
      return RangeSet.of([Decoration.widget({ widget: new GhostWidget(ghost.text), side: 1 }).range(ghost.pos)]);
    }),
});

/** Tier 1 offline contextual Tanda block & statement starters. */
const STARTERS: [RegExp, string][] = [
  [/^\s*struct $/, "Name {\n  field: Str,\n}"],
  [/^\s*enum $/, "Kind {\n  One,\n  Two,\n}"],
  [/^\s*fn $/, "name(x: Int) -> Int {\n  x\n}"],
  [/^\s*for $/, "item in items {\n  \n}"],
  [/^\s*while $/, "cond {\n  \n}"],
  [/^\s*test $/, '"works" {\n  assert true\n}'],
  [/^\s*needs $/, 'read(".")'],
];

export function localStarter(lineBefore: string, lineAfter: string): string | null {
  if (lineAfter.trim().length > 0) return null;
  for (const [pattern, suggestion] of STARTERS) {
    if (pattern.test(lineBefore)) return suggestion;
  }
  return null;
}

/** First word chunk for Ctrl+ArrowRight partial accept. */
export function nextWordChunk(text: string): string {
  const match = /^(\s*\S+|\s+)/.exec(text);
  return match ? match[0] : text;
}

function acceptGhost(view: EditorView, part: "all" | "word"): boolean {
  const ghost = view.state.field(ghostField, false);
  if (!ghost || !ghost.text) return false;
  if (part === "all" && completionStatus(view.state) === "active") return false;
  const insert = part === "all" ? ghost.text : nextWordChunk(ghost.text);
  const rest = ghost.text.slice(insert.length);
  const pos = ghost.pos;
  view.dispatch({
    changes: { from: pos, to: pos, insert },
    selection: { anchor: pos + insert.length },
    effects: setGhost.of(rest ? { text: rest, pos: pos + insert.length, source: ghost.source } : null),
    userEvent: "input.complete",
  });
  return true;
}

function dismissGhost(view: EditorView): boolean {
  const ghost = view.state.field(ghostField, false);
  if (!ghost) return false;
  view.dispatch({ effects: setGhost.of(null) });
  return true;
}

function placeOf(doc: EditorView["state"]["doc"], at: number) {
  const line = doc.lineAt(at);
  return { line: line.number - 1, character: at - line.from };
}

export function ghostExtension(app: App, doc: Doc): Extension {
  let reqSeq = 0;

  const requestSuggestion = async (view: EditorView, manual: boolean) => {
    if (!app.settings.inlineSuggestions && !manual) return;
    const { state } = view;
    const sel = state.selection.main;
    if (!sel.empty) return;
    const pos = sel.head;
    const line = state.doc.lineAt(pos);
    const before = state.sliceDoc(line.from, pos);
    const after = state.sliceDoc(pos, line.to);
    const seq = ++reqSeq;

    // 1. Instant offline Tanda starter
    if (isTanda(doc.path)) {
      const starter = localStarter(before, after);
      if (starter) {
        view.dispatch({ effects: setGhost.of({ text: starter, pos, source: "local" }) });
        return;
      }
    }

    // 2. LSP inline suffix preview (for partial word or dot member)
    const wordMatch = /\w+$/.exec(before);
    const word = wordMatch?.[0] ?? "";
    const beforeWord = before.slice(0, before.length - word.length);
    const isDot = /\.$/.test(beforeWord) && !/\.\.$/.test(beforeWord);
    if (isTanda(doc.path) && app.server.has(doc, "completion") && (word.length >= 1 || (isDot && manual))) {
      const snapshot = state.doc;
      const answer = await app.server
        .request<any>(doc, "completion", { position: placeOf(snapshot, pos), context: isDot ? { triggerKind: 2, triggerCharacter: "." } : { triggerKind: 1 } }, snapshot)
        .catch(() => null);
      if (seq !== reqSeq || view.state.doc !== snapshot || view.state.selection.main.head !== pos) return;
      const items: any[] = Array.isArray(answer) ? answer : (answer?.items ?? []);
      if (items.length) {
        items.sort((a, b) => ((a.sortText ?? a.label) < (b.sortText ?? b.label) ? -1 : 1));
        const match = items.find((item) => {
          const label: string = item.label ?? "";
          return word ? label.startsWith(word) && label.length > word.length : label.length > 0;
        });
        if (match) {
          const suffix = String(match.label).slice(word.length);
          if (suffix) {
            view.dispatch({ effects: setGhost.of({ text: suffix, pos, source: "lsp" }) });
            return;
          }
        }
      }
    }

    // 3. Optional AI inline completion (via Rust host only; zero calls when provider === "off")
    if (app.settings.aiProvider !== "off" && app.can("ai.complete")) {
      const snapshot = state.doc;
      const prefix = snapshot.sliceString(Math.max(0, pos - 1600), pos);
      const suffix = snapshot.sliceString(pos, Math.min(snapshot.length, pos + 400));
      const res = await app.host.ai.complete({ path: doc.path, prefix, suffix }).catch(() => null);
      if (seq !== reqSeq || view.state.doc !== snapshot || view.state.selection.main.head !== pos) return;
      if (res?.suggestion) {
        view.dispatch({ effects: setGhost.of({ text: res.suggestion, pos, source: "ai" }) });
      }
    }
  };

  const triggerKeys = Prec.high(
    keymap.of([
      { key: "Tab", run: (view) => acceptGhost(view, "all") },
      { key: "Ctrl-ArrowRight", run: (view) => acceptGhost(view, "word") },
      { key: "Escape", run: dismissGhost },
      {
        key: "Alt-\\",
        run: (view) => {
          void requestSuggestion(view, true);
          return true;
        },
      },
    ]),
  );

  const plugin = ViewPlugin.define((view) => {
    const scheduleAi = later(350, () => void requestSuggestion(view, false));
    return {
      update(update: ViewUpdate) {
        if (!update.docChanged) return;
        const userTyped = update.transactions.some((tr) => tr.isUserEvent("input.type") || tr.isUserEvent("input"));
        if (!userTyped) return;
        if (!app.settings.inlineSuggestions) return;
        const sel = update.state.selection.main;
        if (!sel.empty) return;
        const pos = sel.head;
        const line = update.state.doc.lineAt(pos);
        const before = update.state.sliceDoc(line.from, pos);
        const after = update.state.sliceDoc(pos, line.to);
        // Immediate offline starter check so zero latency on `struct `, `fn `, etc.
        if (isTanda(doc.path)) {
          const starter = localStarter(before, after);
          if (starter) {
            scheduleAi.stop();
            reqSeq++;
            queueMicrotask(() => {
              if (view.state.selection.main.head === pos && view.state.doc === update.state.doc) {
                view.dispatch({ effects: setGhost.of({ text: starter, pos, source: "local" }) });
              }
            });
            return;
          }
        }
        // Only cancel/reschedule when typing did not simply advance an active ghost
        const ghost = update.state.field(ghostField, false);
        if (ghost) return;
        // Fast LSP preview or debounced AI call
        if (app.settings.aiProvider !== "off") scheduleAi();
        else if (isTanda(doc.path) && /\w$/.test(before)) {
          scheduleAi.stop();
          void requestSuggestion(view, false);
        }
      },
      destroy() {
        scheduleAi.stop();
        reqSeq++;
      },
    };
  });

  const blurClear = EditorView.domEventHandlers({
    blur(_, view) {
      if (view.state.field(ghostField, false)) {
        view.dispatch({ effects: setGhost.of(null) });
      }
    },
  });

  return [ghostField, triggerKeys, plugin, blurClear];
}
