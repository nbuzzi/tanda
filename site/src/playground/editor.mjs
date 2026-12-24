// The text field: CodeMirror with the colors of the grammar and the mistakes at their place. It lives in a shadow root, where its styles
// are allowed by a content policy without `unsafe-inline`.
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { HighlightStyle, StreamLanguage, bracketMatching, indentOnInput, indentService, indentUnit, syntaxHighlighting } from "@codemirror/language";
import { lintGutter, nextDiagnostic, setDiagnostics } from "@codemirror/lint";
import { EditorState } from "@codemirror/state";
import { EditorView, drawSelection, highlightActiveLineGutter, highlightSpecialChars, keymap, lineNumbers } from "@codemirror/view";
import { Tag } from "@lezer/highlight";
import { light } from "../styles/code-themes.mjs";
import { START, colors } from "./colors.mjs";

const inks = light.tokenColors.map((_, i) => ({ name: `ink${i}`, tag: Tag.define(`ink${i}`) }));

const tanda = StreamLanguage.define({
  name: "tanda",
  startState: () => ({ open: START, parts: [], part: 0 }),
  copyState: (state) => ({ ...state }),
  blankLine: (state) => void (state.open = colors("", state.open).open),
  token(stream, state) {
    if (stream.sol()) Object.assign(state, colors(stream.string, state.open), { part: 0 });
    const [end, ink] = state.parts[state.part++] ?? [stream.string.length, -1];
    stream.pos = end;
    return ink < 0 ? null : inks[ink].name;
  },
  tokenTable: Object.fromEntries(inks.map(({ name, tag }) => [name, tag])),
  languageData: { commentTokens: { line: "//" }, indentOnInput: /^\s*[}\])]$/ },
});

/** One step more after an open bracket, and one less for the line that closes it. */
const indent = indentService.of((context, at) => {
  const { doc } = context.state;
  let { number, from } = doc.lineAt(at);
  // Enter was pressed at this place, or the line is there already and gets its right place.
  let above = context.simulatedBreak === at ? doc.sliceString(from, at) : "";
  while (!above.trim() && number > 1) above = doc.line(--number).text;
  const deep = above.match(/^ */)[0].length + (/[{[(]\s*$/.test(above) ? 2 : 0);
  return Math.max(0, /^\s*[}\])]/.test(context.textAfterPos(at)) ? deep - 2 : deep);
});

const look = EditorView.theme({
  "&": { height: "100%", color: "var(--ink)", backgroundColor: "transparent", fontSize: "var(--code-size)" },
  "&.cm-focused": { outline: "0" },
  ".cm-scroller": { fontFamily: "var(--__sl-font-mono)", lineHeight: "var(--row)", scrollbarWidth: "thin", scrollbarColor: "var(--rule) transparent" },
  // The bands of the listings
  ".cm-content": { padding: "0", caretColor: "var(--ink-strong)", backgroundImage: "repeating-linear-gradient(var(--band) 0 var(--row), transparent var(--row) calc(2 * var(--row)))" },
  ".cm-line": { padding: "0 1rem 0 0.5rem" },
  ".cm-gutters": { backgroundColor: "var(--paper)", color: "var(--ink-soft)", border: "0" },
  ".cm-lineNumbers .cm-gutterElement": { minWidth: "2.25rem", padding: "0 0.5rem 0 0" },
  ".cm-activeLineGutter": { backgroundColor: "transparent", color: "var(--ink-strong)", fontWeight: "700" },
  ".cm-cursor": { borderLeft: "2px solid var(--ink-strong)" },
  ".cm-selectionBackground, &.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground": { backgroundColor: "var(--pick)" },
  "&.cm-focused .cm-matchingBracket": { backgroundColor: "transparent", outline: "1px solid var(--green)" },
  "&.cm-focused .cm-nonmatchingBracket": { backgroundColor: "var(--mark)" },
  ".cm-gutter-lint": { width: "1rem" },
  ".cm-gutter-lint .cm-gutterElement": { padding: "0" },
  ".cm-lint-marker": { width: "1rem", height: "var(--row)", display: "grid", placeItems: "center" },
  ".cm-lint-marker-error": { content: '"\\25cf"', color: "var(--red)" },
  ".cm-lintRange-error": { backgroundImage: "none", backgroundColor: "var(--mark)", textDecoration: "underline wavy var(--red) 1.5px", textUnderlineOffset: "0.12em" },
  ".cm-lintPoint-error::after": { borderBottomColor: "var(--red)" },
  ".cm-tooltip": { maxWidth: "min(32rem, 90vw)", border: "1px solid var(--red)", backgroundColor: "var(--paper)", color: "var(--ink)" },
  ".cm-diagnostic": { padding: "0.5rem 0.75rem", border: "0", fontFamily: "var(--__sl-font)", fontSize: "0.9375rem", lineHeight: "1.45", whiteSpace: "pre-wrap" },
  ".cm-diagnosticAction": { display: "block", margin: "0.4rem 0 0", padding: "0.25rem 0.6rem", borderRadius: "0", backgroundColor: "var(--green)", color: "var(--paper)", font: "inherit" },
});

/**
 * @param {HTMLElement} place
 * @param {{name: (path: string) => string, leave: string, changed: (text: string) => void, keys: {key: string, run: () => boolean}[]}} page
 */
export function editor(place, page) {
  const root = place.attachShadow({ mode: "open" });
  // The words that the field is described with have to be in the same tree as the field.
  const help = root.appendChild(document.createElement("p"));
  Object.assign(help, { id: "leave", hidden: true, textContent: page.leave });
  const shared = [
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightSpecialChars(),
    drawSelection(),
    history(),
    bracketMatching(),
    indentUnit.of("  "),
    keymap.of([...page.keys, { key: "F8", run: nextDiagnostic }, ...defaultKeymap.filter(({ key }) => key !== "Mod-Enter"), ...historyKeymap, indentWithTab]),
    syntaxHighlighting(HighlightStyle.define(inks.map(({ tag }, i) => ({ tag, color: `var(--ink-${i})`, fontWeight: `var(--weight-${i})`, fontStyle: `var(--style-${i})` })))),
    look,
    EditorView.updateListener.of((update) => update.docChanged && page.changed(update.state.doc.toString())),
  ];
  const view = new EditorView({ root, parent: root });
  let shown = 0;
  // The size of the text can change while the page is open: larger letters, a phone that is turned. The numbers have to follow the lines.
  const row = root.appendChild(document.createElement("div"));
  Object.assign(row.style, { position: "absolute", width: "1px", height: "var(--row)", visibility: "hidden" });
  new ResizeObserver(() => view.requestMeasure()).observe(row);

  return {
    /** A new text with its own history. */
    state: (text, path, program) =>
      EditorState.create({
        doc: text,
        extensions: [
          shared,
          EditorView.contentAttributes.of({ "aria-label": page.name(path), "aria-describedby": "leave", autocapitalize: "off", spellcheck: "false", tabindex: "0" }),
          program ? [tanda, indent, indentOnInput(), lintGutter()] : [],
        ],
      }),
    show: (state) => {
      shown++;
      view.setState(state);
    },
    now: () => view.state,
    /** @param {{from: number, to: number, message: string, repair?: {label: string, run: () => void}}[]} list */
    mark(list) {
      const end = view.state.doc.length;
      const at = shown;
      view.dispatch(
        setDiagnostics(
          view.state,
          list.map(({ from, to, message, repair }) => ({
            from: Math.min(from, end),
            to: Math.min(to, end),
            severity: "error",
            message,
            actions: repair && [{ name: repair.label, apply: () => shown === at && repair.run() }],
          })),
        ),
      );
    },
    replace: (changes) => view.dispatch({ changes, userEvent: "input.repair", scrollIntoView: true }),
    go(at) {
      const place = Math.min(at, view.state.doc.length);
      view.dispatch({ selection: { anchor: place }, effects: EditorView.scrollIntoView(place, { y: "center" }) });
      view.focus();
    },
    focus: () => view.focus(),
  };
}
