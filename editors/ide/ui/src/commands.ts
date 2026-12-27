// Everything that can be done, with its name and its key. The menu, the list of commands and the keyboard all read this one table.
import { openSearchPanel } from "@codemirror/search";
import type { App } from "./app.ts";
import { format, definition, explain, nextProblem, previousProblem, references, renameName, repairs } from "./editor.ts";
import { fits, type Item, type Row } from "./layers.ts";
import type { Icon } from "./dom.ts";
import { nameOf } from "./dom.ts";
import { languageOf } from "./languages.ts";

export interface Command {
  id: string;
  text: string;
  /** "Mod" is Ctrl, and Command on a Mac. A digit means its key on every keyboard. */
  keys?: string;
  icon?: Icon;
  group: "file" | "go" | "program" | "write" | "look" | "folder";
  /** Also from inside of a terminal */
  always?: boolean;
  run(): unknown;
}

const mac = /Mac|iPhone|iPad/.test(navigator.platform);

export class Commands {
  /** Set by the frame */
  tour!: () => void;
  welcome!: () => void;
  /** The frame knows if the side lies over the editor. */
  leaveSide: () => void = () => {};
  toggleSide!: () => void;
  toggleTheme!: () => void;
  toggleLanguage!: () => void;
  nextPlace!: (step: 1 | -1) => void;

  constructor(private readonly app: App) {}

  /** What makes sense now */
  list(): Command[] {
    const { app } = this;
    const { t, docs, folder, server } = app;
    const { doc, program, current, tabs } = docs;
    const all: Command[] = [];
    const add = (there: unknown, command: Command) => there && all.push(command);
    const tab = (step: number) => () => tabs.length && docs.show(tabs[(tabs.indexOf(current!) + step + tabs.length) % tabs.length]);
    const trusted = () => (folder?.trusted ? app.programs.distrust() : app.programs.trust());

    add(folder && app.can("files.list"), { id: "goto", text: t.goTo, keys: "Mod-p", icon: "search", group: "go", run: () => this.find("") });
    add(true, { id: "commands", text: t.allCommands, keys: "Mod-Shift-p", group: "go", always: true, run: () => this.find(">") });
    add(program && server.symbols.get(program.path)?.length, { id: "symbols", text: t.outline, keys: "Mod-Shift-o", group: "go", run: () => this.find("@") });
    add(doc, { id: "line", text: t.line, keys: "Mod-g", group: "go", run: () => this.find(":") });

    add(program && app.can("program.plan"), { id: "plan", text: `${t.plan}: ${t.planLong}`, keys: "Mod-Enter", icon: "changes", group: "program", run: () => app.programs.start("plan") });
    add(program && app.can("program.run"), { id: "run", text: `${t.run}: ${t.runLong}`, keys: "Mod-Shift-Enter", icon: "run", group: "program", run: () => app.programs.start("run") });
    add(program && app.can("program.test"), { id: "test", text: `${t.tests}: ${t.testLong}`, keys: "Mod-Alt-Enter", icon: "test", group: "program", run: () => app.programs.start("test") });
    add(program && app.can("debug.start") && !app.debug.running, { id: "debug", text: `${t.debug}: ${t.debugLong}`, keys: "F5", icon: "debug", group: "program", run: () => app.debug.start() });
    add(app.debug.paused && app.can("debug.continue"), { id: "debugContinue", text: t.continueRun, keys: "F5", icon: "run", group: "program", run: () => app.debug.resume("continue") });
    add(app.debug.paused && app.can("debug.stepOver"), { id: "stepOver", text: t.stepOver, keys: "F10", icon: "stepOver", group: "program", run: () => app.debug.resume("stepOver") });
    add(app.debug.paused && app.can("debug.stepIn"), { id: "stepIn", text: t.stepIn, keys: "F11", icon: "stepIn", group: "program", run: () => app.debug.resume("stepIn") });
    add(app.debug.paused && app.can("debug.stepOut"), { id: "stepOut", text: t.stepOut, keys: "Shift-F11", icon: "stepOut", group: "program", run: () => app.debug.resume("stepOut") });
    add(app.debug.running && app.can("debug.stop"), { id: "debugStop", text: `${t.stop} (${t.debugTab})`, keys: "Shift-F5", icon: "stop", group: "program", run: () => app.debug.stop() });
    add(app.programs.job, { id: "stop", text: t.stop, icon: "stop", keys: "Mod-Shift-Backspace", group: "program", run: () => app.programs.stop() });
    add(folder && app.can("program.undo"), { id: "undo", text: t.undoLong, keys: "Mod-Alt-z", icon: "undo", group: "program", run: () => app.programs.undo() });

    add(folder && app.can("files.create"), { id: "new", text: t.newFile, keys: "Alt-n", icon: "plus", group: "file", run: () => app.side.make("file", "") });
    add(doc && app.can("files.write"), { id: "save", text: t.save, keys: "Mod-s", group: "file", run: () => docs.save(doc!) });
    add(docs.unsaved.length && app.can("files.write"), { id: "saveAll", text: t.saveAll, keys: "Mod-Alt-s", group: "file", run: () => docs.saveAll() });
    add(current, { id: "close", text: current?.kind === "file" ? t.closeTab(nameOf(current.doc.path)) : t.close, keys: "Alt-w", group: "file", run: () => docs.close(current!) });
    add(tabs.length > 1, { id: "nextTab", text: `${t.openTabs}: ${t.next}`, keys: "Alt-PageDown", group: "file", run: tab(1) });
    add(tabs.length > 1, { id: "previousTab", text: `${t.openTabs}: ${t.back}`, keys: "Alt-PageUp", group: "file", run: tab(-1) });

    add(doc, { id: "find", text: t.find, keys: "Mod-f", group: "write", run: () => (docs.focus(), openSearchPanel(docs.view)) });
    const helps: [string, string, string, string, () => unknown][] = [
      ["codeAction", "repairs", t.repairs, "Mod-.", () => repairs(app, doc!)],
      ["hover", "explain", t.whatIsThis, "Mod-i", () => explain(app, doc!)],
      ["definition", "definition", t.definition, "F12", () => definition(app, doc!)],
      ["references", "references", t.references, "Shift-F12", () => references(app, doc!)],
      ["rename", "rename", t.renameSymbol, "F2", () => renameName(app, doc!)],
      ["documentFormatting", "format", t.format, "Shift-Alt-f", () => format(app, doc!)],
    ];
    for (const [ability, id, text, keys, run] of helps) add(server.has(doc, ability), { id, text, keys, group: "write", run });
    add(doc && server.mistakes.get(doc.path)?.length, { id: "nextProblem", text: t.nextProblem, keys: "F8", group: "write", run: () => (docs.focus(), nextProblem(docs.view)) });
    add(doc && server.mistakes.get(doc.path)?.length, { id: "previousProblem", text: t.previousProblem, keys: "Shift-F8", group: "write", run: () => (docs.focus(), previousProblem(docs.view)) });
    add(server.state === "ended", { id: "help", text: `${t.helpEnded} ${t.helpAgain}`, group: "write", run: () => server.start() });

    add(folder, { id: "files", text: t.files, keys: "Alt-1", icon: "folder", group: "look", run: () => app.side.show("files") });
    add(folder && app.can("search.run"), { id: "search", text: t.searchIn, keys: "Mod-Shift-f", icon: "search", group: "look", run: () => app.side.show("search") });
    add(folder && app.can("language.start"), { id: "outline", text: t.outline, keys: "Alt-3", icon: "outline", group: "look", run: () => app.side.show("outline") });
    add(app.can("program.run"), { id: "result", text: t.result, keys: "Alt-4", group: "look", always: true, run: () => app.panel.show("result") });
    add(app.can("language.start"), { id: "problems", text: t.problems, keys: "Alt-5", group: "look", always: true, run: () => app.panel.show("problems") });
    add(app.can("program.test"), { id: "tests", text: t.testsTab, keys: "Alt-6", group: "look", always: true, run: () => app.panel.show("tests") });
    add(app.can("debug.start"), { id: "debugTab", text: t.debugTab, keys: "Alt-8", group: "look", always: true, run: () => app.panel.show("debug") });
    add(folder && app.can("terminal.open"), { id: "terminal", text: t.terminal, keys: "Alt-7", icon: "terminal", group: "look", always: true, run: () => (app.terminals.any || !folder!.trusted ? app.panel.show("terminal") : app.terminals.make()) });
    add(folder && app.can("terminal.open"), { id: "newTerminal", text: t.newTerminal, group: "look", run: () => app.terminals.make() });
    add(true, { id: "side", text: t.showSidebar, keys: "Mod-b", icon: "side", group: "look", run: () => this.toggleSide() });
    add(true, { id: "panel", text: t.showPanel, keys: "Mod-j", icon: "panel", group: "look", always: true, run: () => app.panel.toggle() });
    add(true, { id: "nextPlace", text: t.nextPlace, keys: "F6", group: "look", always: true, run: () => this.nextPlace(1) });
    add(true, { id: "previousPlace", text: t.previousPlace, keys: "Shift-F6", group: "look", always: true, run: () => this.nextPlace(-1) });

    add(!app.ended, { id: "folder", text: folder ? t.otherFolder : t.openFolder, icon: "folder", keys: "Mod-o", group: "folder", run: () => this.choose() });
    add(folder && app.can("folder.close"), { id: "closeFolder", text: t.closeFolder, group: "folder", run: () => this.closeFolder() });
    add(folder && app.can("trust.ask"), { id: "trust", text: folder?.trusted ? t.trustTake : t.trustLook, group: "folder", run: trusted });
    add(app.can("settings.get"), { id: "settings", text: t.settings, keys: "Mod-,", icon: "settings", group: "folder", run: () => docs.show(docs.kind("settings")) });
    add(true, { id: "toggleTheme", text: t.toggleTheme, icon: app.settings.theme === "light" ? "moon" : "sun", group: "look", run: () => this.toggleTheme() });
    add(true, { id: "toggleLanguage", text: t.switchLanguage, group: "look", run: () => this.toggleLanguage() });
    add(true, { id: "tour", text: t.tour, group: "folder", run: () => this.tour() });
    add(true, { id: "welcome", text: t.examples, group: "folder", run: () => this.welcome() });
    return all;
  }

  // ---- The keyboard

  private fits(keys: string, event: KeyboardEvent) {
    const parts = keys.split("-");
    const key = keys.endsWith("--") ? "-" : parts.pop()!;
    const mod = mac ? event.metaKey : event.ctrlKey;
    const other = mac ? event.ctrlKey : event.metaKey;
    if (parts.includes("Mod") !== mod || other || parts.includes("Alt") !== event.altKey || (parts.includes("Shift") !== event.shiftKey && key !== ".")) return false;
    // With Alt a Mac writes other signs, and a digit needs Shift on some keyboards.
    if (/^\d$/.test(key)) return event.code === `Digit${key}`;
    if (/^[a-z]$/.test(key)) return event.key.toLowerCase() === key || (event.altKey && event.code === `Key${key.toUpperCase()}`);
    return event.key === key;
  }
  /** true: it was one of ours. */
  press(event: KeyboardEvent, onlyAlways = false) {
    // AltGr is Ctrl and Alt on Windows, and writes signs such as @.
    if (event.isComposing || event.getModifierState("AltGraph")) return false;
    const command = this.list().find((command) => command.keys && (!onlyAlways || command.always) && this.fits(command.keys, event)) ?? (event.key === "F1" && !event.ctrlKey ? this.list().find(({ id }) => id === "commands") : undefined);
    if (!command) return false;
    if (event.type === "keydown" && !event.repeat) void command.run();
    return true;
  }
  isAlways(event: KeyboardEvent) {
    if (event.type !== "keydown" || !this.press(event, true)) return false;
    event.preventDefault();
    event.stopPropagation();
    return true;
  }
  /** As it stands on the keyboard */
  keyName(keys: string) {
    const names: Record<string, string> = mac
      ? { Mod: "⌘", Alt: "⌥", Shift: "⇧", Enter: "↩", Backspace: "⌫", PageUp: "⇞", PageDown: "⇟", Delete: "⌦" }
      : this.app.language === "es"
        ? { Mod: "Ctrl", Shift: "Mayús", Backspace: "Retroceso", PageUp: "Re Pág", PageDown: "Av Pág", Delete: "Supr" }
        : { Mod: "Ctrl", PageUp: "Page Up", PageDown: "Page Down", Delete: "Del" };
    return keys
      .split("-")
      .map((key) => names[key] ?? (key.length === 1 ? key.toUpperCase() : key))
      .join(mac ? "" : "+");
  }
  keysOf(id: string) {
    const keys = this.list().find((command) => command.id === id)?.keys;
    return keys ? this.keyName(keys) : "";
  }
  /** For a menu, in this order */
  items(...ids: string[]): Item[] {
    const all = this.list();
    return ids.flatMap((id) => {
      const command = all.find((command) => command.id === id);
      return command ? [{ text: command.text, icon: command.icon, keys: command.keys && this.keyName(command.keys), run: () => void command.run() }] : [];
    });
  }

  // ---- Finding by name: files, > commands, @ outline, : line

  find(start: "" | ">" | "@" | ":") {
    const { app } = this;
    const { t, docs, side } = app;
    const files = app.folder && app.can("files.list") ? side.allFiles() : null;
    const best = <One>(all: One[], typed: string, text: (one: One) => string, row: (one: One, marks: number[]) => Row): Row[] =>
      all
        .flatMap((one, i) => {
          const fit = fits(typed, text(one));
          return fit ? [{ one, fit, i }] : [];
        })
        .sort((a, b) => b.fit.score - a.fit.score || a.i - b.i)
        .slice(0, 60)
        .map(({ one, fit }) => row(one, fit.marks));

    const finder = app.layers.find({
      label: start === ">" ? t.allCommands : t.goTo,
      start,
      rows: (typed) => {
        const rest = typed.slice(1).trim();
        if (typed.startsWith(">")) {
          return { rows: best(this.list().filter(({ id }) => id !== "commands"), rest, ({ text }) => text, (command, marks) => ({ text: command.text, marks, icon: command.icon, keys: command.keys && this.keyName(command.keys), run: () => void command.run() })) };
        }
        if (typed.startsWith("@")) {
          const { program } = docs;
          const symbols = (program && app.server.symbols.get(program.path)) ?? [];
          return { rows: best(symbols, rest, ({ name }) => name, (symbol, marks) => ({ text: symbol.name, marks, note: symbol.detail || t.goToLine(symbol.range.start.line + 1), run: () => void docs.visit(program!.path, { line: symbol.selectionRange.start.line + 1, column: symbol.selectionRange.start.character + 1 }) })) };
        }
        if (typed.startsWith(":")) {
          const { doc } = docs;
          const line = Number.parseInt(rest, 10);
          if (!doc || !(line > 0)) return { rows: [], hint: t.linePrompt };
          return { rows: [{ text: `${t.line} ${line}`, note: doc.path, run: () => (docs.go(line), docs.focus()) }] };
        }
        const paths = files?.paths ?? [];
        const recent = docs.recent.filter((path) => paths.includes(path));
        const all = typed ? paths : [...recent, ...paths.filter((path) => !recent.includes(path)).slice(0, 60)];
        return { rows: best(all, typed.trim(), (path) => path, (path, marks) => ({ text: path, marks, icon: languageOf(path)?.name === "Tanda" ? "program" : "file", run: () => void docs.visit(path) })), hint: files ? undefined : t.noFolder };
      },
    });
    void files?.done.then(() => finder.refresh());
  }

  // ---- Folders

  async choose(id?: string) {
    const { app } = this;
    await app.docs.keep();
    try {
      if (id) await app.host.folder.reopen({ id });
      else return (await app.host.folder.choose({})).folder;
    } catch (error) {
      app.fail(error);
    }
    return null;
  }
  async closeFolder() {
    await this.app.docs.keep();
    await this.app.host.folder.close({}).catch((error) => this.app.fail(error));
  }
}
