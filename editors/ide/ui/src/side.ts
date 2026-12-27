// The side: the tree of files, the search in all files, and the outline of the program.
import type { App } from "./app.ts";
import { arrows, fill, folderOf, h, icon, isTanda, later, nameOf } from "./dom.ts";
import type { Entry, Found, HostError, Path } from "./host";
import type { Item } from "./layers.ts";
import { painted } from "./rich.ts";
import type { Symbol } from "./server.ts";

type Part = "files" | "search" | "outline";

export class Side {
  readonly element = h("div", { class: "side", role: "region" });
  part: Part = "files";
  /** On a small screen the side lies over the editor, and is closed at the beginning. */
  open = true;
  private readonly tree: Tree;
  private readonly search: Search;
  private readonly outline: Outline;
  private readonly tabs = h("div", { class: "side-tabs", role: "tablist" });
  private readonly body = h("div", { class: "side-body", role: "tabpanel", id: "side-body" });

  constructor(private readonly app: App) {
    this.tree = new Tree(app);
    this.search = new Search(app);
    this.outline = new Outline(app);
    this.element.append(this.tabs, this.body);
    arrows(this.tabs, "[role=tab]", "across", (tab) => tab.click());
    app.onDraw(() => this.draw());
    app.listen("files.changed", ({ paths }) => {
      if (!paths || paths.length > 100) this.touched(null);
      else for (const path of new Set(paths.map(folderOf))) this.touched(path);
    });
  }

  private draw() {
    const { app } = this;
    const { t } = app;
    this.element.setAttribute("aria-label", t.sidebar);
    const parts: [Part, string, "folder" | "search" | "outline", boolean][] = [
      ["files", t.files, "folder", true],
      ["search", t.search, "search", app.can("search.run")],
      ["outline", t.outline, "outline", app.can("language.start")],
    ];
    if (!parts.some(([part, , , there]) => part === this.part && there)) this.part = "files";
    fill(
      this.tabs,
      ...parts.map(([part, text, image, there]) =>
        there
          ? h(
              "button",
              {
                role: "tab",
                id: `side-${part}`,
                "aria-selected": String(part === this.part),
                "aria-controls": "side-body",
                tabindex: part === this.part ? "0" : "-1",
                "data-key": part,
                on: { click: () => this.show(part, false) },
              },
              icon(image),
              h("span", {}, text),
            )
          : null,
      ),
    );
    this.body.setAttribute("aria-labelledby", `side-${this.part}`);
    const now = { files: this.tree, search: this.search, outline: this.outline }[this.part];
    if (this.body.firstChild !== now.element) this.body.replaceChildren(now.element);
    now.draw();
  }
  show(part: Part, focus = true) {
    this.part = part;
    this.open = true;
    this.app.draw();
    if (focus) queueMicrotask(() => queueMicrotask(() => this.focus()));
  }
  focus() {
    ({ files: this.tree, search: this.search, outline: this.outline })[this.part].focus();
  }
  /** What is in a folder may be something else now. null: anywhere */
  touched(path: Path | null) {
    this.tree.touched(path);
  }
  reset() {
    this.tree.reset();
    this.search.reset();
  }
  /** All files that Git does not ignore, for finding one by its name */
  allFiles() {
    return this.tree.allFiles();
  }
  reveal(path: Path) {
    return this.tree.reveal(path);
  }
  make(kind: "file" | "folder", inside?: Path) {
    return this.tree.make(kind, inside);
  }
}

// ---- Files

const FILES = 20_000;

class Tree {
  readonly element = h("div", { class: "tree-part" });
  private readonly head = h("div", { class: "part-head" });
  private readonly list = h("div", { class: "tree", role: "tree" });
  private readonly folders = new Map<Path, { entries: Entry[]; more: boolean }>();
  private readonly opened = new Set<Path>([""]);
  private readonly loading = new Set<Path>();
  private at: Path | null = null;
  private drawn = "";
  private found: { paths: Path[]; done: Promise<void> } | null = null;
  private readonly again = later(150, () => void this.reload());
  private readonly stale = new Set<Path>();

  constructor(private readonly app: App) {
    this.element.append(this.head, this.list);
    this.list.addEventListener("keydown", (event) => this.key(event));
    this.list.addEventListener("click", (event) => {
      const entry = this.entryOf(event);
      if (entry) (this.pick(entry.path), this.enter(entry));
    });
    this.list.addEventListener("contextmenu", (event) => {
      event.preventDefault();
      const entry = this.entryOf(event);
      if (entry) this.pick(entry.path);
      this.menu(entry, event.clientX || event.clientY ? { x: event.clientX, y: event.clientY } : this.rowOf(this.at));
    });
    app.onEnd(() => this.again.stop());
  }

  private rowOf(path: Path | null) {
    return (path !== null && this.list.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"]`)) || this.list;
  }
  private entryOf(event: Event) {
    const path = (event.target as Element).closest("[data-path]")?.getAttribute("data-path");
    return path === undefined || path === null ? null : this.entry(path);
  }
  private entry(path: Path) {
    return this.folders.get(folderOf(path))?.entries.find((entry) => entry.path === path) ?? null;
  }

  draw() {
    const { app } = this;
    const { t, folder } = app;
    fill(
      this.head,
      h("h2", {}, folder?.name ?? t.noFolder),
      folder && app.can("files.create")
        ? h("button", { class: "bare", "aria-label": t.newFile, title: t.newFile, "data-key": "new-file", on: { click: () => void this.make("file") } }, icon("plus"))
        : null,
      folder && app.can("files.create")
        ? h("button", { class: "bare", "aria-label": t.newFolder, title: t.newFolder, "data-key": "new-folder", on: { click: () => void this.make("folder") } }, icon("folderPlus"))
        : null,
      folder && app.can("files.list")
        ? h("button", { class: "bare", "aria-label": t.moreActions, title: t.moreActions, "data-key": "more", on: { click: (event) => this.menu(this.at === null ? null : this.entry(this.at), event.currentTarget as HTMLElement) } }, icon("more"))
        : null,
    );
    this.list.setAttribute("aria-label", t.tree(folder?.name ?? ""));
    if (!folder || !app.can("files.list")) {
      this.drawn = "";
      this.list.removeAttribute("role");
      return fill(this.list, h("p", { class: "empty" }, app.ready ? t.noFolder : ""));
    }
    if (!this.folders.has("")) return void this.load("");
    const rows = this.rows();
    const open = app.docs.doc?.path;
    if (this.at === null || !rows.some(({ entry }) => entry.path === this.at)) this.at = rows.find(({ entry }) => entry.path === open)?.entry.path ?? rows[0]?.entry.path ?? null;
    const wrong = new Set([...app.server.mistakes].filter(([, all]) => all.length).map(([path]) => path));
    // Drawing thousands of rows again for every letter that is typed would be felt.
    const now = JSON.stringify([app.language, folder.id, this.at, open, [...wrong], app.docs.unsaved.map(({ path }) => path), rows.map(({ entry, level, open }) => [entry.path, entry.kind, entry.quiet, level, open])]);
    if (now === this.drawn) return;
    this.drawn = now;
    const changed = new Set(app.docs.unsaved.map(({ path }) => path));
    if (rows.length) this.list.setAttribute("role", "tree");
    else this.list.removeAttribute("role");
    fill(
      this.list,
      ...rows.map(({ entry, level, open: unfolded, more, size, index }) => {
        const isFolder = entry.kind === "folder" || entry.to === "folder";
        const note = entry.kind === "other" ? t.otherKind : entry.to === "outside" ? t.linkOutside : entry.to === "nothing" ? t.linkNothing : entry.kind === "link" ? t.link : "";
        return h(
          "div",
          {
            class: `row ${entry.quiet ? "quiet" : ""} ${entry.path === open ? "now" : ""} ${entry.kind === "other" || entry.to === "outside" || entry.to === "nothing" ? "shut" : ""}`,
            role: "treeitem",
            "aria-level": level,
            "aria-setsize": size,
            "aria-posinset": index,
            "aria-expanded": isFolder ? String(unfolded) : null,
            "aria-selected": String(entry.path === open),
            tabindex: entry.path === this.at ? "0" : "-1",
            "data-path": entry.path,
            "data-key": entry.path,
            "data-level": Math.min(level, 12),
            title: entry.path,
          },
          ...Array.from({ length: Math.min(level - 1, 11) }, () => h("i", { class: "rule", "aria-hidden": "true" })),
          isFolder ? icon(unfolded ? "down" : "right") : isTanda(entry.name) ? icon("program") : h("span", { class: "icon" }),
          h("span", { class: "name" }, entry.name),
          note ? h("small", {}, note) : null,
          wrong.has(entry.path) ? h("span", { class: "wrong-mark" }, icon("warn"), h("span", { class: "unseen" }, t.problems)) : null,
          changed.has(entry.path) ? h("span", { class: "dot" }, h("span", { class: "unseen" }, t.unsavedMark)) : null,
          more ? h("small", {}, t.moreEntries(app.host.about.limits.listEntries)) : null,
        );
      }),
      rows.length ? null : h("p", { class: "empty" }, t.emptyFolder),
    );
  }
  private rows() {
    const all: { entry: Entry; level: number; open: boolean; more: boolean; size: number; index: number }[] = [];
    const walk = (path: Path, level: number) => {
      const folder = this.folders.get(path);
      folder?.entries.forEach((entry, i) => {
        const open = this.opened.has(entry.path);
        all.push({ entry, level, open, more: folder.more && i === folder.entries.length - 1, size: folder.entries.length, index: i + 1 });
        if (open) walk(entry.path, level + 1);
      });
    };
    walk("", 1);
    return all;
  }

  private async load(path: Path) {
    if (this.loading.has(path)) return;
    this.loading.add(path);
    const { folder } = this.app;
    try {
      const answer = await this.app.host.files.list({ path });
      if (this.app.folder?.id === folder?.id) this.folders.set(path, answer);
    } catch (error) {
      this.opened.delete(path);
      this.folders.delete(path);
      if (path === "") this.folders.set("", { entries: [], more: false });
      if ((error as HostError).code !== "E_NOT_FOUND" || path === "") this.app.fail(error);
    } finally {
      this.loading.delete(path);
      this.app.draw();
    }
  }
  touched(path: Path | null) {
    this.found = null;
    if (path === null) for (const one of this.folders.keys()) this.stale.add(one);
    // The folder may be new, and then the one above of it is another one.
    else for (let one = path; ; one = folderOf(one)) {
      this.stale.add(one);
      if (this.folders.has(one) || !one) break;
    }
    this.again();
  }
  private async reload() {
    const all = [...this.stale].filter((path) => this.folders.has(path));
    this.stale.clear();
    await Promise.all(all.map((path) => this.load(path)));
  }
  reset() {
    this.folders.clear();
    this.opened.clear();
    this.opened.add("");
    this.stale.clear();
    this.at = null;
    this.found = null;
    this.drawn = "";
  }

  private pick(path: Path) {
    this.at = path;
    for (const row of this.list.querySelectorAll("[role=treeitem]")) row.setAttribute("tabindex", row.getAttribute("data-path") === path ? "0" : "-1");
    const row = this.rowOf(path);
    row.focus({ preventScroll: true });
    row.scrollIntoView({ block: "nearest" });
  }
  private enter(entry: Entry) {
    if (entry.kind === "folder" || entry.to === "folder") {
      if (this.opened.has(entry.path)) this.opened.delete(entry.path);
      else {
        this.opened.add(entry.path);
        if (!this.folders.has(entry.path)) void this.load(entry.path);
      }
      this.app.draw();
    } else if (entry.kind === "file" || entry.to === "file") {
      void this.app.docs.visit(entry.path);
      this.app.commands.leaveSide();
    } else this.app.layers.notice(`${entry.name}: ${entry.to === "outside" ? this.app.t.linkOutside : entry.to === "nothing" ? this.app.t.linkNothing : this.app.t.otherKind}`, { key: "entry" });
  }
  private typed = "";
  private typedAt = 0;
  private key(event: KeyboardEvent) {
    if (event.ctrlKey || event.metaKey || event.altKey || this.at === null) return;
    const rows = this.rows();
    const at = rows.findIndex(({ entry }) => entry.path === this.at);
    if (at < 0) return;
    const { entry, open, level } = rows[at];
    const isFolder = entry.kind === "folder" || entry.to === "folder";
    const to = (i: number) => rows[i] && this.pick(rows[i].entry.path);
    if (event.key === "ArrowDown") to(at + 1);
    else if (event.key === "ArrowUp") to(at - 1);
    else if (event.key === "Home") to(0);
    else if (event.key === "End") to(rows.length - 1);
    else if (event.key === "ArrowRight" && isFolder) open ? rows[at + 1]?.level > level && to(at + 1) : this.enter(entry);
    else if (event.key === "ArrowLeft") isFolder && open ? this.enter(entry) : level > 1 && this.pick(folderOf(entry.path));
    else if (event.key === "Enter" || event.key === " ") this.enter(entry);
    else if (event.key === "F2") void this.rename(entry);
    else if (event.key === "Delete") void this.remove(entry);
    else if (event.key === "ContextMenu" || (event.key === "F10" && event.shiftKey)) this.menu(entry, this.rowOf(entry.path));
    else if (event.key.length === 1) {
      this.typed = event.timeStamp - this.typedAt < 700 ? this.typed + event.key : event.key;
      this.typedAt = event.timeStamp;
      const from = this.typed.length > 1 ? at : at + 1;
      const next = [...rows.keys()].map((i) => (i + from) % rows.length).find((i) => rows[i].entry.name.toLowerCase().startsWith(this.typed.toLowerCase()));
      if (next !== undefined) to(next);
    } else return;
    event.preventDefault();
    event.stopPropagation();
  }
  focus() {
    const row = this.list.querySelector<HTMLElement>("[tabindex='0']");
    (row ?? this.head.querySelector("button"))?.focus();
  }
  async reveal(path: Path) {
    for (let at = folderOf(path); at; at = folderOf(at)) {
      this.opened.add(at);
      if (!this.folders.has(at)) await this.load(at);
    }
    this.at = path;
    this.app.draw();
  }

  private menu(entry: Entry | null, at: HTMLElement | { x: number; y: number }) {
    const { app } = this;
    const { t } = app;
    const isFolder = entry && (entry.kind === "folder" || entry.to === "folder");
    const inside = entry ? (isFolder ? entry.path : folderOf(entry.path)) : "";
    const some = (there: unknown, item: Item) => (there ? [item] : []);
    app.layers.menu(at, entry?.name ?? app.folder?.name ?? "", [
      [
        ...some(app.can("files.create"), { text: t.newFile, icon: "file", run: () => void this.make("file", inside) }),
        ...some(app.can("files.create"), { text: t.newFolder, icon: "folder", run: () => void this.make("folder", inside) }),
        ...some(app.can("terminal.open"), { text: t.terminalHere, icon: "terminal", run: () => void app.terminals.make(inside) }),
      ],
      [
        ...some(entry && app.can("files.rename"), { text: t.rename, keys: "F2", run: () => void this.rename(entry!) }),
        ...some(entry && app.can("files.remove"), { text: t.remove, keys: app.commands.keyName("Delete"), danger: true, run: () => void this.remove(entry!) }),
      ],
      [{ text: t.refresh, icon: "reload", run: () => this.touched(null) }],
    ]);
  }

  private async name(title: string, label: string, value: string, button: string, select?: [number, number]) {
    const { t } = this.app;
    const input = h("input", { type: "text", value, spellcheck: "false", autocomplete: "off", class: "code", "aria-describedby": "path-hint" });
    if (select) queueMicrotask(() => queueMicrotask(() => input.setSelectionRange(...select)));
    return this.app.layers.ask<string | null>({
      title,
      body: [h("label", {}, label, input), h("p", { class: "soft", id: "path-hint" }, t.pathHint)],
      choices: [
        { text: button, value: "", look: "main" },
        { text: t.cancel, value: null },
      ],
      no: null,
      read: () => input.value.trim().replaceAll("\\", "/").replace(/^\/+|\/+$/g, "") || null,
    });
  }
  /** Asks for the name, and opens a new file. */
  async make(kind: "file" | "folder", inside: Path = this.at !== null && this.opened.has(this.at) ? this.at : folderOf(this.at ?? "")) {
    const { app } = this;
    const { t } = app;
    const start = inside ? `${inside}/` : "";
    const path = await this.name(kind === "file" ? t.newFile : t.newFolder, kind === "file" ? t.newFileName : t.newFolderName, start, t.create, [start.length, start.length]);
    if (!path) return;
    try {
      await app.host.files.create({ path, kind });
      this.touched(folderOf(path));
      if (kind === "folder") this.opened.add(path);
      await this.reveal(path);
      if (kind === "file") await app.docs.open(path);
    } catch (error) {
      app.fail(error, `${path}:`);
    }
  }
  private async rename(entry: Entry) {
    const { app } = this;
    if (!app.can("files.rename")) return;
    const { path: from, name } = entry;
    const start = from.length - name.length;
    const dot = entry.kind === "file" && name.lastIndexOf(".") > 0 ? start + name.lastIndexOf(".") : from.length;
    const to = await this.name(app.t.rename, app.t.newName, from, app.t.rename, [start, dot]);
    if (!to || to === from) return;
    try {
      await app.docs.settled(from);
      await app.host.files.rename({ from, to });
      app.docs.renamed(from, to);
      for (const path of [...this.folders.keys()]) if (path === from || path.startsWith(`${from}/`)) this.folders.delete(path);
      if (this.opened.delete(from)) (this.opened.add(to), void this.load(to));
      this.touched(folderOf(from));
      this.touched(folderOf(to));
      await this.reveal(to);
    } catch (error) {
      app.fail(error, `${to}:`);
    }
  }
  private async remove(entry: Entry) {
    const { app } = this;
    const { t } = app;
    if (!app.can("files.remove")) return;
    const ask = (note: string, yes: string) =>
      app.layers.ask({
        title: t.removeAsk(entry.name),
        body: [note],
        choices: [
          { text: t.cancel, value: false },
          { text: yes, value: true, look: "danger" },
        ],
        no: false,
        focus: false,
      });
    if (!(await ask(t.removeNote, t.remove))) return;
    try {
      await app.docs.settled(entry.path);
      let answer: { restore: string | null };
      try {
        answer = await app.host.files.remove({ path: entry.path });
      } catch (error) {
        if ((error as HostError).code !== "E_TOO_LARGE" || !(await ask(t.removeForever, t.removeForeverYes))) throw error;
        answer = await app.host.files.remove({ path: entry.path, forever: true });
      }
      const { restore } = answer;
      app.docs.removed(entry.path);
      const rows = this.rows();
      const at = rows.findIndex((row) => row.entry.path === entry.path);
      this.at = (rows[at + 1] ?? rows[at - 1])?.entry.path ?? null;
      this.folders.delete(entry.path);
      this.touched(folderOf(entry.path));
      const back = async () => {
        try {
          const { path } = await app.host.files.restore({ restore: restore! });
          this.touched(folderOf(path));
          app.docs.others(app.docs.all.map((doc) => doc.path));
          app.layers.notice(t.broughtBack(nameOf(path)), { key: "removed" });
          await this.reveal(path);
        } catch (error) {
          app.fail(error, `${entry.path}:`);
        }
      };
      app.layers.notice(t.removed(entry.name), { key: "removed", actions: restore && app.can("files.restore") ? [{ text: t.bringBack, run: () => void back() }] : [] });
    } catch (error) {
      app.fail(error, `${entry.path}:`);
    }
  }

  allFiles() {
    if (this.found) return this.found;
    const paths: Path[] = [];
    const walk = async () => {
      const { folder } = this.app;
      let next: Path[] = [""];
      while (next.length && paths.length < FILES && !this.app.disposed && this.app.folder?.id === folder?.id) {
        const now = next.splice(0, 16);
        const lists = await Promise.all(now.map((path) => this.app.host.files.list({ path }).then(({ entries }) => entries, () => [])));
        for (const entry of lists.flat()) {
          if (entry.quiet) continue;
          if (entry.kind === "folder") next.push(entry.path);
          else if (entry.kind === "file" || entry.to === "file") paths.push(entry.path);
        }
      }
    };
    return (this.found = { paths, done: walk() });
  }
}

// ---- Search

const LINES = 1000;

class Search {
  readonly element = h("form", { class: "search", role: "search", on: { submit: (event) => (event.preventDefault(), this.start.now(), void 0) } });
  private readonly input = h("input", { type: "text", spellcheck: "false", autocomplete: "off", class: "code" });
  private readonly include = h("input", { type: "text", spellcheck: "false", autocomplete: "off", class: "code" });
  private readonly exclude = h("input", { type: "text", spellcheck: "false", autocomplete: "off", class: "code" });
  private readonly state = h("p", { class: "search-state", role: "status" });
  private readonly list = h("div", { class: "hits" });
  private options = { case: false, word: false, regex: false, ignored: false };
  private going: AbortController | null = null;
  private groups = new Map<Path, HTMLElement>();
  private lines = 0;
  private number = 0;
  private language = "";
  private more = false;
  private readonly start = later(250, () => void this.run());

  constructor(private readonly app: App) {
    for (const input of [this.input, this.include, this.exclude]) input.addEventListener("input", () => this.start());
    app.listen("search.found", ({ tag, found }) => tag === this.tag && this.add(found));
    app.onEnd(() => (this.start.stop(), this.going?.abort()));
    arrows(this.list, "button", "down");
  }
  private tag = "";

  draw() {
    const { t, language } = this.app;
    if (language === this.language) return;
    this.language = language;
    const box = (name: keyof typeof this.options, text: string) => {
      const input = h("input", { type: "checkbox", on: { change: () => ((this.options[name] = input.checked), this.start()) } });
      input.checked = this.options[name];
      return h("label", { class: "check" }, input, text);
    };
    const place = h("details", {}, h("summary", {}, t.where.replace(/\s*\(.*/, "…")), h("label", {}, t.where, this.include), h("label", {}, t.notWhere, this.exclude), box("ignored", t.hidden));
    this.element.replaceChildren(h("label", {}, t.searchIn, this.input), h("div", { class: "checks" }, box("case", t.matchCase), box("word", t.wholeWord), box("regex", t.regex)), place, this.state, this.list);
    if (!this.input.value) this.state.textContent = t.searchHint;
    else this.start();
  }
  focus() {
    const { doc } = this.app.docs;
    const { main } = doc?.state.selection ?? {};
    const text = main && !main.empty ? doc!.state.sliceDoc(main.from, main.to) : "";
    if (text && !text.includes("\n") && text !== this.input.value) ((this.input.value = text), this.start());
    this.input.focus();
    this.input.select();
  }
  reset() {
    this.going?.abort();
    this.start.stop();
    this.input.value = "";
    this.groups.clear();
    this.list.replaceChildren();
    this.language = "";
  }

  private async run() {
    const { app } = this;
    const { t } = app;
    this.going?.abort();
    this.groups.clear();
    this.lines = 0;
    this.more = false;
    this.list.replaceChildren();
    const text = this.input.value;
    if (!text || !app.folder) return void (this.state.textContent = t.searchHint);
    const own = (this.going = new AbortController());
    this.tag = `${app.id}-s${++this.number}`;
    this.state.textContent = t.searching;
    const globs = (input: HTMLInputElement) => input.value.split(",").map((glob) => glob.trim()).filter(Boolean);
    try {
      const { files, hits, more } = await app.host.search.run({ tag: this.tag, text, ...this.options, include: globs(this.include), exclude: globs(this.exclude) }, { signal: own.signal });
      if (this.going !== own) return;
      this.state.textContent = hits ? `${t.found(hits, files)}${more || this.more ? `. ${t.foundMore}` : ""}` : t.notFound;
    } catch (error) {
      if (this.going !== own) return;
      const { code, data } = error as HostError;
      if (code !== "E_CANCELLED") this.state.textContent = data?.reason === "pattern" ? t.wrongPattern : app.errorText(error);
    }
  }
  private add(found: Found[]) {
    for (const { path, line, text, marks } of found) {
      if (this.lines++ >= LINES) return void (this.more = true);
      let group = this.groups.get(path);
      if (!group) {
        group = h("div", { class: "hit-lines" });
        this.groups.set(path, group);
        const folder = folderOf(path);
        this.list.append(h("section", { "aria-label": path }, h("h3", { title: path }, nameOf(path), folder ? h("small", {}, folder) : null), group));
      }
      // The first hit has to be seen, also in a long line.
      const first = Math.min(marks[0]?.[0] ?? 0, text.length);
      const cut = first - (text.length - text.trimStart().length) > 16 ? first - 10 : 0;
      const from = cut || text.length - text.trimStart().length;
      const shown = text.slice(from, from + 200);
      const places = marks.map(([a, b]): [number, number] => [a - from, Math.min(b - from, shown.length)]).filter(([a, b]) => a >= 0 && b > a);
      const [column, end] = marks[0] ?? [0, 0];
      const go = () => {
        void this.app.docs.visit(path, { line, column: column + 1, end: end + 1 });
        this.app.commands.leaveSide();
      };
      group.append(h("button", { on: { click: go } }, h("span", { class: "number" }, line), h("code", {}, cut ? "…" : "", ...painted(shown, [], places, "hit"))));
    }
  }
}

// ---- Outline

/** Kinds of the protocol: 5, 10 and 23 are types, 12 is a function, 6 a test, 14 a constant, 13 a variable */
const signs: Record<number, string> = { 5: "T", 10: "T", 23: "T", 12: "ƒ", 6: "✓", 14: "=", 13: "=", 8: "·", 22: "·" };

class Outline {
  readonly element = h("div", { class: "outline" });
  private drawn: unknown[] = [];

  constructor(private readonly app: App) {
    arrows(this.element, "button", "down");
  }
  draw() {
    const { app } = this;
    const doc = app.docs.program;
    const all = doc && app.server.symbols.get(doc.path);
    const now = [app.language, doc?.path, all];
    if (now.every((one, i) => one === this.drawn[i]) && this.drawn.length) return;
    this.drawn = now;
    if (!doc || !all?.length) return fill(this.element, h("p", { class: "empty" }, app.t.outlineEmpty));
    const row = (symbol: Symbol, level: number): HTMLElement =>
      h(
        "li",
        {},
        h(
          "button",
          {
            "data-key": `${symbol.name}-${level}`,
            on: {
              click: () => {
                void app.docs.visit(doc.path, { line: symbol.selectionRange.start.line + 1, column: symbol.selectionRange.start.character + 1 });
                app.commands.leaveSide();
              },
            },
          },
          h("span", { class: "sign", "aria-hidden": "true" }, signs[symbol.kind] ?? "·"),
          h("span", { class: "name" }, symbol.name),
          symbol.detail ? h("small", {}, symbol.detail) : null,
        ),
        symbol.children?.length ? h("ul", {}, ...symbol.children.map((child) => row(child, level + 1))) : null,
      );
    fill(this.element, h("ul", { "aria-label": app.t.outline }, ...all.map((symbol) => row(symbol, 0))));
  }
  focus() {
    (this.element.querySelector("button") ?? this.app.frame.querySelector<HTMLElement>("#side-outline"))?.focus();
  }
}
