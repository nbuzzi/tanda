// Plan, run, test and undo, with the questions before them. The engine decides what is allowed; here the person is asked and hears what came out.
import type { App } from "./app.ts";
import type { Doc } from "./docs.ts";
import { h, icon, nameOf } from "./dom.ts";
import { showTests } from "./editor.ts";
import type { Change, Ended, HostError, Path, Permission, Problem, Question, Tested } from "./host";

export type What = "plan" | "run" | "test";
export interface Job {
  what: What;
  tag: string;
  path: Path;
  waiting: boolean;
  stop: AbortController;
}
/** What the panel shows about the last program */
export interface Result {
  what: "plan" | "run" | "undo";
  path: Path;
  /** null: it is still going */
  ended: Ended | null;
  /** The call did not happen, or was stopped: a sentence for the person */
  refused?: string;
  /** Programs that had started before it was stopped */
  ran?: string[];
  changes?: Change[];
  printed: string;
}
export interface Tests {
  path: Path;
  /** What the text was. When it is another one now, the results are old. */
  text: string;
  tests: Tested[];
  problems: Problem[];
  running: boolean;
  refused?: string;
}

const SHOWN = 1_000_000;

export class Programs {
  job: Job | null = null;
  result: Result | null = null;
  tests: Tests | null = null;
  /** A line was printed. */
  printed: (text: string) => void = () => {};
  private number = 0;

  constructor(private readonly app: App) {
    app.listen("program.printed", ({ tag, lines }) => {
      if (tag !== this.job?.tag || !this.result || this.result.printed.length > SHOWN) return;
      const text = lines.map((line) => `${line}\n`).join("");
      this.result.printed += text;
      this.printed(text);
    });
    app.listen("program.tested", ({ tag, test }) => {
      if (tag !== this.job?.tag || !this.tests) return;
      this.tests.tests.push(test);
      app.draw();
    });
    app.listen("permissions.asked", (question) => {
      if (question.tag === this.job?.tag) void this.permit(question, this.job);
    });
    app.onEnd(() => this.job?.stop.abort());
  }

  /** Nothing runs before this. false: the person said no. */
  async trust(): Promise<boolean> {
    const { app } = this;
    if (app.folder?.trusted) return true;
    if (!app.folder || !app.can("trust.ask", "trust.answer")) return false;
    try {
      const { folder, words, token } = await app.host.trust.ask({});
      const yes = await app.layers.ask({
        title: app.t.trustTitle(folder.name),
        body: [h("p", { class: "place" }, folder.place), h("p", {}, words[app.language])],
        choices: [
          { text: app.t.trustNo, value: false },
          { text: app.t.trustYes, value: true, look: "main" },
        ],
        no: false,
        focus: false,
        kind: "serious",
      });
      if (app.disposed) return false;
      const answer = await app.host.trust.answer({ token, trust: yes });
      app.folder = answer.folder;
      if (yes) app.layers.notice(app.t.trustGiven, { key: "trust" });
      app.draw();
      return answer.folder.trusted;
    } catch (error) {
      app.fail(error);
      return false;
    }
  }
  async distrust() {
    const { app } = this;
    try {
      app.folder = (await app.host.trust.forget({})).folder;
      app.layers.notice(app.t.trustTaken, { key: "trust" });
      app.draw();
    } catch (error) {
      app.fail(error);
    }
  }

  private async permit({ tag, path, permissions, token }: Question, job: Job) {
    const { app } = this;
    const { t } = app;
    job.waiting = true;
    app.draw();
    const gone = new AbortController();
    const off = app.host.on("permissions.closed", (closed) => closed.tag === tag && gone.abort());
    const wide = permissions.some(({ reach }) => reach === "all");
    const answer = await app.layers.ask<"no" | "once" | "folder">({
      title: t.askTitle(nameOf(path)),
      body: [
        h("ul", { class: "wants" }, ...permissions.map((permission) => want(app, permission))),
        wide ? h("p", { class: "wide" }, icon("warn"), t.reachAll) : "",
        h("p", {}, job.what === "plan" ? t.askPlan : t.askRun),
        h("p", { class: "soft" }, t.askFolderNote),
      ],
      choices: [
        { text: t.askNo, value: "no" },
        { text: t.askOnce, value: "once", look: "main" },
        { text: t.askFolder, value: "folder" },
      ],
      no: "no",
      focus: "no",
      kind: "serious",
      signal: gone.signal,
    });
    off();
    job.waiting = false;
    app.draw();
    if (gone.signal.aborted || app.ended) return;
    await app.host.permissions.answer({ token, answer }).catch((error) => app.fail(error));
  }

  async start(what: What, doc: Doc | null = this.app.docs.program) {
    const { app } = this;
    const { t } = app;
    if (!app.can(`program.${what}`)) return;
    if (!doc) return void app.layers.notice(t.needsProgram, { key: "program" });
    if (this.job) return void app.layers.notice(app.errorText({ code: "E_BUSY" }), { key: "program" });
    if (!(await this.trust()) || this.job || app.disposed) return;
    const job: Job = { what, tag: `${app.id}-${++this.number}`, path: doc.path, waiting: false, stop: new AbortController() };
    const text = doc.state.doc.toString();
    this.job = job;
    if (what === "test") {
      this.tests = { path: doc.path, text, tests: [], problems: [], running: true };
      showTests(app, doc, null);
    } else this.result = { what, path: doc.path, ended: null, printed: "" };
    app.panel.show(what === "test" ? "tests" : "result", false);
    const words = { plan: t.planning, run: t.running, test: t.testing }[what];
    app.layers.say(words(nameOf(doc.path)));
    const input = { tag: job.tag, path: doc.path, text };
    const options = { signal: job.stop.signal };
    try {
      if (what === "test") {
        const { tests, problems } = await app.host.program.test(input, options);
        this.tests = { path: job.path, text, tests, problems, running: false };
        const open = app.docs.find(job.path);
        if (open && open.state.doc.toString() === text) showTests(app, open, tests);
        app.layers.say(problems.length ? t.testsRefused : tests.length ? t.testsSum(...this.sum(tests)) : t.testsNone);
      } else {
        const ended = await app.host.program[what](input, options);
        this.result = { what, path: job.path, ended, changes: ended.changes, printed: ended.printed };
        const { ok, changes } = ended;
        const name = nameOf(job.path);
        app.layers.say(ok ? `${what === "plan" ? t.planDone(name) : t.runDone(name)}. ${changes.length ? t.fileCount(changes.length) : ""}` : what === "plan" ? t.planFailed(name) : t.runFailed(name));
        if (what === "plan" && ok && changes.length) app.changes.show({ how: "plan", path: job.path, text, changes });
        else if (what === "run" && ok) app.changes.old();
      }
    } catch (error) {
      if (app.disposed) return;
      const { code, data } = error as HostError;
      const refused = code === "E_CANCELLED" ? t.stopped : code === "E_DENIED" ? t.denied : app.errorText(error);
      if (what === "test") this.tests = { path: job.path, text, tests: this.tests?.tests ?? [], problems: [], running: false, refused };
      else this.result = { what, path: job.path, ended: null, refused, ran: data?.ran ?? [], printed: this.result?.printed ?? "" };
      app.layers.say(refused);
    } finally {
      if (this.job === job) this.job = null;
      app.draw();
    }
  }
  sum(tests: Tested[]): [ok: number, bad: number] {
    const ok = tests.filter((test) => test.ok).length;
    return [ok, tests.length - ok];
  }
  stop() {
    this.job?.stop.abort();
  }

  async undo() {
    const { app } = this;
    const { t } = app;
    if (!app.can("program.undo")) return;
    if (!app.folder?.trusted && !(await this.trust())) return;
    try {
      const { changes } = await app.host.program.undo({});
      this.result = { what: "undo", path: this.result?.path ?? "", ended: null, changes, printed: "" };
      app.layers.notice(t.undone(changes.length), { key: "undo" });
      app.panel.show("result", false);
      app.changes.show({ how: "undo", path: this.result.path, text: "", changes });
    } catch (error) {
      const { code } = error as HostError;
      if (code === "E_NOT_FOUND") app.layers.notice(t.undoNothing, { key: "undo" });
      else if (code === "E_CHANGED") app.layers.notice(t.undoChanged, { bad: true, key: "undo" });
      else app.fail(error);
    }
    app.draw();
  }

  clear() {
    this.stop();
    this.result = null;
    this.tests = null;
  }
}

/** One permission in words. They come from the engine and stay whole. */
export function want(app: App, { kind, words, reach }: Permission) {
  return h("li", { class: `want ${reach}` }, icon(({ write: "file", read: "file", exec: "terminal", net: "link", listen: "link", env: "settings", lib: "settings" } as const)[kind] ?? "file"), h("div", {}, h("strong", {}, words[app.language]), h("small", {}, app.t.reach[reach])));
}
