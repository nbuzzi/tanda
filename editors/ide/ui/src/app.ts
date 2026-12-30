// What all parts of the screen share: the host, the folder, the settings, the language, and when to draw again.
import type { Docs } from "./docs.ts";
import type { Commands } from "./commands.ts";
import type { Changes } from "./changes.ts";
import type { Debugger } from "./debug.ts";
import type { Host, HostError, Folder, Language, MountOptions, Settings } from "./host";
import type { Layers } from "./layers.ts";
import type { Panel } from "./panel.ts";
import type { Programs } from "./programs.ts";
import type { Server } from "./server.ts";
import type { Side } from "./side.ts";
import type { Terminals } from "./terminals.ts";
import { words, type Words } from "./words.ts";

let screens = 0;

export class App {
  /** Of this screen, for tags */
  readonly id = `screen${++screens}-${Date.now().toString(36)}`;
  language: Language = "en";
  t: Words = words.en;
  folder: Folder | null = null;
  settings: Settings = {
    language: "en",
    theme: "dark",
    textSize: 100,
    shell: "",
    runSeconds: 60,
    workers: 1,
    native: false,
    uiFont: "Inter",
    codeFont: "JetBrains Mono",
    ligatures: true,
    opacity: 100,
    blur: false,
    inlineSuggestions: true,
    aiProvider: "off",
    aiModel: "",
    aiUrl: "",
  };
  shells: { id: string; name: string }[] = [];
  /** The engine is gone. */
  ended = false;
  disposed = false;
  /** The folder and the settings are known. */
  ready = false;

  layers!: Layers;
  commands!: Commands;
  docs!: Docs;
  server!: Server;
  programs!: Programs;
  debug!: Debugger;
  changes!: Changes;
  side!: Side;
  panel!: Panel;
  terminals!: Terminals;

  private texts: Record<string, string> = {};
  private readonly drawers: (() => void)[] = [];
  private readonly renamers: (() => void)[] = [];
  private readonly ends: (() => unknown)[] = [];
  private drawing = false;

  constructor(
    readonly host: Host,
    readonly root: ShadowRoot,
    readonly frame: HTMLElement,
    private readonly options: MountOptions,
  ) {}

  /** The engine of this version has all of these calls. */
  can(...methods: string[]) {
    return !this.ended && methods.every((method) => this.host.about.methods.includes(method));
  }

  // ---- Drawing. A part draws itself from what is true now; it never keeps a copy.

  /** `first`: the frame, because the parts look at what is open. */
  onDraw(draw: () => void, first = false) {
    if (first) this.drawers.unshift(draw);
    else this.drawers.push(draw);
  }
  draw() {
    if (this.drawing || this.disposed) return;
    this.drawing = true;
    queueMicrotask(() => {
      this.drawing = false;
      if (!this.disposed) for (const draw of this.drawers) draw();
    });
  }
  /** After another language was chosen */
  onLanguage(work: () => void) {
    this.renamers.push(work);
  }
  async setLanguage() {
    const { language } = this.settings;
    const now = language !== "auto" ? language : (this.options.language ?? (navigator.language.startsWith("es") ? "es" : "en"));
    const changed = now !== this.language;
    this.language = now;
    this.t = words[now];
    this.frame.lang = now;
    if (changed) for (const work of this.renamers) work();
    this.draw();
    if (this.can("texts.get")) {
      const { texts } = await this.host.texts.get({ language: now }).catch(() => ({ texts: {} }));
      if (this.language === now) this.texts = texts;
    }
  }

  // ---- What went wrong

  errorText(error: unknown) {
    const code = (error as HostError)?.code;
    if (code === undefined) console.error(error);
    return this.texts[`error.${code}`] ?? this.texts["error.E_INTERNAL"] ?? this.t.unknown;
  }
  /** Says it, unless the person stopped it or the whole engine is gone, which has its own place. */
  fail(error: unknown, about?: string) {
    const { code, message } = error as HostError;
    if (this.disposed || code === "E_CANCELLED" || code === "E_ENDED") return;
    const text = [about, this.errorText(error), code === "E_IO" ? message : ""].filter(Boolean).join(" ");
    this.layers.notice(text, { bad: true, key: `${code}-${about ?? ""}` });
  }

  // ---- The end

  onEnd(work: () => unknown) {
    this.ends.push(work);
  }
  listen: Host["on"] = (name, listener) => {
    const off = this.host.on(name, (data) => {
      if (!this.disposed) listener(data);
    });
    this.ends.push(off);
    return off;
  };
  async end() {
    this.disposed = true;
    for (const work of this.ends.reverse()) {
      try {
        await work();
      } catch {
        // The host may be gone already. The rest is closed all the same.
      }
    }
  }
}
