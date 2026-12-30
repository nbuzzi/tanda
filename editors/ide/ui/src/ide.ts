// The screen of the IDE. mount() puts it into an element, inside of a shadow root, so that no style goes in or out, and nothing of it is left
// after dispose(). It reaches the computer only through the host.
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import xterm from "@xterm/xterm/css/xterm.css" with { type: "text" };
import { App } from "./app.ts";
import { Changes } from "./changes.ts";
import { Commands } from "./commands.ts";
import { Debugger } from "./debug.ts";
import { Docs, type Tab } from "./docs.ts";
import { arrows, fill, h, icon, isTanda, isView, mark, nameOf } from "./dom.ts";
import { format, rename, showMistakes } from "./editor.ts";
import { OPACITY_PRESETS, codeFontStack, uiFontStack } from "./fonts.ts";
import type { Folder, Mount } from "./host";
import css from "./ide.css" with { type: "text" };
import { languageOf } from "./languages.ts";
import { Layers } from "./layers.ts";
import { Both, SettingsPage, tour, Welcome } from "./pages.ts";
import { Panel } from "./panel.ts";
import { Programs } from "./programs.ts";
import { Server } from "./server.ts";
import { Side } from "./side.ts";
import { Terminals } from "./terminals.ts";

export const mount: Mount = (element, host, options = {}) => {
  const outer = document.createElement("div");
  outer.className = "tanda-ide";
  const root = outer.attachShadow({ mode: "open" });
  const sheets = [xterm, css].map((text) => {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(text);
    return sheet;
  });
  root.adoptedStyleSheets = sheets;
  const frame = h("div", { class: "frame" });
  const main = h("div", { class: "screen" });
  const app = new App(host, root, frame, options);
  const t = () => app.t;
  const layers = (app.layers = new Layers(root, main, () => t()));
  root.append(frame);
  frame.append(main, layers.element);
  element.append(outer);

  app.commands = new Commands(app);
  app.docs = new Docs(app);
  app.server = new Server(app);
  app.programs = new Programs(app);
  app.debug = new Debugger(app);
  app.changes = new Changes(app);
  app.side = new Side(app);
  app.panel = new Panel(app);
  app.terminals = new Terminals(app);
  const { docs, server, side, panel, commands, changes } = app;
  const welcome = new Welcome(app);
  const pages = { changes: changes.element, settings: new SettingsPage(app).element, both: new Both(app).element, welcome: welcome.element };

  const top = h("div", { class: "top", role: "region" });
  const banner = h("div", { class: "banners" });
  const tabs = h("div", { class: "tabs" });
  const code = h("div", { class: "view code-view", "data-tour": "editor" });
  const keys = h("p", { class: "unseen", id: "editor-keys" });
  const views = h("div", { class: "views", role: "region" }, code, ...Object.values(pages), keys);
  const status = h("div", { class: "status", role: "region" });
  const sideSplit = h("div", { class: "split upright" });
  const panelSplit = h("div", { class: "split flat" });
  const center = h("div", { class: "center" }, tabs, views, panelSplit, panel.element);
  const work = h("div", { class: "work" }, side.element, sideSplit, center);
  main.append(top, banner, work, status);
  side.element.dataset.tour = "tree";
  panel.element.dataset.tour = "panel";

  docs.view = new EditorView({ root, parent: code, state: EditorState.create() });
  server.found = (doc) => {
    if (isTanda(doc.path) || isView(doc.path)) showMistakes(app, doc);
  };
  arrows(tabs, ".tab-name", "across", (tab) => tab.click());

  // ---- Sizes. On a small screen the side lies over the editor.

  const small = () => getComputedStyle(side.element).position === "absolute";
  const sizes = { side: 17, panel: 16 };
  let chosenPanel = false;
  const setSizes = () => {
    main.style.setProperty("--side", `${sizes.side}`);
    main.style.setProperty("--panel", `${sizes.panel}`);
  };
  setSizes();
  const unit = () => Number.parseFloat(getComputedStyle(main).fontSize);
  const splitter = (bar: HTMLElement, name: "side" | "panel", least: number, most: () => number) => {
    const set = (size: number) => {
      if (name === "panel") chosenPanel = true;
      sizes[name] = Math.round(Math.max(least, Math.min(size, most())) * 10) / 10;
      setSizes();
      draw();
    };
    bar.setAttribute("role", "separator");
    bar.tabIndex = 0;
    bar.setAttribute("aria-orientation", name === "side" ? "vertical" : "horizontal");
    bar.addEventListener("pointerdown", (event) => {
      event.preventDefault();
      bar.setPointerCapture(event.pointerId);
      const [x, y, was] = [event.clientX, event.clientY, sizes[name]];
      const move = (e: PointerEvent) => set(was + (name === "side" ? e.clientX - x : y - e.clientY) / unit());
      bar.addEventListener("pointermove", move);
      bar.addEventListener("lostpointercapture", () => bar.removeEventListener("pointermove", move), { once: true });
    });
    bar.addEventListener("keydown", (event) => {
      const step = { ArrowLeft: name === "side" ? -1 : 0, ArrowRight: name === "side" ? 1 : 0, ArrowUp: name === "side" ? 0 : 1, ArrowDown: name === "side" ? 0 : -1 }[event.key];
      if (!step) return;
      event.preventDefault();
      set(sizes[name] + step);
    });
    return () => {
      bar.setAttribute("aria-label", name === "side" ? t().resizeSide : t().resizePanel);
      bar.setAttribute("aria-valuemin", String(least));
      bar.setAttribute("aria-valuemax", String(Math.max(least, Math.round(most()))));
      bar.setAttribute("aria-valuenow", String(Math.round(sizes[name])));
    };
  };
  const drawSplits = [
    splitter(sideSplit, "side", 11, () => main.clientWidth / unit() / 2),
    splitter(panelSplit, "panel", 5, () => (center.clientHeight / unit()) * 0.75),
  ];

  // ---- Drawing the frame

  const button = (id: string, text: string, image: Parameters<typeof icon>[0], look = "") => {
    const there = commands.list().find((command) => command.id === id);
    return h(
      "button",
      {
        class: `button ${look}`,
        "data-key": id,
        "data-tour": id,
        "aria-disabled": there && !app.programs.job ? null : "true",
        title: there ? `${there.text} (${commands.keyName(there.keys!)})` : t().needsProgram,
        on: { click: () => (there ? void there.run() : layers.notice(t().needsProgram, { key: "program" })) },
      },
      icon(image),
      h("span", {}, text),
    );
  };
  const folderMenu = async (at: HTMLElement) => {
    const { folders } = app.can("folder.recent") ? await host.folder.recent({}).catch(() => ({ folders: [] })) : { folders: [] };
    const recent = folders.filter(({ id }) => id !== app.folder?.id).slice(0, 8);
    layers.menu(at, t().folder, [
      commands.items("folder"),
      app.can("folder.reopen") ? recent.map((folder) => ({ text: folder.name, note: folder.place, run: () => void commands.choose(folder.id) })) : [],
      commands.items("trust", "closeFolder"),
    ]);
  };

  let glassPopover: HTMLElement | null = null;
  const closeGlass = () => {
    glassPopover?.remove();
    glassPopover = null;
  };
  const updateOpacity = (opacity: number, blur = app.settings.blur ?? false) => {
    const clamped = Math.min(100, Math.max(50, Math.round(opacity)));
    app.settings = { ...app.settings, opacity: clamped, blur };
    app.draw();
    if (app.can("settings.set")) void host.settings.set({ settings: { opacity: clamped, blur } }).catch(() => {});
  };
  const toggleGlass = (anchor: HTMLElement) => {
    if (glassPopover) return closeGlass();
    const opacity = app.settings.opacity ?? 100;
    const blur = app.settings.blur ?? false;
    const valSpan = h("span", { class: "opacity-val" }, `${opacity}%`);
    const slider = h("input", {
      type: "range",
      min: 50,
      max: 100,
      step: 1,
      value: opacity,
      "aria-label": t().opacity,
      on: {
        input: () => {
          const val = Number(slider.value);
          valSpan.textContent = `${val}%`;
          outer.style.setProperty("--window-opacity", `${val}%`);
          outer.dataset.glass = val < 100 ? "on" : "off";
        },
        change: () => updateOpacity(Number(slider.value)),
      },
    }) as HTMLInputElement;
    const blurBox = h("input", {
      type: "checkbox",
      id: "glass-blur",
      checked: blur,
      on: { change: () => updateOpacity(Number(slider.value), blurBox.checked) },
    }) as HTMLInputElement;
    const pop = h(
      "div",
      { class: "glass-popover", role: "dialog", "aria-label": t().transparency },
      h("div", { class: "glass-presets" }, ...OPACITY_PRESETS.map((p) => h("button", { class: `button small ${opacity === p.value ? "main" : ""}`, on: { click: () => (updateOpacity(p.value), closeGlass()) } }, `${t().glassPresets[p.id as keyof ReturnType<typeof t>["glassPresets"]]} ${p.value}%`))),
      h("div", { class: "slider-row" }, slider, valSpan),
      h("label", { class: "check", for: "glass-blur" }, blurBox, t().blurBehind),
    );
    const rect = anchor.getBoundingClientRect();
    const frameRect = frame.getBoundingClientRect();
    pop.style.top = `${rect.bottom - frameRect.top + 6}px`;
    pop.style.right = `${Math.max(8, frameRect.right - rect.right)}px`;
    glassPopover = pop;
    layers.element.append(pop);
    const onOutside = (e: Event) => {
      if (!pop.contains(e.target as Node) && !anchor.contains(e.target as Node)) {
        closeGlass();
        root.removeEventListener("pointerdown", onOutside, true);
      }
    };
    const onKey = (e: Event) => {
      if ((e as KeyboardEvent).key === "Escape") {
        closeGlass();
        root.removeEventListener("keydown", onKey, true);
      }
    };
    root.addEventListener("pointerdown", onOutside, true);
    root.addEventListener("keydown", onKey, true);
  };

  function drawTop() {
    const { folder, programs } = app;
    top.setAttribute("aria-label", t().commands);
    const program = ["plan", "run", "test"].filter((what) => app.can(`program.${what}`));
    const canDebug = app.can("debug.start");
    const canFormat = Boolean(docs.doc && server.has(docs.doc, "documentFormatting"));
    const isDark = app.settings.theme === "dark" || (app.settings.theme === "auto" && matchMedia("(prefers-color-scheme: dark)").matches);
    const { debug } = app;
    fill(
      top,
      folder ? h("button", { class: "bare", "data-key": "side", "data-tour": side.open && !small() ? null : "tree", "aria-label": t().sidebar, title: `${t().showSidebar} (${commands.keysOf("side")})`, "aria-expanded": String(side.open), on: { click: () => commands.toggleSide() } }, icon("side")) : null,
      h("button", { class: "folder-button", "data-key": "folder", "data-home": true, "aria-haspopup": "menu", title: folder?.place ?? "", on: { click: (event) => void folderMenu(event.currentTarget as HTMLElement) } }, mark(), h("span", { class: "unseen" }, `${t().folder}: `), h("span", { class: "folder-name" }, folder?.name ?? t().noFolder), icon("down")),
      folder && app.can("files.list")
        ? h("button", { class: "goto", "data-key": "goto", "data-tour": "goto", title: `${t().goTo} (${commands.keysOf("goto")})`, on: { click: () => commands.find("") } }, icon("search"), h("span", {}, t().goTo), h("kbd", {}, commands.keysOf("goto")))
        : h("button", { class: "goto", "data-key": "goto", "data-tour": "goto", on: { click: () => commands.find(">") } }, icon("search"), h("span", {}, t().allCommands), h("kbd", {}, commands.keysOf("commands"))),
      folder && (program.length || canDebug)
        ? h(
            "div",
            { class: "programs", role: "group", "aria-label": t().runActions },
            canFormat ? h("button", { class: "bare", "data-key": "format", "aria-label": t().format, title: `${t().format} (${commands.keysOf("format") || "Shift+Alt+F"})`, on: { click: () => docs.doc && void format(app, docs.doc) } }, icon("format")) : null,
            program.includes("test") && !debug.running ? button("test", t().tests, "test") : null,
            program.includes("plan") && !debug.running ? button("plan", t().plan, "changes") : null,
            canDebug && debug.paused
              ? h(
                  "div",
                  { class: "debug-bar" },
                  h("button", { class: "button small main", "data-key": "dbg-continue", title: `${t().continueRun} (F5)`, on: { click: () => void debug.resume("continue") } }, icon("run"), h("span", {}, t().continueRun)),
                  h("button", { class: "bare", "data-key": "dbg-over", "aria-label": t().stepOver, title: `${t().stepOver} (F10)`, on: { click: () => void debug.resume("stepOver") } }, icon("stepOver")),
                  h("button", { class: "bare", "data-key": "dbg-in", "aria-label": t().stepIn, title: `${t().stepIn} (F11)`, on: { click: () => void debug.resume("stepIn") } }, icon("stepIn")),
                  h("button", { class: "bare", "data-key": "dbg-out", "aria-label": t().stepOut, title: `${t().stepOut} (Shift+F11)`, on: { click: () => void debug.resume("stepOut") } }, icon("stepOut")),
                  h("button", { class: "bare", "data-key": "dbg-stop", "aria-label": t().stop, title: `${t().stop} (Shift+F5)`, on: { click: () => void debug.stop() } }, icon("stop")),
                )
              : canDebug && debug.running
                ? h("button", { class: "button main", "data-key": "dbg-stop", on: { click: () => void debug.stop() } }, icon("stop"), h("span", {}, t().stop))
                : canDebug
                  ? button("debug", t().debug, "debug")
                  : null,
            program.includes("run") && !debug.running
              ? programs.job
                ? h("button", { class: "button main", "data-key": "run", on: { click: () => programs.stop() } }, icon("stop"), h("span", {}, t().stop))
                : button("run", t().run, "run", "main")
              : null,
          )
        : null,
      h(
        "button",
        {
          class: "lang-toggle",
          "data-key": "lang-toggle",
          "aria-label": `${app.language === "es" ? "ES" : "EN"} — ${t().switchLanguage}`,
          title: t().switchLanguage,
          on: { click: () => commands.toggleLanguage() },
        },
        app.language === "es" ? "ES" : "EN",
      ),
      h(
        "button",
        {
          class: "bare theme-toggle",
          "data-key": "theme-toggle",
          "aria-label": isDark ? t().switchToLight : t().switchToDark,
          title: isDark ? t().switchToLight : t().switchToDark,
          on: { click: () => commands.toggleTheme() },
        },
        icon(isDark ? "sun" : "moon"),
      ),
      h(
        "button",
        {
          class: "bare glass-toggle",
          "data-key": "glass-toggle",
          "aria-label": t().transparency,
          title: t().glassTip,
          "aria-haspopup": "dialog",
          on: { click: (event) => toggleGlass(event.currentTarget as HTMLElement) },
        },
        icon("glass"),
      ),
      h("button", { class: "bare", "data-key": "more", "aria-label": t().moreActions, title: t().moreActions, "aria-haspopup": "menu", on: { click: (event) => layers.menu(event.currentTarget as HTMLElement, t().moreActions, [commands.items("commands"), commands.items("new", "save", "saveAll"), commands.items("format", "undo", "newTerminal"), commands.items("side", "panel"), commands.items("tour", "welcome", "settings")]) } }, icon("more")),
    );
  }

  const titleOf = (tab: Tab) => (tab.kind === "file" ? nameOf(tab.doc.path) : tab.kind === "changes" ? t().changesOf[changes.shown?.how ?? "plan"] : tab.kind === "settings" ? t().settings : t().bothTitle(nameOf(tab.doc.path)));
  let seen: Tab | null = null;
  function drawTabs() {
    tabs.hidden = !docs.tabs.length;
    const same = new Map<string, number>();
    for (const doc of docs.all) same.set(nameOf(doc.path), (same.get(nameOf(doc.path)) ?? 0) + 1);
    fill(
      tabs,
      h(
        "ul",
        { "aria-label": t().openTabs },
        ...docs.tabs.map((tab, i) => {
          const title = titleOf(tab);
          const on = tab === docs.current;
          const unsaved = tab.kind === "file" && docs.changed(tab.doc);
          const folder = tab.kind === "file" && same.get(title)! > 1 ? tab.doc.path.slice(0, -title.length - 1) : "";
          return h(
            "li",
            { class: `tab ${on ? "on" : ""}`, on: { auxclick: (event) => event.button === 1 && (event.preventDefault(), void docs.close(tab)) } },
            h(
              "button",
              {
                class: "tab-name",
                "aria-current": on ? "page" : null,
                tabindex: on || (!docs.current && !i) ? "0" : "-1",
                "data-key": `tab-${i}`,
                title: tab.kind === "file" ? tab.doc.path : "",
                on: { click: () => docs.show(tab, false), dblclick: () => docs.focus(), keydown: (event) => event.key === "Delete" && void docs.close(tab) },
              },
              icon(tab.kind === "file" ? (isTanda(tab.doc.path) ? "program" : "file") : tab.kind === "settings" ? "settings" : "changes"),
              h("span", {}, title),
              folder ? h("small", {}, folder) : null,
              unsaved ? h("span", { class: "dot" }, h("span", { class: "unseen" }, t().unsavedMark)) : null,
            ),
            h("button", { class: "bare", tabindex: "-1", "aria-label": t().closeTab(title), title: `${t().closeTab(title)}${on ? ` (${commands.keyName("Alt-w")})` : ""}`, on: { click: () => void docs.close(tab) } }, icon("close")),
          );
        }),
      ),
    );
    if (seen !== docs.current) tabs.querySelector(".on")?.scrollIntoView({ block: "nearest", inline: "nearest" });
    seen = docs.current;
  }

  let drawnBanner = "";
  function drawBanner() {
    const { folder } = app;
    const doc = docs.doc;
    const conflict = doc?.conflict;
    const key = JSON.stringify([app.language, app.ended, folder?.id, folder?.trusted, doc?.path, conflict?.kind, doc?.writable]);
    if (key === drawnBanner) return;
    drawnBanner = key;
    const both = () => doc && docs.show(docs.tabs.find((tab) => tab.kind === "both" && tab.doc === doc) ?? { kind: "both", doc });
    fill(
      banner,
      app.ended ? h("div", { class: "banner bad", role: "alert" }, icon("warn"), h("p", {}, t().ended)) : null,
      folder && !folder.trusted && !app.ended && app.can("trust.ask")
        ? h("div", { class: "banner" }, icon("warn"), h("p", {}, t().trustNote), h("button", { class: "button small", "data-key": "trust", on: { click: () => void app.programs.trust() } }, t().trustLook))
        : null,
      doc && conflict
        ? h(
            "div",
            { class: "banner bad", role: "alert" },
            icon("warn"),
            h("p", {}, h("strong", {}, `${nameOf(doc.path)}: `), conflict.kind === "gone" ? t().goneOutside : t().changedOutside),
            ...(conflict.kind === "gone"
              ? [h("button", { class: "button small", "data-key": "again", on: { click: () => void docs.settle(doc, "mine") } }, t().writeAgain)]
              : [
                  h("button", { class: "button small", "data-key": "both", on: { click: both } }, t().seeBoth),
                  h("button", { class: "button small", "data-key": "theirs", on: { click: () => void docs.settle(doc, "theirs") } }, t().takeTheirs),
                  h("button", { class: "button small", "data-key": "mine", on: { click: () => void docs.settle(doc, "mine") } }, t().keepMine),
                ]),
          )
        : null,
    );
  }

  function drawStatus() {
    const { folder, programs } = app;
    const { doc } = docs;
    status.setAttribute("aria-label", t().statusBar);
    const wrong = [...server.mistakes.values()].reduce((n, all) => n + all.length, 0);
    const head = doc?.state.selection.main.head ?? 0;
    const line = doc?.state.doc.lineAt(head);
    const unsaved = docs.unsaved.length;
    fill(
      status,
      folder && app.can("trust.ask") ? h("button", { "data-key": "trust", class: folder.trusted ? "" : "careful", on: { click: () => void (folder.trusted ? docs.show(docs.kind("settings")) : app.programs.trust()) } }, icon(folder.trusted ? "test" : "warn"), folder.trusted ? t().trusted : t().notTrusted) : null,
      server.state === "ended" && !app.ended ? h("button", { "data-key": "help", class: "careful", on: { click: () => void server.start() } }, icon("warn"), t().helpOff) : null,
      server.state === "on" ? h("button", { "data-key": "problems", class: wrong ? "wrong" : "", on: { click: () => panel.show("problems") } }, icon(wrong ? "warn" : "test"), wrong ? t().problemsSome(wrong) : t().problemsNone) : null,
      programs.job ? h("span", {}, h("span", { class: "spin", "aria-hidden": "true" }), programs.job.waiting ? t().waiting : { plan: t().planning, run: t().running, test: t().testing }[programs.job.what](nameOf(programs.job.path))) : null,
      h("span", { class: "space" }),
      unsaved ? h("button", { "data-key": "save", on: { click: () => void docs.saveAll() } }, h("span", { class: "dot" }), t().unsaved(unsaved)) : null,
      doc && !doc.writable ? h("span", {}, t().readOnly) : null,
      line ? h("button", { "data-key": "line", class: "position", title: t().line, on: { click: () => commands.find(":") } }, t().position(line.number, head - line.from + 1)) : null,
      app.settings.inlineSuggestions !== false
        ? h(
            "button",
            {
              "data-key": "ai-badge",
              class: "ai-badge",
              title: t().inlineSection,
              on: { click: () => docs.show(docs.kind("settings")) },
            },
            app.settings.aiProvider && app.settings.aiProvider !== "off"
              ? t().aiBadgeOn(app.settings.aiModel || app.settings.aiProvider)
              : t().aiBadgeLocal,
          )
        : null,
      doc ? h("span", {}, languageOf(doc.path)?.name ?? "") : null,
    );
  }

  let focused: Element | null = null;
  function draw() {
    const { settings, folder } = app;
    focused = root.activeElement;
    const kind = docs.current?.kind ?? "welcome";
    const opacity = settings.opacity ?? 100;
    outer.style.setProperty("--text", String(settings.textSize / 100));
    outer.style.setProperty("--ide-font", uiFontStack(settings.uiFont));
    outer.style.setProperty("--ide-code", codeFontStack(settings.codeFont));
    outer.style.setProperty("--window-opacity", `${opacity}%`);
    outer.dataset.theme = settings.theme;
    outer.dataset.glass = opacity < 100 ? "on" : "off";
    outer.dataset.ligatures = (settings.ligatures ?? true) ? "on" : "off";
    views.setAttribute("aria-label", t().editorArea);
    keys.textContent = t().editorKeys;
    code.hidden = kind !== "file";
    for (const [name, page] of Object.entries(pages)) page.hidden = name !== kind;
    side.element.hidden = !folder || !side.open;
    sideSplit.hidden = side.element.hidden || small();
    panel.element.hidden = !folder;
    panelSplit.hidden = panel.element.hidden || !panel.open;
    drawTop();
    drawBanner();
    drawTabs();
    drawStatus();
    drawSplits.forEach((work) => work());
  }
  app.onDraw(draw, true);
  // What had the focus may be gone with its view. The keys must go on working.
  app.onDraw(() => {
    if (focused && !layers.busy && !root.activeElement?.getClientRects().length) docs.focus();
    focused = null;
  });

  // ---- The keyboard

  commands.tour = () => tour(app);
  commands.welcome = () => {
    docs.current = null;
    app.draw();
    void welcome.read();
    queueMicrotask(() => queueMicrotask(() => docs.focus()));
  };
  commands.toggleSide = () => {
    if (!app.folder) return;
    side.open = !side.open;
    const inside = side.element.contains(root.activeElement);
    app.draw();
    if (side.open) queueMicrotask(() => queueMicrotask(() => side.focus()));
    else if (inside) docs.focus();
  };
  commands.toggleTheme = () => {
    const isDark = app.settings.theme === "dark" || (app.settings.theme === "auto" && matchMedia("(prefers-color-scheme: dark)").matches);
    const next = isDark ? "light" : "dark";
    app.settings = { ...app.settings, theme: next };
    app.draw();
    restyle();
    if (app.can("settings.set")) void host.settings.set({ settings: { theme: next } }).catch(() => {});
  };
  commands.toggleLanguage = () => {
    const next = app.language === "es" ? "en" : "es";
    app.settings = { ...app.settings, language: next };
    void app.setLanguage();
    if (app.can("settings.set")) void host.settings.set({ settings: { language: next } }).catch(() => {});
  };
  commands.leaveSide = () => {
    if (!small()) return;
    side.open = false;
    app.draw();
  };
  const areas: [HTMLElement, () => void][] = [
    [top, () => top.querySelector<HTMLElement>("[data-key=goto]")?.focus()],
    [side.element, () => side.focus()],
    [tabs, () => tabs.querySelector<HTMLElement>("[tabindex='0']")?.focus()],
    [views, () => docs.focus()],
    [panel.element, () => (panel.open ? panel.focus() : panel.element.querySelector<HTMLElement>("[tabindex='0']")?.focus())],
    [status, () => status.querySelector<HTMLElement>("button")?.focus()],
  ];
  commands.nextPlace = (step) => {
    const all = areas.filter(([area]) => area.getClientRects().length && area.querySelector("button, [tabindex='0'], .cm-content"));
    const at = all.findIndex(([area]) => area.contains(root.activeElement));
    all[(at + step + all.length) % all.length]?.[1]();
  };
  main.addEventListener(
    "keydown",
    (event) => {
      // In a terminal the keys belong to the program there; it asks for the few that are ours.
      if ((event.target as Element).closest?.(".xterm")) return;
      if (event.key === "Escape" && small() && side.open && side.element.contains(event.target as Node)) return void (event.preventDefault(), commands.toggleSide());
      if (!commands.press(event)) return;
      event.preventDefault();
      event.stopPropagation();
    },
    true,
  );
  // Outside of the side, on a small screen, a click closes it.
  center.addEventListener("pointerdown", () => commands.leaveSide());
  main.addEventListener(
    "wheel",
    (event) => {
      if (!event.ctrlKey || !event.altKey) return;
      event.preventDefault();
      const step = event.deltaY < 0 ? 5 : -5;
      updateOpacity((app.settings.opacity ?? 100) + step);
    },
    { passive: false },
  );

  // ---- The style may change with the window or the system: the terminal needs to hear of it.

  const dark = matchMedia("(prefers-color-scheme: dark)");
  const restyle = () => app.terminals.restyle();
  dark.addEventListener("change", restyle);
  app.onEnd(() => dark.removeEventListener("change", restyle));
  let wasSmall = false;
  const watcher = new ResizeObserver(() => {
    const now = small();
    if (now !== wasSmall && now) side.open = false;
    if (now !== wasSmall && !now) side.open = true;
    wasSmall = now;
    // Until somebody chooses: a third of what there is.
    if (!chosenPanel) sizes.panel = Math.round(Math.max(6, Math.min(16, (center.clientHeight / unit()) * 0.34)));
    setSizes();
    app.draw();
  });
  watcher.observe(frame);
  app.onEnd(() => watcher.disconnect());

  // ---- Folder, settings, language

  app.onLanguage(() => {
    for (const doc of docs.all) docs.change(doc, { effects: rename(app, doc) }), server.found(doc);
  });
  app.listen("settings.changed", ({ settings }) => {
    app.settings = settings;
    void app.setLanguage();
    queueMicrotask(() => queueMicrotask(restyle));
  });
  const sessionKey = (id: string) => `tanda-ide:session:${id}`;
  const saveSession = (id: string) => {
    try {
      const openPaths = docs.all.map((d) => d.path);
      const cursors: Record<string, [number, number]> = {};
      for (const d of docs.all) {
        const head = d.state.selection.main.head;
        const line = d.state.doc.lineAt(head);
        cursors[d.path] = [line.number, head - line.from + 1];
      }
      const active = docs.doc?.path ?? null;
      localStorage.setItem(sessionKey(id), JSON.stringify({ openPaths, active, cursors }));
    } catch {
      // Storage may be unavailable under strict sandboxes.
    }
  };
  const restoreSession = async (id: string) => {
    let saved: { openPaths?: string[]; active?: string | null; cursors?: Record<string, [number, number]> } | null = null;
    try {
      const raw = localStorage.getItem(sessionKey(id));
      if (raw) saved = JSON.parse(raw);
    } catch {
      return;
    }
    if (!saved?.openPaths?.length) return;
    for (const path of saved.openPaths) {
      if (app.disposed || app.folder?.id !== id) return;
      if (docs.find(path)) continue;
      const cur = saved.cursors?.[path];
      await docs.open(path, cur ? { line: cur[0], column: cur[1] } : undefined, false).catch(() => {});
    }
    if (saved.active) {
      const active = docs.find(saved.active);
      if (active) docs.show(docs.tabs.find((t) => t.kind === "file" && t.doc === active) ?? { kind: "file", doc: active }, false);
    }
  };
  app.onEnd(() => {
    if (app.folder) saveSession(app.folder.id);
  });

  async function enter(folder: Folder | null) {
    const prev = app.folder?.id;
    const other = folder?.id !== prev;
    const lost = app.folder?.trusted && !folder?.trusted;
    if (other && prev) saveSession(prev);
    app.folder = folder;
    if (other || lost) app.terminals.clear();
    if (other) {
      server.forget();
      docs.clear();
      app.programs.clear();
      app.debug.clear();
      changes.clear();
      side.reset();
      panel.clear();
      await server.stop();
      if (folder && app.folder === folder) {
        void server.start();
        await docs.restore().catch((error) => app.fail(error));
        await restoreSession(folder.id);
      } else void welcome.read();
    }
    app.draw();
  }
  app.listen("folder.changed", ({ folder }) => void enter(folder));
  void host.ended.then(() => {
    if (app.disposed) return;
    app.ended = true;
    app.programs.job = null;
    server.state = "off";
    layers.close();
    app.draw();
  });

  const begin = async () => {
    void welcome.read();
    try {
      if (app.can("settings.get")) {
        const { settings, shells } = await host.settings.get({});
        Object.assign(app, { settings, shells });
      }
      await app.setLanguage();
      const { folder } = app.can("folder.current") ? await host.folder.current({}) : { folder: null };
      app.ready = true;
      if (!app.disposed) await enter(folder);
    } catch (error) {
      app.ready = true;
      app.fail(error);
      app.draw();
    }
  };
  void app.setLanguage();
  const began = begin();

  /** The window wants to close. */
  const ask = async () => {
    const unsaved = docs.unsaved.length;
    const { job } = app.programs;
    if (app.ended || (!unsaved && !job)) return true;
    const answer = await layers.ask<"save" | "go" | "stay">({
      title: t().leaveTitle,
      body: [job ? h("p", {}, t().leaveRunning(nameOf(job.path))) : "", unsaved ? h("p", {}, t().leaveUnsaved(unsaved)) : ""],
      choices: [
        ...(unsaved ? [{ text: t().leaveSave, value: "save", look: "main" } as const] : []),
        unsaved ? { text: t().leaveKeep, value: "go" } : { text: t().leaveStop, value: "go", look: "main" },
        { text: t().leaveStay, value: "stay" },
      ],
      no: "stay",
      focus: unsaved ? "save" : "stay",
    });
    return answer === "go" || (answer === "save" && (await docs.saveAll()));
  };
  let asking: Promise<boolean> | null = null;

  let gone: Promise<void> | null = null;
  return {
    async open({ path, line, column }) {
      await began;
      if (!app.disposed) await docs.open(path, line === undefined ? undefined : { line, column });
    },
    focus: () => docs.focus(),
    leave: () => (asking ??= ask().finally(() => (asking = null))),
    dispose: () =>
      (gone ??= (async () => {
        layers.dispose();
        try {
          await app.end();
        } finally {
          docs.view.destroy();
          outer.remove();
          root.adoptedStyleSheets = [];
        }
      })()),
  };
};
