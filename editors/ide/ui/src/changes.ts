// The differences of all files, side by side: what a plan would do, what a run did, what was taken back. From a plan one can write only some files.
import type { App } from "./app.ts";
import { brace, fill, h, icon, nameOf } from "./dom.ts";
import { type Hunk, hunks, patched, type Row, rows } from "./diff.ts";
import type { Change, HostError, Path, Version } from "./host";
import { colors } from "./languages.ts";
import { painted } from "./rich.ts";

export interface Shown {
  how: "plan" | "run" | "undo" | "chosen";
  /** Of the program, "" when there is none */
  path: Path;
  /** What the program was */
  text: string;
  changes: Change[];
}
/** What was on the disk before some files of a plan were written */
interface Back {
  path: Path;
  text: string | null;
  mark: boolean;
  /** What we wrote; null: we removed it */
  version: Version | null;
}

const FIRST = 400;

export class Changes {
  readonly element = h("div", { class: "view changes" });
  shown: Shown | null = null;
  private chosen = new Set<Change>();
  private readonly closed = new Set<Change>();
  private readonly length = new Map<Change, number>();
  private back: Back[] = [];
  private busy = false;
  private stale = false;

  constructor(private readonly app: App) {
    app.onDraw(() => {
      if (app.docs.current?.kind === "changes" && this.stale !== this.isOld()) this.render();
    });
    app.onLanguage(() => this.render());
  }
  get path() {
    return this.shown?.path ?? "";
  }
  /** The program is another one than at the time of the plan. */
  private isOld() {
    if (this.shown?.how !== "plan") return false;
    const doc = this.app.docs.find(this.shown.path);
    return Boolean(doc && doc.state.doc.toString() !== this.shown.text);
  }

  /** `front`: also when another file is on the screen */
  show(shown: Shown, front = true) {
    this.shown = shown;
    this.chosen = new Set(shown.changes);
    this.closed.clear();
    this.length.clear();
    if (shown.how !== "chosen") this.back = [];
    // Nobody reads hundreds of files at once, and so they open one by one.
    shown.changes.slice(30).forEach((change) => this.closed.add(change));
    this.render();
    if (front) this.app.docs.show(this.app.docs.kind("changes"));
  }
  /** After a run, the plan before it says nothing any more. */
  old() {
    const tab = this.app.docs.tabs.find((tab) => tab.kind === "changes");
    const result = this.app.programs.result;
    if (tab && result?.changes?.length) this.show({ how: "run", path: result.path, text: "", changes: result.changes }, this.app.docs.current === tab);
    else if (tab) void this.app.docs.close(tab);
  }

  /** Every change can be made from its differences. */
  private get canChoose() {
    return this.app.can("files.write", "files.read") && this.shown!.changes.every(({ diff }) => diff);
  }

  private render() {
    const { app, shown } = this;
    if (!shown) return;
    const { t } = app;
    this.stale = this.isOld();
    const plan = shown.how === "plan";
    const choose = plan && this.canChoose;
    const { changes } = shown;
    const sum = (what: "added" | "removed") => changes.filter((change) => !plan || this.chosen.has(change)).reduce((n, change) => n + change[what], 0);
    const all = this.chosen.size === changes.length;
    const title = { plan: t.changesPlan, run: t.changesRun, undo: t.changesUndo, chosen: t.changesChosen }[shown.how];

    const list = h(
      "ul",
      { class: "gather-files", "aria-label": t.fileCount(changes.length) },
      ...changes.map((change, i) =>
        h(
          "li",
          { class: choose && !this.chosen.has(change) ? "off" : "" },
          choose
            ? h("input", {
                type: "checkbox",
                "aria-label": t.chooseFile(change.path),
                "data-key": `choose-${i}`,
                on: { change: () => (this.chosen.delete(change) || this.chosen.add(change), this.render()) },
              })
            : null,
          h("button", { class: "link", "data-key": `to-${i}`, title: change.path, on: { click: () => this.go(change) } }, nameOf(change.path)),
          kind(app, change),
          counts(app, change),
        ),
      ),
    );
    if (choose) list.querySelectorAll("input").forEach((box, i) => (box.checked = this.chosen.has(changes[i])));

    const actions = h("div", { class: "gather-actions" });
    if (plan && this.stale) {
      actions.append(h("p", { class: "aside" }, icon("warn"), t.oldPlan), h("button", { class: "button main", "data-first": true, "data-key": "again", on: { click: () => void app.programs.start("plan") } }, t.planAgain));
    } else if (plan) {
      const run = all && app.can("program.run");
      actions.append(
        h(
          "button",
          { class: "button main", "data-first": true, "data-key": "do", disabled: this.busy || !this.chosen.size || (!all && !choose), on: { click: () => void (run ? app.programs.start("run") : this.write()) } },
          run ? icon("run") : null,
          run ? t.runAll : t.writeChosen(this.chosen.size),
        ),
        h("p", {}, !this.chosen.size ? t.chooseNone : run ? t.runNote : t.chosenNote),
      );
      if (!choose) actions.append(h("p", { class: "soft" }, t.cannotChoose));
    } else if (shown.how === "run" && app.can("program.undo")) {
      actions.append(h("button", { class: "button", "data-first": true, "data-key": "undo", on: { click: () => void app.programs.undo() } }, icon("undo"), t.undo));
    } else if (shown.how === "chosen" && this.back.length) {
      actions.append(h("button", { class: "button", "data-first": true, "data-key": "undo", disabled: this.busy, on: { click: () => void this.takeBack() } }, icon("undo"), t.undoChosen));
    }

    fill(
      this.element,
      h(
        "header",
        { class: "gather" },
        list,
        brace(),
        h(
          "div",
          { class: "gather-one" },
          h("h2", { tabindex: "-1", "data-first": actions.childElementCount ? null : true }, title),
          h("p", { class: "sum" }, plan && !all ? t.chosenCount(this.chosen.size, changes.length) : t.fileCount(changes.length), " ", ...signs(app, sum("added"), sum("removed"))),
          actions,
        ),
      ),
      ...changes.map((change, i) => this.file(change, i)),
    );
  }

  private go(change: Change) {
    if (this.closed.delete(change)) this.render();
    const at = this.shown!.changes.indexOf(change);
    const head = this.element.querySelector<HTMLElement>(`[data-key="file-${at}"]`);
    head?.scrollIntoView({ block: "start" });
    head?.focus();
  }

  private file(change: Change, i: number) {
    const { app } = this;
    const { t } = app;
    const open = !this.closed.has(change);
    const toggle = () => (this.closed.delete(change) || this.closed.add(change), this.render());
    const dim = this.shown!.how === "plan" && !this.chosen.has(change);
    return h(
      "section",
      { class: `file ${dim ? "off" : ""}`, "aria-label": change.path },
      h(
        "header",
        {},
        h("button", { class: "file-name", "aria-expanded": String(open), "data-key": `file-${i}`, on: { click: toggle } }, icon(open ? "down" : "right"), h("span", {}, change.path)),
        change.from ? h("small", {}, t.movedFrom(change.from)) : null,
        kind(app, change),
        counts(app, change),
        change.kind !== "delete" && this.shown!.how !== "plan" ? h("button", { class: "link", "data-key": `open-${i}`, on: { click: () => void app.docs.visit(change.path) } }, t.openFile) : null,
      ),
      open ? this.sides(change) : null,
    );
  }

  private sides(change: Change) {
    const { t } = this.app;
    if (change.diff === null) return h("p", { class: "empty" }, t.tooLarge);
    if (!change.diff) return h("p", { class: "empty" }, t.notText);
    const limit = this.length.get(change) ?? FIRST;
    const { table, more } = twoSides(this.app, hunks(change.diff), change.path, [t.before, t.after], limit);
    return h(
      "div",
      {},
      table,
      more
        ? h("button", { class: "link more", "data-key": `more-${change.path}`, on: { click: () => (this.length.set(change, limit + 2000), this.render()) } }, t.moreLines(more))
        : null,
    );
  }

  // ---- Only some files

  /** Looks at all of them first, and writes only when every one is still as in the plan. When one cannot be written, those before it are put back. */
  private async write() {
    const { app } = this;
    const { t } = app;
    const { files } = app.host;
    const chosen = this.shown!.changes.filter((change) => this.chosen.has(change));
    const { path } = this.shown!;
    this.busy = true;
    this.render();
    const back: Back[] = [];
    const seen = (error: unknown) => ["E_CHANGED", "E_EXISTS", "E_NOT_FOUND"].includes((error as HostError).code);
    try {
      const steps: (() => Promise<void>)[] = [];
      for (const change of chosen) {
        const parts = hunks(change.diff!);
        const source = change.kind === "create" ? null : await files.read({ path: change.from ?? change.path });
        const after = change.kind === "delete" ? null : patched(source?.text ?? "", parts);
        if (change.kind !== "delete" && after === null) return this.changedSince();
        if (change.kind === "delete" && source && patched(source.text, parts) !== "") return this.changedSince();
        const target = change.path;
        steps.push(async () => {
          if (after !== null) {
            const same = source && source.path === target;
            const { version } = await files.write({ path: target, text: after, mark: source?.mark ?? false, version: same ? source.version : null });
            back.unshift({ path: target, text: same ? source.text : null, mark: source?.mark ?? false, version });
          }
          if (source && (after === null || source.path !== target)) {
            // Between the reading and now it may be another one.
            if ((await files.read({ path: source.path })).version !== source.version) throw Object.assign(new Error("changed"), { code: "E_CHANGED" });
            await files.remove({ path: source.path });
            back.unshift({ path: source.path, text: source.text, mark: source.mark, version: null });
          }
        });
      }
      for (const step of steps) await step();
      this.busy = false;
      this.back = back;
      app.layers.notice(t.chosenWritten(chosen.length), { key: "chosen" });
      this.look(back);
      this.show({ how: "chosen", path, text: "", changes: chosen });
    } catch (error) {
      await this.put(back).catch((again) => app.fail(again));
      this.look(back);
      if (seen(error)) this.changedSince();
      else app.fail(error);
    } finally {
      this.busy = false;
      this.render();
    }
  }
  private changedSince() {
    this.app.layers.notice(this.app.t.chosenStale, { bad: true, key: "chosen" });
  }
  private look(back: Back[]) {
    // The engine tells only what others wrote, and this was us.
    this.app.docs.others(back.map(({ path }) => path));
    this.app.side.touched(null);
  }
  private async put(back: Back[]) {
    const { files } = this.app.host;
    for (const { path, text, mark, version } of back) {
      if (text !== null) await files.write({ path, text, mark, version });
      else if ((await files.read({ path })).version === version) await files.remove({ path });
      else throw Object.assign(new Error("changed"), { code: "E_CHANGED" });
    }
  }
  private async takeBack() {
    const { app, back } = this;
    this.busy = true;
    this.render();
    try {
      for (const { path, version } of back) {
        const now = await app.host.files.read({ path }).then((file) => file.version, (error) => (error.code === "E_NOT_FOUND" ? null : Promise.reject(error)));
        if (now !== version) return void app.layers.notice(app.t.undoChanged, { bad: true, key: "chosen" });
      }
      await this.put(back);
      this.back = [];
      app.layers.notice(app.t.chosenUndone(this.shown!.changes.length), { key: "chosen" });
      const tab = app.docs.tabs.find((tab) => tab.kind === "changes");
      if (tab) void app.docs.close(tab);
    } catch (error) {
      app.fail(error);
    } finally {
      this.busy = false;
      this.look(back);
      this.render();
    }
  }
  clear() {
    this.shown = null;
    this.back = [];
    this.element.replaceChildren();
  }
}

const kind = (app: App, change: Change) => h("span", { class: `kind ${change.kind}` }, app.t.kinds[change.kind]);
const signs = (app: App, added: number, removed: number) => [
  h("span", { class: "plus" }, h("span", { "aria-hidden": "true" }, `+${added}`), h("span", { class: "unseen" }, `${app.t.added(added)}, `)),
  " ",
  h("span", { class: "minus" }, h("span", { "aria-hidden": "true" }, `−${removed}`), h("span", { class: "unseen" }, app.t.removedLines(removed))),
];
const counts = (app: App, { added, removed }: Change) => h("span", { class: "counts" }, ...signs(app, added, removed));

/** Before on the left, after on the right. On a small screen the style puts one below the other. */
export function twoSides(app: App, all: Hunk[], path: Path, heads: [string, string], limit: number) {
  const { t } = app;
  const table = h("div", { class: "sides", role: "table", "aria-label": t.diffOf(path) });
  table.append(h("div", { class: "side-heads", role: "row" }, h("span", { role: "columnheader" }, heads[0]), h("span", { role: "columnheader" }, heads[1])));
  let left = limit;
  let more = 0;
  all.forEach((hunk, i) => {
    const lines = rows(hunk);
    more += Math.max(0, lines.length - left);
    const part = lines.slice(0, Math.max(0, left));
    left -= part.length;
    if (!part.length) return;
    if (i) table.append(h("div", { class: "skipped", role: "row" }, h("span", { role: "cell" }, h("span", { class: "unseen" }, t.equalLines), h("i", { "aria-hidden": "true" }))));
    const inks = { old: ink(part, "old", path), now: ink(part, "now", path) };
    part.forEach((row, n) => {
      const half = (which: "old" | "now") => {
        const line = row[which];
        if (!line) return h("div", { class: `half ${which} none`, role: "cell" });
        const changed = "gone" in line ? line.gone : line.came;
        const sign = !changed ? " " : which === "old" ? "−" : "+";
        return h(
          "div",
          { class: `half ${which} ${changed ? "changed" : "same"}`, role: "cell" },
          h("span", { class: "number" }, line.number),
          h("span", { class: "sign" }, sign),
          h("code", {}, ...painted(line.text, inks[which][n], line.marks)),
        );
      };
      table.append(h("div", { class: "pair", role: "row" }, half("old"), half("now")));
    });
  });
  return { table, more };
}
/** The colors of one side. A piece of a file is read from its first line, so a text of many lines that began before it may have wrong ones. */
function ink(part: Row[], which: "old" | "now", path: Path) {
  const texts = part.map((row) => row[which]?.text ?? null);
  const all = colors(texts.map((text) => text ?? "").join("\n"), path);
  let at = 0;
  let i = 0;
  return texts.map((text) => {
    const own: [number, number, string][] = [];
    const end = at + (text ?? "").length;
    while (i < all.length && all[i][1] <= at) i++;
    for (let n = i; n < all.length && all[n][0] < end; n++) own.push([Math.max(0, all[n][0] - at), Math.min(end, all[n][1]) - at, all[n][2]]);
    at = end + 1;
    return own;
  });
}
