// The screen, as far as it goes today: one file of the folder in an editor, which can be saved. Everything is inside of a shadow root, so that
// no style goes in or out, and the editor can bring its styles without `style-src 'unsafe-inline'`.
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { bracketMatching, defaultHighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { EditorView, highlightActiveLine, keymap, lineNumbers } from "@codemirror/view";
import type { HostError, Language, Mount, TextFile } from "./host";
import css from "./ide.css" with { type: "text" };

const words = {
  en: { empty: "No file is open.", editor: "Text of the file", saved: "Saved.", unsaved: "Not saved. Ctrl+S saves it.", error: "Something failed." },
  es: { empty: "No hay ningún archivo abierto.", editor: "Texto del archivo", saved: "Guardado.", unsaved: "Sin guardar. Se guarda con Ctrl+S.", error: "Algo falló." },
};

export const mount: Mount = (element, host, options = {}) => {
  const language: Language = options.language ?? (navigator.language.startsWith("es") ? "es" : "en");
  const t = words[language];
  const outer = document.createElement("div");
  outer.lang = language;
  outer.style.height = "100%";
  const root = outer.attachShadow({ mode: "open" });
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(css);
  root.adoptedStyleSheets = [sheet];
  const head = root.appendChild(document.createElement("header"));
  const title = head.appendChild(document.createElement("strong"));
  const state = head.appendChild(document.createElement("span"));
  state.setAttribute("role", "status");
  const main = root.appendChild(document.createElement("main"));
  title.textContent = t.empty;
  element.append(outer);

  let file: TextFile | undefined;
  let changed = false;
  let opening = 0;
  const texts = host.texts.get({ language }).then((answer) => answer.texts, () => ({}) as Record<string, string>);
  const fail = async (error: unknown) => {
    state.textContent = (await texts)[`error.${(error as HostError).code}`] ?? t.error;
  };
  // The editor counts every end of a line as one character. The file keeps its own.
  const text = () => view.state.doc.toString().replaceAll("\n", file?.text.includes("\r\n") ? "\r\n" : "\n");

  async function save() {
    if (!file || !changed) return;
    const [now, old] = [text(), file];
    try {
      const { version } = await host.files.write({ path: old.path, text: now, mark: old.mark, version: old.version });
      if (file !== old) return;
      file = { ...old, text: now, version };
      changed = text() !== now;
      state.textContent = changed ? t.unsaved : t.saved;
    } catch (error) {
      await fail(error);
    }
  }
  const draft = async () => {
    if (file && changed) await host.drafts.save({ path: file.path, text: text(), mark: file.mark, version: file.version });
  };

  const extensions = [
    lineNumbers(),
    history(),
    bracketMatching(),
    highlightActiveLine(),
    syntaxHighlighting(defaultHighlightStyle),
    keymap.of([{ key: "Mod-s", preventDefault: true, run: () => (void save(), true) }, ...defaultKeymap, ...historyKeymap]),
    EditorView.contentAttributes.of({ "aria-label": t.editor }),
    EditorView.updateListener.of((update) => {
      if (!update.docChanged) return;
      changed = true;
      state.textContent = t.unsaved;
    }),
  ];
  const view = new EditorView({ root, parent: main });
  view.dom.hidden = true;

  return {
    async open({ path, line, column = 1 }) {
      const own = ++opening;
      await draft();
      const next = await host.files.read({ path });
      if (own !== opening) return;
      if (file?.path !== path || !changed) {
        file = next;
        changed = false;
        view.setState(EditorState.create({ doc: next.text, extensions: [...extensions, EditorState.readOnly.of(!next.writable)] }));
        view.dom.hidden = false;
        title.textContent = path;
        state.textContent = "";
      }
      if (line === undefined) return;
      const at = view.state.doc.line(Math.min(Math.max(line, 1), view.state.doc.lines));
      view.dispatch({ selection: { anchor: Math.min(at.from + column - 1, at.to) }, scrollIntoView: true });
    },
    focus: () => view.focus(),
    async dispose() {
      opening++;
      try {
        await draft();
      } finally {
        view.destroy();
        outer.remove();
      }
    },
  };
};
