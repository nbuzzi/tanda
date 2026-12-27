// Interactive debugger state and controls, wired to `debug.*` host calls and `debug.*` events.
import type { App } from "./app.ts";
import type { Doc } from "./docs.ts";
import { setBreakpoints as paintBreakpoints, setDebugLine } from "./editor.ts";
import type { DebugEnded, DebugFrame, Path } from "./host";

export class Debugger {
  readonly breakpoints = new Map<Path, Set<number>>();
  running = false;
  paused = false;
  activeTag: string | null = null;
  activePath: Path | null = null;
  activeLine: number | null = null;
  frames: DebugFrame[] = [];
  selectedFrame = 0;
  lastEnded: DebugEnded | null = null;
  private count = 0;

  constructor(private readonly app: App) {
    app.listen("debug.stopped", (event) => {
      if (this.activeTag && event.tag !== this.activeTag) return;
      this.running = true;
      this.paused = true;
      this.activePath = event.path;
      this.activeLine = event.line;
      this.frames = event.frames;
      this.selectedFrame = 0;
      this.paintActiveLine();
      app.panel.show("debug", false);
      if (event.path) void app.docs.visit(event.path, { line: event.line, column: event.column });
      app.draw();
    });
    app.listen("debug.ended", (event) => {
      if (this.activeTag && event.tag !== this.activeTag) return;
      this.running = false;
      this.paused = false;
      this.activeTag = null;
      this.activeLine = null;
      this.lastEnded = event;
      this.paintActiveLine();
      app.draw();
    });
    app.onEnd(() => {
      if (this.running && this.app.can("debug.stop")) void this.stop();
    });
  }

  linesOf(path: Path): number[] {
    return [...(this.breakpoints.get(path) ?? [])].sort((a, b) => a - b);
  }

  allBreakpoints(): { path: Path; line: number }[] {
    const out: { path: Path; line: number }[] = [];
    for (const [path, set] of this.breakpoints) {
      for (const line of [...set].sort((a, b) => a - b)) out.push({ path, line });
    }
    return out;
  }

  toggleBreakpoint(path: Path, line: number) {
    if (line < 1) return;
    let set = this.breakpoints.get(path);
    if (!set) {
      set = new Set();
      this.breakpoints.set(path, set);
    }
    if (set.has(line)) set.delete(line);
    else set.add(line);
    if (!set.size) this.breakpoints.delete(path);
    const doc = this.app.docs.find(path);
    const lines = this.linesOf(path);
    if (doc) paintBreakpoints(this.app, doc, lines);
    if (this.running && this.app.can("debug.breakpoints")) {
      void this.app.host.debug.breakpoints({ path, lines }).catch(() => {});
    }
    this.app.draw();
  }

  removeBreakpoint(path: Path, line: number) {
    const set = this.breakpoints.get(path);
    if (!set || !set.has(line)) return;
    this.toggleBreakpoint(path, line);
  }

  private paintActiveLine() {
    for (const doc of this.app.docs.all) {
      const line = this.paused && this.activePath === doc.path ? this.activeLine : null;
      setDebugLine(this.app, doc, line);
    }
  }

  async start(doc: Doc | null = this.app.docs.program) {
    const { app } = this;
    if (!doc || !app.can("debug.start") || this.running || app.programs.job) return;
    if (!(await app.programs.trust())) return;
    const tag = `${app.id}-d${++this.count}`;
    this.activeTag = tag;
    this.activePath = doc.path;
    this.activeLine = null;
    this.frames = [];
    this.selectedFrame = 0;
    this.lastEnded = null;
    this.running = true;
    this.paused = false;
    app.panel.show("debug", false);
    app.draw();
    try {
      const answer = await app.host.debug.start({
        tag,
        path: doc.path,
        text: doc.state.doc.toString(),
        breakpoints: this.linesOf(doc.path),
      });
      if (!answer.ok) {
        this.running = false;
        this.activeTag = null;
        app.draw();
      }
    } catch (error) {
      this.running = false;
      this.paused = false;
      this.activeTag = null;
      this.paintActiveLine();
      app.fail(error);
      app.draw();
    }
  }

  async resume(what: "continue" | "stepOver" | "stepIn" | "stepOut") {
    if (!this.paused || !this.app.can(`debug.${what}`)) return;
    this.paused = false;
    this.paintActiveLine();
    this.app.draw();
    await this.app.host.debug[what]({}).catch((error) => this.app.fail(error));
  }

  async stop() {
    if (!this.running || !this.app.can("debug.stop")) return;
    this.paused = false;
    this.paintActiveLine();
    await this.app.host.debug.stop({}).catch(() => {});
  }

  selectFrame(index: number) {
    const frame = this.frames[index];
    if (!frame) return;
    this.selectedFrame = index;
    if (this.activePath) void this.app.docs.visit(this.activePath, { line: frame.line, column: frame.column });
    this.app.draw();
  }

  clear() {
    this.running = false;
    this.paused = false;
    this.activeTag = null;
    this.activePath = null;
    this.activeLine = null;
    this.frames = [];
    this.selectedFrame = 0;
    this.lastEnded = null;
    this.breakpoints.clear();
  }
}
