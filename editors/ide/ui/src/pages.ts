// The pages that stand in the place of the editor: the first screen with the examples, the settings, and two versions of one file. And the tour.
import { Chunk } from "@codemirror/merge";
import { Text } from "@codemirror/state";
import type { App } from "./app.ts";
import { arrows, brace, fill, h, icon, mark, nameOf } from "./dom.ts";
import { type Hunk } from "./diff.ts";
import { type Example, examples } from "./examples.ts";
import { AI_PROVIDER_DEFAULTS, CODE_FONT_LIST, UI_FONT_LIST, codeFontStack, uiFontStack } from "./fonts.ts";
import type { AiProvider, Folder, HostError, Permission, Settings } from "./host";
import { colors } from "./languages.ts";
import { painted } from "./rich.ts";
import { twoSides } from "./changes.ts";
import { want } from "./programs.ts";

// ---- First screen

export class Welcome {
  readonly element = h("div", { class: "view welcome" });
  private recent: Folder[] = [];
  private example: Example["id"] = "prices";
  private last = "";

  constructor(private readonly app: App) {
    app.onDraw(() => {
      if (!this.element.hidden) this.draw();
    });
  }
  async read() {
    if (!this.app.can("folder.recent")) return;
    this.recent = await this.app.host.folder.recent({}).then(({ folders }) => folders, () => []);
    this.app.draw();
  }

  private draw() {
    const { app } = this;
    const { t, folder } = app;
    const recent = this.recent.filter(({ id }) => id !== folder?.id).slice(0, 5);
    const key = JSON.stringify([app.language, app.ready, folder, recent, this.example, app.ended, app.host.about.methods.length]);
    if (key === this.last) return;
    this.last = key;
    if (!app.ready) return fill(this.element);
    const { id, files } = examples[app.language].find((one) => one.id === this.example)!;
    const [[path, program], ...data] = files;
    const row = (command: string, text: string, note: string, run: () => unknown, image: "folder" | "plus" | "tour") =>
      h("button", { class: "begin", "data-key": command, "data-first": command === "folder" ? true : null, on: { click: () => void run() } }, icon(image), h("span", {}, h("strong", {}, text), note ? h("small", {}, note) : null), command === "tour" ? null : h("kbd", {}, app.commands.keysOf(command)));
    const list = h(
      "div",
      { class: "example-list", role: "tablist", "aria-label": t.examples, "aria-orientation": "vertical" },
      ...examples[app.language].map((one) => {
        const { title, text } = t.exampleList[one.id];
        return h(
          "button",
          {
            role: "tab",
            id: `example-${one.id}`,
            "aria-selected": String(one.id === id),
            "aria-controls": "example",
            tabindex: one.id === id ? "0" : "-1",
            "data-key": `example-${one.id}`,
            on: { click: () => ((this.example = one.id), this.draw()) },
          },
          h("strong", {}, title),
          h("small", {}, text),
        );
      }),
    );
    arrows(list, "button", "down", (tab) => tab.click());
    const add = folder ? app.can("files.write", "files.read") : !app.ended;
    fill(
      this.element,
      h(
        "div",
        { class: "opening" },
        h("div", { class: "opening-text" }, mark(), h("h1", {}, t.welcome), h("p", {}, t.welcomeText)),
        h(
          "div",
          { class: "begins" },
          app.ended ? null : row("folder", folder ? t.otherFolder : t.openFolder, "", () => app.commands.choose(), "folder"),
          folder && app.can("files.create") ? row("new", t.newProgram, t.newProgramText, () => this.fresh(), "plus") : null,
          row("tour", t.tour, t.tourText, () => app.commands.tour(), "tour"),
          recent.length && app.can("folder.reopen")
            ? h(
                "div",
                { class: "recent" },
                h("h2", {}, t.recentFolders),
                h("ul", {}, ...recent.map((one) => h("li", {}, h("button", { class: "link", "data-key": one.id, on: { click: () => void app.commands.choose(one.id) } }, one.name), h("small", {}, one.place)))),
              )
            : null,
        ),
      ),
      h(
        "section",
        { class: "examples", "aria-label": t.examples },
        h("h2", {}, t.examples),
        h("div", { class: "example-frame" }, list, brace(),
          h(
            "div",
            { class: "example", role: "tabpanel", id: "example", "aria-labelledby": `example-${id}` },
            h("p", { class: "example-files" }, h("strong", {}, path), h("span", {}, `${t.exampleWrites} ${data.map(([file]) => nameOf(file)).join(", ")}`)),
            h("pre", { tabindex: "0", "aria-label": path }, h("code", {}, ...painted(program, colors(program, path)))),
            add ? h("div", { class: "example-do" }, h("button", { class: "button main", "data-key": "add", on: { click: () => void this.add(files) } }, folder ? t.exampleAdd : t.exampleChoose), h("p", { class: "soft" }, folder ? t.exampleNote : t.exampleNeeds)) : null,
          ),
        ),
      ),
    );
  }

  private async fresh() {
    const { app } = this;
    const { t } = app;
    const start = app.language === "es" ? "programa" : "program";
    const input = h("input", { type: "text", value: start, spellcheck: "false", autocomplete: "off", class: "code" });
    const name = await app.layers.ask<string | null>({
      title: t.newProgram,
      body: [h("label", {}, t.newFileName, input)],
      choices: [
        { text: t.create, value: "", look: "main" },
        { text: t.cancel, value: null },
      ],
      no: null,
      read: () => input.value.trim().replace(/(\.tanda)?$/, ".tanda").replace(/^\.tanda$/, "") || null,
    });
    if (!name) return;
    try {
      await app.host.files.create({ path: name, kind: "file" });
      app.side.touched(null);
      await app.docs.open(name);
    } catch (error) {
      app.fail(error, `${name}:`);
    }
  }
  private async add(files: Example["files"]) {
    const { app } = this;
    if (!app.folder && !(await app.commands.choose())) return;
    if (!app.folder || !app.can("files.write", "files.read")) return;
    const [[program]] = files;
    try {
      // The data first, so that the program is there only when all of the rest is.
      let there = false;
      for (const [path, text] of [...files].reverse()) {
        await app.host.files.write({ path, text, version: null }).catch((error: HostError) => {
          if (error.code !== "E_EXISTS" && error.code !== "E_CHANGED") throw error;
          there = true;
        });
      }
      app.side.touched(null);
      await app.docs.open(program);
      if (there) app.layers.notice(app.t.exampleThere(program.split("/")[0]), { key: "example" });
      await app.side.reveal(program);
    } catch (error) {
      app.fail(error);
    }
  }
}

// ---- Settings

export class SettingsPage {
  readonly element = h("div", { class: "view settings" });
  private allowed: (Permission & { id: string })[] = [];
  private hasAiKey = false;
  private aiTestResult: { ok: boolean; message: string } | null = null;
  private aiTesting = false;
  private last = "";

  constructor(private readonly app: App) {
    app.onDraw(() => {
      if (app.docs.current?.kind === "settings") this.draw();
      else this.last = "";
    });
  }
  /** What the folder allows may have changed since the page was open. */
  private async read() {
    const { app } = this;
    if (app.folder && app.can("permissions.list")) {
      const { permissions } = await app.host.permissions.list({}).catch(() => ({ permissions: [] }));
      this.allowed = permissions;
    }
    if (app.can("ai.status")) {
      const status = await app.host.ai.status({}).catch(() => null);
      if (status) this.hasAiKey = status.hasKey;
    }
    if (this.last) this.draw();
  }
  private async set(settings: Partial<Settings>) {
    const { app } = this;
    try {
      app.settings = (await app.host.settings.set({ settings })).settings;
      await app.setLanguage();
    } catch (error) {
      app.fail(error);
    }
    // A value that was not kept has to go from its field.
    this.last = " ";
    app.draw();
  }
  private async saveAiKey(key: string) {
    const { app } = this;
    if (!app.can("ai.setKey")) return;
    try {
      const res = await app.host.ai.setKey({ key });
      this.hasAiKey = res.hasKey;
      this.aiTestResult = null;
      this.last = " ";
      app.draw();
    } catch (error) {
      app.fail(error);
    }
  }
  private async runAiTest() {
    const { app } = this;
    if (!app.can("ai.test") || this.aiTesting) return;
    this.aiTesting = true;
    this.aiTestResult = null;
    this.last = " ";
    app.draw();
    try {
      this.aiTestResult = await app.host.ai.test({});
    } catch (error) {
      this.aiTestResult = { ok: false, message: app.errorText(error) };
    } finally {
      this.aiTesting = false;
      this.last = " ";
      app.draw();
    }
  }
  private async forget(id?: string) {
    const { app } = this;
    await app.host.permissions.forget(id === undefined ? {} : { id }).catch((error) => app.fail(error));
    await this.read();
  }

  private draw() {
    const { app } = this;
    const { t, settings, folder } = app;
    const key = JSON.stringify([app.language, settings, app.shells, folder, this.allowed, this.hasAiKey, this.aiTesting, this.aiTestResult, app.ended]);
    if (key === this.last) return;
    if (!this.last) queueMicrotask(() => void this.read());
    this.last = key;
    const off = !app.can("settings.set");
    const choice = <Name extends "language" | "theme" | "shell" | "uiFont" | "codeFont" | "aiProvider">(
      name: Name,
      label: string,
      all: [string, string][],
      onPick?: (val: string) => void,
    ) => {
      const select = h(
        "select",
        {
          id: `set-${name}`,
          "data-key": name,
          "data-first": name === "language" ? true : null,
          disabled: off,
          on: { change: () => (onPick ? onPick(select.value) : void this.set({ [name]: select.value })) },
        },
        ...all.map(([value, text]) => h("option", { value }, text)),
      );
      const fallback = name === "uiFont" ? "Inter" : name === "codeFont" ? "JetBrains Mono" : name === "aiProvider" ? "off" : "";
      select.value = (settings[name] as string | undefined) ?? fallback;
      return h("div", { class: "setting" }, h("label", { for: `set-${name}` }, label), select);
    };
    const number = (name: "textSize" | "runSeconds" | "workers", label: string, min: number, max: number, step: number, note: string) => {
      const input = h("input", { type: "number", id: `set-${name}`, "data-key": name, min, max, step, value: settings[name] ?? 1, disabled: off, "aria-describedby": note ? `note-${name}` : null });
      const set = () => {
        const value = Math.min(max, Math.max(min, Math.round(input.valueAsNumber)));
        if (Number.isNaN(value)) input.value = String(settings[name]);
        else if (value !== settings[name]) void this.set({ [name]: value });
        else input.value = String(value);
      };
      input.addEventListener("change", set);
      return h("div", { class: "setting" }, h("label", { for: `set-${name}` }, label), input, note ? h("p", { class: "soft", id: `note-${name}` }, note) : null);
    };
    const toggle = (name: "ligatures" | "blur" | "inlineSuggestions" | "native", label: string, note = "") => {
      const checked = Boolean(settings[name] ?? (name !== "blur" && name !== "native"));
      const input = h("input", {
        type: "checkbox",
        id: `set-${name}`,
        "data-key": name,
        checked,
        disabled: off,
        "aria-describedby": note ? `note-${name}` : null,
        on: { change: () => void this.set({ [name]: input.checked }) },
      });
      return h(
        "div",
        { class: "setting" },
        h("label", { for: `set-${name}`, class: "check" }, input, label),
        note ? h("p", { class: "soft", id: `note-${name}` }, note) : null,
      );
    };
    const textField = (name: "aiModel" | "aiUrl", label: string, placeholder: string) => {
      const input = h("input", {
        type: "text",
        id: `set-${name}`,
        "data-key": name,
        value: settings[name] ?? "",
        placeholder,
        spellcheck: "false",
        autocomplete: "off",
        disabled: off,
        on: { change: () => void this.set({ [name]: input.value.trim() }) },
      });
      return h("div", { class: "setting" }, h("label", { for: `set-${name}` }, label), input);
    };

    const provider = (settings.aiProvider ?? "off") as AiProvider;
    const opacity = settings.opacity ?? 100;
    const opacitySlider = h("input", {
      type: "range",
      id: "set-opacity",
      "data-key": "opacity",
      min: 50,
      max: 100,
      step: 1,
      value: opacity,
      disabled: off,
      on: {
        input: () => {
          const val = Number(opacitySlider.value);
          opacityLabel.textContent = `${val}%`;
          app.frame.parentElement?.style.setProperty("--window-opacity", `${val}%`);
        },
        change: () => void this.set({ opacity: Number(opacitySlider.value) }),
      },
    }) as HTMLInputElement;
    const opacityLabel = h("span", { class: "opacity-val" }, `${opacity}%`);

    const keyInput = h("input", {
      type: "password",
      id: "set-aiKey",
      "data-key": "aiKey",
      placeholder: this.hasAiKey ? "••••••••••••" : t.aiKeyPlaceholder,
      autocomplete: "off",
      disabled: !app.can("ai.setKey"),
    }) as HTMLInputElement;

    const previewEl = h(
      "div",
      { class: "font-preview", "aria-label": t.fontPreview },
      h("small", { class: "preview-ui" }, `${t.fontPreview} — ${settings.uiFont ?? "Inter"} / ${settings.codeFont ?? "JetBrains Mono"}`),
      h("pre", { class: `preview-code ${(settings.ligatures ?? true) ? "ligatures" : ""}` }, "fn total(items: [Int]) -> Int {\n  items.filter(x => x != 0 && x >= 10).sum()\n}"),
    );
    previewEl.style.setProperty("--preview-ui", uiFontStack(settings.uiFont));
    previewEl.style.setProperty("--preview-code", codeFontStack(settings.codeFont));

    const defaults = provider !== "off" ? AI_PROVIDER_DEFAULTS[provider] : null;
    fill(
      this.element,
      h(
        "div",
        { class: "page" },
        h("h1", {}, t.settings),
        h("p", { class: "soft" }, t.settingsNote),
        choice("language", t.language, [["auto", t.automatic], ["en", "English"], ["es", "Español"]]),
        choice("theme", t.theme, [["auto", t.themes.auto], ["light", t.themes.light], ["dark", t.themes.dark]]),
        number("textSize", `${t.textSize} (%)`, 80, 200, 10, ""),
        choice("uiFont", t.uiFont, UI_FONT_LIST.map((f) => [f, f])),
        choice("codeFont", t.codeFont, CODE_FONT_LIST.map((f) => [f, f])),
        toggle("ligatures", t.ligatures),
        previewEl,
        h(
          "section",
          {},
          h("h2", {}, t.transparency),
          h("div", { class: "setting" }, h("label", { for: "set-opacity" }, t.opacity), h("div", { class: "slider-row" }, opacitySlider, opacityLabel)),
          toggle("blur", t.blurBehind),
        ),
        app.can("ai.status") || true
          ? h(
              "section",
              {},
              h("h2", {}, t.inlineSection),
              toggle("inlineSuggestions", t.inlineSuggestions, t.inlineSuggestionsNote),
              choice(
                "aiProvider",
                t.aiProvider,
                [
                  ["off", t.aiProviders.off],
                  ["ollama", t.aiProviders.ollama],
                  ["openai", t.aiProviders.openai],
                  ["anthropic", t.aiProviders.anthropic],
                  ["gemini", t.aiProviders.gemini],
                ],
                (val) => {
                  const next = val as AiProvider;
                  const patch: Partial<Settings> = { aiProvider: next };
                  if (next !== "off" && !(settings.aiModel ?? "").trim()) patch.aiModel = AI_PROVIDER_DEFAULTS[next].model;
                  if (next !== "off" && !(settings.aiUrl ?? "").trim()) patch.aiUrl = AI_PROVIDER_DEFAULTS[next].url;
                  void this.set(patch);
                },
              ),
              provider !== "off" ? textField("aiModel", t.aiModel, defaults?.model ?? "") : null,
              provider !== "off" ? textField("aiUrl", t.aiUrl, defaults?.url ?? "") : null,
              provider !== "off" && provider !== "ollama"
                ? h(
                    "div",
                    { class: "setting" },
                    h("label", { for: "set-aiKey" }, t.aiKey, this.hasAiKey ? h("span", { class: "saved-badge" }, t.aiKeySaved) : null),
                    h(
                      "div",
                      { class: "key-row" },
                      keyInput,
                      h("button", { class: "button small", "data-key": "ai-key-save", on: { click: () => void this.saveAiKey(keyInput.value) } }, t.aiKeySave),
                      this.hasAiKey ? h("button", { class: "button small", "data-key": "ai-key-clear", on: { click: () => void this.saveAiKey("") } }, t.aiKeyClear) : null,
                    ),
                  )
                : null,
              provider !== "off"
                ? h(
                    "div",
                    { class: "ai-test-row" },
                    h("button", { class: "button small", "data-key": "ai-test", disabled: this.aiTesting || !app.can("ai.test"), on: { click: () => void this.runAiTest() } }, this.aiTesting ? t.aiTesting : t.aiTest),
                    this.aiTestResult ? h("span", { class: `ai-test-msg ${this.aiTestResult.ok ? "ok" : "bad"}` }, this.aiTestResult.message) : null,
                  )
                : null,
            )
          : null,
        app.shells.length ? choice("shell", t.shell, app.shells.map(({ id, name }) => [id, name])) : null,
        number("runSeconds", t.runSeconds, 1, 3600, 1, t.runSecondsNote),
        number("workers", t.workers, 1, 64, 1, t.workersNote),
        toggle("native", t.native, t.nativeNote),
        folder && app.can("trust.ask", "trust.forget")
          ? h(
              "section",
              {},
              h("h2", {}, t.trustSection),
              h("p", {}, h("strong", {}, folder.name), ": ", folder.trusted ? t.trusted : t.notTrusted),
              h("button", { class: "button", "data-key": "trust", on: { click: () => void (folder.trusted ? app.programs.distrust() : app.programs.trust()) } }, folder.trusted ? t.trustTake : t.trustLook),
            )
          : null,
        folder && app.can("permissions.list")
          ? h(
              "section",
              {},
              h("h2", {}, t.permissions),
              this.allowed.length
                ? h("ul", { class: "wants" }, ...this.allowed.map((permission) => {
                    const row = want(app, permission);
                    row.append(h("button", { class: "button small", "data-key": permission.id, "aria-label": t.forgetThis(permission.words[app.language]), on: { click: () => void this.forget(permission.id) } }, t.forget));
                    return row;
                  }))
                : h("p", { class: "soft" }, t.permissionsNone),
              this.allowed.length > 1 ? h("button", { class: "button", "data-key": "forget-all", on: { click: () => void this.forget() } }, t.forgetAll) : null,
            )
          : null,
        h("p", { class: "soft version" }, mark(), t.about(app.host.about.tanda)),
      ),
    );
  }
}

// ---- Two versions of one file

export class Both {
  readonly element = h("div", { class: "view changes" });
  private last: unknown[] = [];
  private length = 1000;

  constructor(private readonly app: App) {
    app.onDraw(() => this.draw());
  }
  private draw() {
    const { app } = this;
    const { t, docs } = app;
    const { current } = docs;
    if (current?.kind !== "both") return;
    const { doc } = current;
    if (doc.conflict?.kind !== "changed") return void queueMicrotask(() => docs.close(current));
    const { disk } = doc.conflict;
    const now = [doc, disk, app.language, this.length, doc.state.doc];
    if (now.every((one, i) => one === this.last[i])) return;
    this.last = now;
    const [a, b] = [Text.of(disk.text.split(/\r?\n/)), doc.state.doc];
    const { table, more } = twoSides(app, between(a, b), doc.path, [t.onDisk, t.mine], this.length);
    fill(
      this.element,
      h(
        "header",
        { class: "both-head" },
        h("h2", {}, t.bothTitle(nameOf(doc.path))),
        h("p", {}, t.changedOutside),
        h("div", { class: "row-of" },
          h("button", { class: "button", "data-key": "theirs", on: { click: () => void docs.settle(doc, "theirs") } }, t.takeTheirs),
          h("button", { class: "button", "data-first": true, "data-key": "mine", on: { click: () => void docs.settle(doc, "mine") } }, t.keepMine),
        ),
      ),
      h("section", { class: "file" }, table, more ? h("button", { class: "link more", "data-key": "more", on: { click: () => ((this.length += 5000), this.draw()) } }, t.moreLines(more)) : null),
    );
  }
}
/** The places where two texts differ, with three lines around each */
function between(a: Text, b: Text): Hunk[] {
  const all: Hunk[] = [];
  const index = (doc: Text, at: number) => (at > doc.length ? doc.lines : doc.lineAt(at).number - 1);
  let end = [0, 0];
  for (const chunk of Chunk.build(a, b, { scanLimit: 1000, timeout: 500 })) {
    const [fromA, fromB] = [index(a, chunk.fromA), index(b, chunk.fromB)];
    const [toA, toB] = [chunk.toA === chunk.fromA ? fromA : index(a, chunk.toA), chunk.toB === chunk.fromB ? fromB : index(b, chunk.toB)];
    const last = all.at(-1);
    let hunk: Hunk;
    if (last && fromA - end[0] <= 6) {
      // It begins where the lines after the one before would be.
      const kept = Math.min(3, a.lines - end[0]);
      last.pieces.splice(last.pieces.length - kept, kept);
      hunk = last;
      for (let n = end[0]; n < fromA; n++) hunk.pieces.push({ sign: " ", text: a.line(n + 1).text });
    } else {
      const lead = Math.min(3, fromA, fromB);
      hunk = { from: fromA - lead + 1, to: fromB - lead + 1, pieces: [] };
      for (let n = fromA - lead; n < fromA; n++) hunk.pieces.push({ sign: " ", text: a.line(n + 1).text });
      all.push(hunk);
    }
    for (let n = fromA; n < toA; n++) hunk.pieces.push({ sign: "-", text: a.line(n + 1).text });
    for (let n = fromB; n < toB; n++) hunk.pieces.push({ sign: "+", text: b.line(n + 1).text });
    for (let n = toA; n < Math.min(toA + 3, a.lines); n++) hunk.pieces.push({ sign: " ", text: a.line(n + 1).text });
    end = [toA, toB];
  }
  return all;
}

// ---- The tour: six things, each one beside the part that it is about

export function tour(app: App) {
  const places = ["tree", "editor", "plan", "run", "panel", "goto"];
  const back = app.root.activeElement as HTMLElement | null;
  let at = 0;
  const ring = h("div", { class: "tour-ring" });
  const card = h("div", { class: "tour", role: "dialog", "aria-labelledby": "tour-title", "aria-describedby": "tour-text", tabindex: "-1" });
  const close = () => {
    observer.disconnect();
    ring.remove();
    card.remove();
    if (back?.isConnected) back.focus();
    else app.docs.focus();
  };
  const place = () => {
    const outer = app.layers.element.getBoundingClientRect();
    const seen = [...app.frame.querySelectorAll<HTMLElement>(`[data-tour~="${places[at]}"]`)].find((e) => e.getClientRects().length && e.getBoundingClientRect().right > outer.left);
    const one = (seen ?? app.frame).getBoundingClientRect();
    const own = card.getBoundingClientRect();
    ring.hidden = !seen;
    const [left, top] = [one.left - outer.left, one.top - outer.top];
    Object.assign(ring.style, { left: `${left}px`, top: `${top}px`, width: `${one.width}px`, height: `${one.height}px` });
    const large = one.height > outer.height / 2;
    const below = top + one.height + own.height + 16 < outer.height;
    const x = large && one.width < outer.width / 2 ? left + one.width + 12 : left + (large ? (one.width - own.width) / 2 : 0);
    const y = large ? top + 48 : below ? top + one.height + 10 : top - own.height - 10;
    card.style.left = `${Math.max(8, Math.min(x, outer.width - own.width - 8))}px`;
    card.style.top = `${Math.max(8, Math.min(y, outer.height - own.height - 8))}px`;
  };
  const observer = new ResizeObserver(place);
  const show = (to: number) => {
    at = to;
    const { t } = app;
    const { title, text } = t.tourSteps[at];
    const last = at === places.length - 1;
    const next = h("button", { class: "button main", on: { click: () => (last ? close() : show(at + 1)) } }, last ? t.done : t.next);
    card.replaceChildren(
      h("small", {}, t.tourOf(at + 1, places.length)),
      h("h2", { id: "tour-title" }, title),
      h("p", { id: "tour-text" }, text),
      h("div", { class: "ask-buttons" }, last ? "" : h("button", { class: "link", on: { click: close } }, t.skip), at ? h("button", { class: "button", on: { click: () => show(at - 1) } }, t.back) : "", next),
    );
    place();
    next.focus();
    app.layers.say(`${title}. ${text}`);
  };
  card.addEventListener("keydown", (event) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close();
  });
  app.layers.element.querySelectorAll(".tour, .tour-ring").forEach((old) => old.remove());
  app.layers.element.append(ring, card);
  observer.observe(app.frame);
  app.onEnd(() => observer.disconnect());
  show(0);
}
