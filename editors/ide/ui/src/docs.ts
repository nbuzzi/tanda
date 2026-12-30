// The open files: what is on the disk, what was typed, drafts, and what to do when somebody else changes a file.
import { type EditorState, Text, type TransactionSpec } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { App } from "./app.ts";
import { type Later, folderOf, isTanda, later, nameOf } from "./dom.ts";
import { makeState, relabel } from "./editor.ts";
import type { Draft, HostError, Path, TextFile, Version } from "./host";

type Ends = "\n" | "\r\n" | "mixed";

export interface Doc {
  path: Path;
  state: EditorState;
  /** The place where one was reading */
  scroll?: ReturnType<EditorView["scrollSnapshot"]>;
  /** As on the disk, the last time that we knew */
  saved: Text;
  version: Version | null;
  mark: boolean;
  ends: Ends;
  writable: boolean;
  /** Somebody else changed or removed the file, and the text here is another one. */
  conflict: { kind: "changed"; disk: TextFile; saving: boolean } | { kind: "gone" } | null;
  saving: Promise<boolean> | null;
  draft: Later;
}

export type Tab = { kind: "file"; doc: Doc } | { kind: "changes" } | { kind: "settings" } | { kind: "both"; doc: Doc };

const endsOf = (text: string): Ends => {
  const returns = text.split("\r").length - 1;
  return returns === 0 ? "\n" : returns === text.split("\r\n").length - 1 && returns === text.split("\n").length - 1 ? "\r\n" : "mixed";
};

export class Docs {
  tabs: Tab[] = [];
  current: Tab | null = null;
  /** Newest first */
  recent: Path[] = [];
  /** The editor on the screen */
  view!: EditorView;
  private readonly before: Tab[] = [];
  private readonly opening = new Map<Path, Promise<Doc>>();
  private readonly going = new Map<Path, number>();

  constructor(private readonly app: App) {
    app.listen("files.changed", ({ paths }) => {
      for (const doc of this.all) if (!paths || paths.some((path) => doc.path === path || path === "" || doc.path.startsWith(`${path}/`))) void this.look(doc);
    });
    app.onEnd(() => this.keep());
  }

  get all() {
    return this.tabs.flatMap((tab) => (tab.kind === "file" ? [tab.doc] : []));
  }
  /** The file in the editor */
  get doc() {
    return this.current?.kind === "file" ? this.current.doc : null;
  }
  get unsaved() {
    return this.all.filter((doc) => this.changed(doc));
  }
  find(path: Path) {
    return this.all.find((doc) => doc.path === path);
  }
  changed(doc: Doc) {
    return doc.version === null || !doc.state.doc.eq(doc.saved);
  }
  /** With the ends of lines of its file */
  text(doc: Doc, text: Text = doc.state.doc) {
    return doc.ends === "\r\n" ? text.sliceString(0, undefined, "\r\n") : text.toString();
  }

  /** Changes a text, also one that is not on the screen. */
  change(doc: Doc, ...specs: TransactionSpec[]) {
    if (this.doc === doc) this.view.dispatch(...specs);
    else this.took(doc, doc.state.update(...specs).state);
  }
  /** The editor says that it has another state. */
  took(doc: Doc, state: EditorState) {
    const typed = !state.doc.eq(doc.state.doc);
    const before = this.changed(doc);
    doc.state = state;
    if (!typed) return;
    this.app.server.changed(doc);
    if (this.changed(doc) || before) doc.draft();
    this.app.draw();
  }

  // ---- Tabs

  show(tab: Tab, focus = true) {
    if (!this.tabs.includes(tab)) this.tabs.splice(this.current ? this.tabs.indexOf(this.current) + 1 : this.tabs.length, 0, tab);
    if (this.current !== tab) {
      if (this.doc && this.view) this.doc.scroll = this.view.scrollSnapshot();
      if (this.current) this.before.push(this.current);
      this.current = tab;
      if (tab.kind === "file") {
        this.recent = [tab.doc.path, ...this.recent.filter((path) => path !== tab.doc.path)].slice(0, 50);
        this.view.setState(tab.doc.state);
        if (tab.doc.scroll) this.view.dispatch({ effects: tab.doc.scroll });
      }
    }
    this.app.draw();
    if (!focus) return;
    this.app.commands.leaveSide();
    queueMicrotask(() => queueMicrotask(() => this.focus()));
  }
  focus() {
    if (this.app.disposed || this.app.layers.busy) return;
    if (this.doc) this.view.focus();
    else (this.app.frame.querySelector<HTMLElement>(".view:not([hidden]) [data-first]") ?? this.app.frame.querySelector<HTMLElement>("[data-home]"))?.focus();
  }
  kind(kind: "changes" | "settings") {
    return this.tabs.find((tab) => tab.kind === kind) ?? ({ kind } as Tab);
  }
  private leave(tab: Tab) {
    const at = this.tabs.indexOf(tab);
    if (at < 0) return;
    this.tabs.splice(at, 1);
    if (tab.kind === "file") {
      tab.doc.draft.stop();
      this.app.server.close(tab.doc.path);
      const both = this.tabs.find((other) => other.kind === "both" && other.doc === tab.doc);
      if (both) this.leave(both);
    }
    if (this.current !== tab) return this.app.draw();
    this.current = null;
    let next: Tab | undefined;
    while (!next && this.before.length) next = this.tabs.find((other) => other === this.before[this.before.length - 1]) ?? (this.before.pop(), undefined);
    next ??= this.tabs[Math.min(at, this.tabs.length - 1)];
    if (next) this.show(next);
    else (this.app.draw(), queueMicrotask(() => queueMicrotask(() => this.focus())));
  }
  /** Asks before something is lost. false: the person stayed. */
  async close(tab: Tab): Promise<boolean> {
    if (tab.kind === "file" && this.changed(tab.doc)) {
      const { t } = this.app;
      const { doc } = tab;
      const answer = await this.app.layers.ask({
        title: t.closeUnsaved(nameOf(doc.path)),
        body: [t.closeUnsavedNote],
        choices: [
          { text: t.saveAndClose, value: "save", look: "main" },
          { text: t.dontSave, value: "lose", look: "danger" },
          { text: t.cancel, value: "stay" },
        ],
        no: "stay",
        focus: "stay",
      });
      if (answer === "stay" || (answer === "save" && !(await this.save(doc)))) return false;
      doc.draft.stop();
      await this.drop(doc.path);
    }
    this.leave(tab);
    return true;
  }
  /** Another folder: its files are others. What was typed stays as drafts. */
  clear() {
    for (const doc of this.all) doc.draft.stop();
    this.tabs = [];
    this.before.length = 0;
    this.recent = [];
    this.current = null;
    this.app.draw();
  }

  // ---- Opening

  private make(file: TextFile, text: string = file.text): Doc {
    const ends = endsOf(file.text);
    const saved = Text.of(ends === "\r\n" ? file.text.split("\r\n") : file.text.split("\n"));
    const doc = { path: file.path, saved, version: file.version, mark: file.mark, ends, writable: file.writable, conflict: null, saving: null } as unknown as Doc;
    doc.draft = later(600, () => void this.keepOne(doc));
    doc.state = makeState(this.app, doc, text === file.text ? saved : Text.of(text.split(ends === "\r\n" ? /\r?\n/ : "\n")));
    this.app.server.open(doc);
    return doc;
  }

  async open(path: Path, place?: { line: number; column?: number; end?: number }, focus = true) {
    let doc = this.find(path);
    if (!doc) {
      let own = this.opening.get(path);
      if (!own) {
        own = this.app.host.files.read({ path }).then((file) => this.find(path) ?? this.make(file));
        this.opening.set(path, own);
        own.finally(() => this.opening.delete(path)).catch(() => {});
      }
      const folder = this.app.folder?.id;
      doc = await own;
      if (this.app.disposed || this.app.folder?.id !== folder) return;
    }
    const tab = this.tabs.find((tab) => tab.kind === "file" && tab.doc.path === path) ?? { kind: "file", doc };
    this.show(tab, focus);
    if (place) this.go(place.line, place.column ?? 1, place.end);
  }
  /** With a notice instead of an error */
  async visit(path: Path, place?: { line: number; column?: number; end?: number }) {
    await this.open(path, place).catch((error) => this.app.fail(error, `${path}:`));
  }
  go(line: number, column = 1, end = column) {
    const { doc } = this.view.state;
    const at = doc.line(Math.min(Math.max(line, 1), doc.lines));
    const spot = (n: number) => Math.min(at.from + Math.max(n, 1) - 1, at.to);
    this.view.dispatch({ selection: { anchor: spot(column), head: spot(end) }, effects: EditorView.scrollIntoView(spot(column), { y: "center" }) });
  }

  // ---- Saving

  save(doc: Doc): Promise<boolean> {
    doc.saving ??= this.write(doc).finally(() => (doc.saving = null));
    return doc.saving;
  }
  private async write(doc: Doc): Promise<boolean> {
    if (!this.app.can("files.write")) return false;
    if (doc.conflict) {
      if (doc.conflict.kind === "changed") doc.conflict.saving = true;
      this.app.layers.say(doc.conflict.kind === "gone" ? this.app.t.goneOutside : this.app.t.changedOutside);
      return false;
    }
    if (!this.changed(doc)) return true;
    const now = doc.state.doc;
    try {
      const { version } = await this.app.host.files.write({ path: doc.path, text: this.text(doc, now), mark: doc.mark, version: doc.version });
      doc.version = version;
      doc.saved = now;
      this.app.server.checkAll();
      if (this.changed(doc)) doc.draft();
      else {
        doc.draft.stop();
        await this.drop(doc.path);
      }
      this.app.side.touched(folderOf(doc.path));
      this.app.layers.say(this.app.t.saved);
      this.app.draw();
      return true;
    } catch (error) {
      if ((error as HostError).code === "E_CHANGED") await this.look(doc, true);
      else this.app.fail(error, `${doc.path}:`);
      return false;
    }
  }
  async saveAll() {
    let good = true;
    for (const doc of this.unsaved) good = (await this.save(doc)) && good;
    return good;
  }

  /** The screen itself wrote files, and not through an editor. */
  others(paths: Path[]) {
    for (const doc of this.all) if (paths.includes(doc.path)) void this.look(doc);
  }
  /** Looks if the file on the disk is still ours. */
  private async look(doc: Doc, saving = false) {
    const turn = (this.going.get(doc.path) ?? 0) + 1;
    this.going.set(doc.path, turn);
    if (doc.saving && !saving) await doc.saving;
    try {
      const disk = await this.app.host.files.read({ path: doc.path });
      if (this.going.get(doc.path) !== turn || !this.find(doc.path)) return;
      if (disk.version === doc.version) doc.conflict = null;
      else if (!this.changed(doc) || disk.text === this.text(doc)) this.take(doc, disk);
      else doc.conflict = { kind: "changed", disk, saving };
    } catch (error) {
      if (this.going.get(doc.path) !== turn || (error as HostError).code !== "E_NOT_FOUND") return;
      doc.conflict = { kind: "gone" };
      doc.version = null;
    }
    this.app.draw();
  }
  /** The text of the disk, as the smallest change, so that nobody loses the place. */
  take(doc: Doc, disk: TextFile) {
    doc.ends = endsOf(disk.text);
    const [old, now] = [doc.state.doc.toString(), doc.ends === "\r\n" ? disk.text.replaceAll("\r\n", "\n") : disk.text];
    let from = 0;
    while (from < old.length && from < now.length && old[from] === now[from]) from++;
    let to = 0;
    while (to < old.length - from && to < now.length - from && old[old.length - 1 - to] === now[now.length - 1 - to]) to++;
    doc.version = disk.version;
    doc.mark = disk.mark;
    doc.writable = disk.writable;
    doc.conflict = null;
    doc.saved = Text.of(now.split("\n"));
    if (from < old.length || from < now.length) this.change(doc, { changes: { from, to: old.length - to, insert: Text.of(now.slice(from, now.length - to).split("\n")) } });
    doc.draft.stop();
    void this.drop(doc.path);
    this.app.draw();
  }
  /** The person decided about two versions. */
  async settle(doc: Doc, which: "mine" | "theirs") {
    const { conflict } = doc;
    const both = this.tabs.find((tab) => tab.kind === "both" && tab.doc === doc);
    const file = this.tabs.find((tab) => tab.kind === "file" && tab.doc === doc);
    if (conflict?.kind === "changed" && which === "theirs") this.take(doc, conflict.disk);
    else if (conflict) {
      doc.conflict = null;
      if (conflict.kind === "changed") {
        doc.version = conflict.disk.version;
        doc.saved = Text.of(conflict.disk.text.split(doc.ends === "\r\n" ? "\r\n" : "\n"));
      }
      if (conflict.kind === "gone" || conflict.saving) await this.save(doc);
    }
    if (both) this.leave(both);
    if (file) this.show(file);
  }

  // ---- Drafts

  private async keepOne(doc: Doc) {
    if (!this.app.can("drafts.save")) return;
    if (!this.changed(doc)) return this.drop(doc.path);
    const draft: Draft = { path: doc.path, text: this.text(doc), mark: doc.mark, version: doc.version };
    await this.app.host.drafts.save(draft).catch((error) => this.app.fail(error, `${doc.path}:`));
  }
  private async drop(path: Path) {
    if (this.app.can("drafts.drop")) await this.app.host.drafts.drop({ path }).catch(() => {});
  }
  /** Writes down all drafts that still wait for a pause in the typing. */
  async keep() {
    await Promise.all(
      this.all.map(async (doc) => {
        doc.draft.stop();
        if (this.changed(doc)) await this.keepOne(doc);
      }),
    );
  }
  /** What was not saved the last time */
  async restore() {
    if (!this.app.can("drafts.list")) return;
    const folder = this.app.folder?.id;
    const { drafts } = await this.app.host.drafts.list({});
    let count = 0;
    for (const draft of drafts) {
      let disk: TextFile | null = null;
      try {
        disk = await this.app.host.files.read({ path: draft.path });
      } catch (error) {
        if ((error as HostError).code !== "E_NOT_FOUND") continue;
      }
      if (this.app.disposed || this.app.folder?.id !== folder) return;
      if (this.find(draft.path)) continue;
      if (disk && disk.text === draft.text) {
        await this.drop(draft.path);
        continue;
      }
      const doc = this.make(disk ?? { ...draft, version: "", writable: true }, draft.text);
      if (!disk) Object.assign(doc, { version: null, saved: Text.empty });
      if (disk && disk.version !== draft.version) doc.conflict = { kind: "changed", disk, saving: false };
      if (!disk && draft.version !== null) doc.conflict = { kind: "gone" };
      this.tabs.push({ kind: "file", doc });
      count++;
    }
    if (!count) return;
    this.app.layers.notice(this.app.t.draftsBack(count), { key: "drafts", actions: [] });
    if (!this.current) this.show(this.tabs[0], false);
    this.app.draw();
  }

  // ---- The tree changed a name or removed something.

  /** No file below of this place is being written any more. */
  async settled(path: Path) {
    await Promise.all(this.all.filter((doc) => doc.path === path || doc.path.startsWith(`${path}/`)).map((doc) => doc.saving));
  }

  renamed(from: Path, to: Path) {
    for (const doc of this.all) {
      if (doc.path !== from && !doc.path.startsWith(`${from}/`)) continue;
      const old = doc.path;
      this.app.server.close(old);
      doc.path = to + old.slice(from.length);
      this.app.server.open(doc);
      this.change(doc, { effects: relabel(this.app, doc) });
      doc.draft.stop();
      void this.drop(old);
      if (this.changed(doc)) void this.keepOne(doc);
      this.recent = this.recent.map((path) => (path === old ? doc.path : path));
    }
    this.app.draw();
  }
  removed(path: Path) {
    for (const tab of [...this.tabs]) {
      if (tab.kind !== "file" || (tab.doc.path !== path && !tab.doc.path.startsWith(`${path}/`))) continue;
      if (this.changed(tab.doc)) Object.assign(tab.doc, { version: null, conflict: { kind: "gone" } });
      else this.leave(tab);
    }
    this.app.draw();
  }

  /** The program that the buttons mean: the one in the editor, or the one of the plan on the screen */
  get program() {
    const { doc, current } = this;
    if (doc) return isTanda(doc.path) ? doc : null;
    return current?.kind === "changes" ? (this.find(this.app.changes.path) ?? null) : null;
  }
}
