// Terminals: xterm.js in a shadow root and under a strict content policy. build.mjs says what is changed in it for that.
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import type { App } from "./app.ts";
import { fill, h, icon, later } from "./dom.ts";
import type { HostError, Path } from "./host";

interface One {
  id: string;
  number: number;
  box: HTMLElement;
  term: Terminal;
  fit: FitAddon;
  over: boolean;
}

export class Terminals {
  readonly element = h("div", { class: "terminals" });
  private readonly head = h("div", { class: "terminal-tabs" });
  private readonly body = h("div", { class: "terminal-body" });
  private all: One[] = [];
  private current: One | null = null;
  private number = 0;
  private opening = false;
  /** What came before its call had ended */
  private readonly early = new Map<string, { text: string; bytes: number }[]>();
  private readonly size = later(60, () => this.resize());
  private readonly observer = new ResizeObserver(() => this.size());

  constructor(private readonly app: App) {
    this.element.append(this.head, this.body);
    this.observer.observe(this.body);
    app.listen("terminal.data", ({ terminal, text, bytes }) => {
      const one = this.all.find(({ id }) => id === terminal);
      if (one) this.write(one, text, bytes);
      else if (this.opening) this.early.set(terminal, [...(this.early.get(terminal) ?? []), { text, bytes }]);
    });
    app.listen("terminal.ended", ({ terminal, code }) => {
      const one = this.all.find(({ id }) => id === terminal);
      if (!one || one.over) return;
      one.over = true;
      one.term.options.disableStdin = true;
      one.term.write(`\r\n\x1b[2m${code === null ? app.t.terminalEnded : app.t.terminalEndedCode(code)}\x1b[0m\r\n`);
      app.draw();
    });
    app.onDraw(() => this.draw());
    app.onEnd(() => this.closeAll());
  }

  private write(one: One, text: string, bytes: number) {
    one.term.write(text, () => {
      if (!one.over) this.app.host.terminal.taken({ terminal: one.id, bytes }).catch(() => {});
    });
  }

  private draw() {
    const { app } = this;
    const { t } = app;
    if (app.panel.part !== "terminal" || !app.panel.open) return;
    fill(
      this.head,
      h(
        "ul",
        { "aria-label": t.terminal },
        ...this.all.map((one) =>
          h(
            "li",
            {},
            h("button", { class: "terminal-name", "aria-current": one === this.current ? "true" : null, "data-key": one.id, on: { click: () => this.show(one) } }, t.terminalName(one.number)),
            h("button", { class: "bare", "aria-label": `${t.closeTerminal}: ${t.terminalName(one.number)}`, title: t.closeTerminal, on: { click: () => void this.close(one) } }, icon("close")),
          ),
        ),
      ),
      this.all.length ? h("button", { class: "bare", "aria-label": t.newTerminal, title: t.newTerminal, "data-key": "new", on: { click: () => void this.make() } }, icon("plus")) : null,
      this.all.length ? h("small", { id: "terminal-keys" }, t.terminalLeave) : null,
    );
    const empty = this.body.querySelector(".blank");
    if (this.all.length) return empty?.remove();
    if (empty?.getAttribute("lang") === app.language && empty.classList.contains(app.folder?.trusted ? "yes" : "no")) return;
    empty?.remove();
    this.body.append(
      h(
        "div",
        { class: `blank ${app.folder?.trusted ? "yes" : "no"}`, lang: app.language },
        h("p", {}, app.folder?.trusted ? t.terminalEmpty : t.terminalTrust),
        app.folder ? h("button", { class: "button", on: { click: () => void this.make() } }, icon("terminal"), t.newTerminal) : null,
      ),
    );
  }

  async make(path?: Path) {
    const { app } = this;
    if (!app.can("terminal.open") || !app.folder || this.opening) return;
    if (!(await app.programs.trust())) return;
    app.panel.show("terminal", false);
    this.opening = true;
    const style = this.style();
    const term = new Terminal({
      ...style,
      cursorBlink: false,
      cursorStyle: "bar",
      cursorWidth: 2,
      scrollback: 5000,
      minimumContrastRatio: 4.5,
      screenReaderMode: true,
      // A link of a program is only its text: nothing leaves the window.
      linkHandler: { activate: () => {} },
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    const box = h("div", { class: "terminal-box" });
    const one: One = { id: "", number: ++this.number, box, term, fit, over: false };
    const before = this.current;
    try {
      this.body.querySelector(".blank")?.remove();
      if (before) before.box.hidden = true;
      this.body.append(box);
      term.open(box);
      term.textarea?.setAttribute("aria-describedby", "terminal-keys");
      fit.fit();
      const { terminal } = await app.host.terminal.open({ columns: term.cols, rows: term.rows, ...(path ? { path } : {}) });
      one.id = terminal;
      if (app.disposed) return void app.host.terminal.close({ terminal }).catch(() => {});
      this.all.push(one);
      this.current = one;
      for (const { text, bytes } of this.early.get(terminal) ?? []) this.write(one, text, bytes);
      term.onData((text) => {
        if (one.over) return;
        // One call takes 1 MB, and somebody may paste more. A piece never ends inside of a character.
        for (const part of text.match(/[^]{1,200000}(?![\uDC00-\uDFFF])/g) ?? []) app.host.terminal.write({ terminal, text: part }).catch((error) => app.fail(error));
      });
      term.onResize(({ cols, rows }) => void (one.over || app.host.terminal.resize({ terminal, columns: cols, rows }).catch(() => {})));
      term.attachCustomKeyEventHandler((event) => this.key(one, event));
      this.show(one);
    } catch (error) {
      term.dispose();
      box.remove();
      if (before) before.box.hidden = false;
      if ((error as HostError).code === "E_BUSY") app.layers.notice(app.t.terminalFull, { bad: true, key: "terminal" });
      else app.fail(error);
    } finally {
      this.opening = false;
      this.early.clear();
      app.draw();
    }
  }
  /** false: the key is not for the program in the terminal. */
  private key({ term }: One, event: KeyboardEvent) {
    const mod = event.ctrlKey || event.metaKey;
    const letter = event.key.toLowerCase();
    if (mod && !event.altKey && letter === "c" && (event.shiftKey || term.hasSelection())) {
      if (event.type === "keydown") {
        event.preventDefault();
        void navigator.clipboard?.writeText(term.getSelection()).then(() => term.clearSelection(), () => {});
      }
      return false;
    }
    // The browser then pastes, and that arrives as input.
    if (mod && !event.altKey && letter === "v") return false;
    return !this.app.commands.isAlways(event);
  }

  private show(one: One) {
    this.current = one;
    for (const { box } of this.all) box.hidden = box !== one.box;
    this.app.panel.show("terminal", false);
    queueMicrotask(() => queueMicrotask(() => (this.resize(), this.focus())));
  }
  get any() {
    return this.all.length > 0;
  }
  focus() {
    if (this.app.layers.busy) return;
    if (this.current) this.current.term.focus();
    else this.body.querySelector("button")?.focus();
  }
  private resize() {
    const { current } = this;
    if (!current || !current.box.isConnected || !current.box.clientWidth || !current.box.clientHeight) return;
    current.fit.fit();
  }
  private async close(one: One) {
    this.all = this.all.filter((other) => other !== one);
    one.term.dispose();
    one.box.remove();
    if (this.current === one) this.current = null;
    if (!one.over) {
      one.over = true;
      await this.app.host.terminal.close({ terminal: one.id }).catch(() => {});
    }
    const next = this.all.at(-1);
    if (next && !this.current) this.show(next);
    else {
      this.app.draw();
      queueMicrotask(() => queueMicrotask(() => this.focus()));
    }
  }
  private async closeAll() {
    this.observer.disconnect();
    this.size.stop();
    const all = this.all.splice(0);
    this.current = null;
    await Promise.all(
      all.map(async (one) => {
        one.term.dispose();
        one.box.remove();
        if (!one.over && !this.app.ended) await this.app.host.terminal.close({ terminal: one.id }).catch(() => {});
      }),
    );
  }
  /** The folder was closed or is not trusted any more: the engine has stopped them. */
  clear() {
    for (const one of this.all.splice(0)) (one.term.dispose(), one.box.remove());
    this.current = null;
    this.app.draw();
  }

  /** xterm.js wants plain colors and pixels, so they are asked from the style of the screen. */
  private style() {
    const probe = h("span", { class: "probe" });
    this.element.append(probe);
    const read = getComputedStyle(probe);
    const canvas = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", { willReadFrequently: true })!;
    const color = (name: string) => {
      probe.style.color = `var(--${name})`;
      canvas.clearRect(0, 0, 1, 1);
      canvas.fillStyle = read.color;
      canvas.fillRect(0, 0, 1, 1);
      const [r, g, b] = canvas.getImageData(0, 0, 1, 1).data;
      return `#${[r, g, b].map((n) => n.toString(16).padStart(2, "0")).join("")}`;
    };
    const [paper, ink, soft, quiet] = ["paper", "ink", "ink-soft", "ink-quiet"].map(color);
    const [key, text, type, touch, red, select] = ["ink-key", "ink-text", "ink-type", "ink-touch", "red", "select"].map(color);
    const theme = {
      background: paper, foreground: ink, cursor: key, cursorAccent: paper, selectionBackground: select, selectionInactiveBackground: select,
      black: quiet, red, green: key, yellow: text, blue: type, magenta: touch, cyan: type, white: soft,
      brightBlack: quiet, brightRed: red, brightGreen: key, brightYellow: text, brightBlue: type, brightMagenta: touch, brightCyan: type, brightWhite: ink,
    };
    const style = { theme, fontSize: Math.round(Number.parseFloat(read.fontSize)), fontFamily: read.fontFamily, lineHeight: 1.25 };
    probe.remove();
    return style;
  }
  restyle() {
    if (!this.all.length) return;
    const style = this.style();
    for (const { term } of this.all) Object.assign(term.options, style);
    this.size();
  }
}
