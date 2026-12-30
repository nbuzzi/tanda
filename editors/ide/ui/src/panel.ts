// Below the editor: what came out of a program, the problems, the tests, and the terminals.
import type { App } from "./app.ts";
import { arrows, fill, h, icon, nameOf } from "./dom.ts";
import { repair, repairText } from "./editor.ts";
import type { Path, Problem } from "./host";
import type { Result } from "./programs.ts";
import { colors } from "./languages.ts";
import { painted } from "./rich.ts";

export type Part = "result" | "problems" | "tests" | "debug" | "terminal";

export class Panel {
  readonly element = h("div", { class: "panel", role: "region" });
  part: Part = "result";
  open = false;
  private readonly tabs = h("div", { class: "panel-tabs", role: "tablist" });
  private readonly head = h("div", { class: "panel-head" }, this.tabs);
  private readonly fold = h("button", { class: "bare" });
  private readonly body = h("div", { class: "panel-body", role: "tabpanel", id: "panel-body", tabindex: "-1" });
  private readonly result = h("div", { class: "result" });
  private readonly printed = h("pre", { class: "printed" });
  private readonly problems = h("div", { class: "problems" });
  private readonly tests = h("div", { class: "tests" });
  private readonly debugView = h("div", { class: "debug-view" });
  private drawn: Result | null = null;
  private last = "";

  constructor(private readonly app: App) {
    this.head.append(this.fold);
    this.element.append(this.head, this.body);
    this.fold.addEventListener("click", () => this.toggle());
    arrows(this.tabs, "[role=tab]", "across", (tab) => tab.click());
    arrows(this.problems, ".problem-go", "down");
    app.programs.printed = (text) => {
      const below = this.body.scrollHeight - this.body.scrollTop - this.body.clientHeight < 40;
      this.printed.append(text);
      if (this.printed.hidden) app.draw();
      if (below) this.body.scrollTop = this.body.scrollHeight;
    };
    app.onDraw(() => this.draw());
  }

  show(part: Part, focus = true) {
    this.part = part;
    this.open = true;
    if (part === "terminal") this.app.terminals.restyle();
    this.app.draw();
    if (focus) queueMicrotask(() => queueMicrotask(() => this.focus()));
  }
  toggle() {
    this.open = !this.open;
    this.app.draw();
    if (!this.open && this.body.contains(this.app.root.activeElement)) this.app.docs.focus();
  }
  focus() {
    if (this.part === "terminal") return this.app.terminals.focus();
    (this.body.querySelector<HTMLElement>("button") ?? this.tabs.querySelector<HTMLElement>("[aria-selected=true]"))?.focus();
  }

  private draw() {
    const { app } = this;
    const { t } = app;
    this.element.setAttribute("aria-label", t.panel);
    const wrong = [...app.server.mistakes.values()].reduce((n, all) => n + all.length, 0);
    const bad = app.programs.tests?.tests.filter((test) => !test.ok).length ?? 0;
    const parts: [Part, string, number, boolean][] = [
      ["result", t.result, 0, app.can("program.run") || app.can("program.plan")],
      ["problems", t.problems, wrong, app.can("language.start")],
      ["tests", t.testsTab, bad, app.can("program.test")],
      ["debug", t.debugTab, app.debug.allBreakpoints().length, app.can("debug.start")],
      ["terminal", t.terminal, 0, app.can("terminal.open") || this.part === "terminal"],
    ];
    const there = parts.filter(([, , , yes]) => yes);
    this.element.hidden = !there.length || !this.app.folder;
    if (!there.length) return;
    if (!there.some(([part]) => part === this.part)) this.part = there[0][0];
    fill(
      this.tabs,
      ...there.map(([part, text, count]) =>
        h(
          "button",
          {
            role: "tab",
            id: `panel-${part}`,
            "aria-selected": String(part === this.part && this.open),
            "aria-controls": "panel-body",
            tabindex: part === this.part ? "0" : "-1",
            "data-key": part,
            on: { click: () => (this.open && this.part === part ? undefined : this.show(part, false)) },
          },
          text,
          count ? h("span", { class: "count" }, count) : null,
        ),
      ),
    );
    this.fold.setAttribute("aria-expanded", String(this.open));
    this.fold.setAttribute("aria-label", t.panel);
    this.fold.title = t.panel;
    this.fold.replaceChildren(icon(this.open ? "down" : "up"));
    this.body.hidden = !this.open;
    this.body.setAttribute("aria-labelledby", `panel-${this.part}`);
    this.body.classList.toggle("bare-body", this.part === "terminal");
    if (!this.open) return;
    const now = { result: this.result, problems: this.problems, tests: this.tests, debug: this.debugView, terminal: app.terminals.element }[this.part];
    if (this.body.firstChild !== now) this.body.replaceChildren(now);
    if (this.part === "result") this.drawResult();
    if (this.part === "problems") this.drawProblems();
    if (this.part === "tests") this.drawTests();
    if (this.part === "debug") this.drawDebug();
  }

  // ---- Result

  private drawResult() {
    const { app } = this;
    const { t } = app;
    const { result, job } = app.programs;
    const others = app.docs.unsaved.filter((doc) => doc.path !== result?.path).length;
    const undo = app.can("program.undo") && !job && app.folder?.trusted;
    const key = JSON.stringify([app.language, job && [job.what, job.waiting], others, undo, result?.refused, result?.ended?.milliseconds, Boolean(result?.printed)]);
    if (this.drawn === result && this.last === key) return;
    if (this.drawn !== result) this.printed.replaceChildren(result?.printed ?? "");
    this.drawn = result;
    this.last = key;
    this.printed.hidden = !result?.printed;
    if (!result) return fill(this.result, h("div", { class: "blank" }, h("p", {}, t.resultEmpty), h("p", { class: "soft" }, t.resultHow)));
    const name = nameOf(result.path);
    const { ended, refused, changes = [], ran = ended?.ran ?? [] } = result;
    const going = job && job.what !== "test" && !ended && !refused;
    const plan = result.what === "plan";
    const title = going
      ? job.waiting ? t.waiting : (plan ? t.planning : t.running)(name)
      : result.what === "undo" ? t.changesUndo
      : refused ? t.notRun(name)
      : ended!.ok ? (plan ? t.planDone : t.runDone)(name)
      : (plan ? t.planFailed : t.runFailed)(name);
    const good = ended?.ok || result.what === "undo";
    fill(
      this.result,
      h(
        "div",
        { class: `outcome ${going ? "going" : good ? "good" : "bad"}` },
        going ? h("span", { class: "spin", "aria-hidden": "true" }) : icon(good ? "test" : refused ? "stop" : "fail"),
        h("h2", {}, title),
        ended ? h("small", {}, t.milliseconds(ended.milliseconds)) : null,
        going ? h("button", { class: "button", "data-key": "stop", on: { click: () => app.programs.stop() } }, icon("stop"), t.stop) : null,
        changes.length
          ? h("button", { class: "button", "data-key": "changes", on: { click: () => app.changes.show({ how: result.what, path: result.path, text: app.docs.find(result.path)?.state.doc.toString() ?? "", changes }) } }, t.seeChanges(changes.length))
          : null,
        result.what === "run" && changes.length && undo ? h("button", { class: "button", "data-key": "undo", on: { click: () => void app.programs.undo() } }, icon("undo"), t.undo) : null,
      ),
      others && result.what !== "undo" ? h("p", { class: "aside" }, icon("warn"), t.unsavedNote(others), h("button", { class: "link", "data-key": "save", on: { click: () => void app.docs.saveAll() } }, t.saveAll)) : null,
      refused ? h("p", {}, refused) : null,
      ...(ended?.problems ?? []).map((problem) => this.problem(result.path, problem)),
      ran.length ? h("div", { class: "aside" }, icon("warn"), h("div", {}, refused ? t.stoppedRan : t.ran, h("ul", {}, ...ran.map((one) => h("li", {}, h("code", {}, one)))))) : null,
      result.printed ? h("h3", {}, t.printed) : null,
      this.printed,
      ended?.value ? h("h3", {}, t.answer) : null,
      ended?.value ? h("pre", { class: "answer" }, ended.value) : null,
      ended?.ok && !ended.value && !result.printed && !changes.length ? h("p", { class: "soft" }, t.noAnswer) : null,
      ended?.ok && !changes.length ? h("p", { class: "soft" }, plan ? t.noChanges : t.noChangesRun) : null,
    );
  }

  private problem(path: Path, { code, message, line, column, fix, file }: Problem) {
    const { app } = this;
    return h(
      "div",
      { class: "problem" },
      h("b", { class: "code" }, code),
      h("div", {}, h("p", {}, message), fix ? h("pre", { class: "fix" }, fix) : null),
      line !== null ? h("button", { class: "link", "data-key": `${code}-${line}`, on: { click: () => void app.docs.visit(file ?? path, { line, column: column ?? 1 }) } }, file ? `${file}: ` : "", app.t.goToLine(line)) : null,
    );
  }

  // ---- Problems

  private drawProblems() {
    const { app } = this;
    const { t } = app;
    const all = [...app.server.mistakes].filter(([, mistakes]) => mistakes.length);
    if (!all.length) return fill(this.problems, h("div", { class: "blank" }, h("p", {}, t.problemsEmpty)));
    fill(
      this.problems,
      ...all.map(([path, mistakes]) =>
        h(
          "section",
          { "aria-label": path },
          h("h3", {}, path),
          ...mistakes.map((mistake, i) => {
            const { start, end } = mistake.range;
            const doc = app.docs.find(path);
            return h(
              "div",
              { class: "problem" },
              h(
                "button",
                { class: "problem-go", "data-key": `${path}-${i}`, on: { click: () => void app.docs.visit(path, { line: start.line + 1, column: start.character + 1, end: end.line === start.line ? end.character + 1 : undefined }) } },
                h("b", { class: "code" }, String(mistake.code ?? "")),
                h("span", {}, mistake.message),
                h("small", {}, t.goToLine(start.line + 1)),
              ),
              doc && mistake.repair
                ? h("button", { class: "button small", "data-key": `${path}-${i}-repair`, on: { click: () => repair(app, doc, mistake) } }, `${t.repair}: `, h("code", {}, repairText(doc, mistake.repair)))
                : null,
            );
          }),
        ),
      ),
    );
  }

  // ---- Tests

  private drawTests() {
    const { app } = this;
    const { t } = app;
    const { tests } = app.programs;
    if (!tests) return fill(this.tests, h("div", { class: "blank" }, h("p", {}, t.testsEmpty)));
    const name = nameOf(tests.path);
    const [ok, bad] = app.programs.sum(tests.tests);
    const text = app.docs.find(tests.path)?.state.doc.toString();
    const old = text !== undefined && text !== tests.text && !tests.running;
    const title = tests.running ? (app.programs.job?.waiting ? t.waiting : t.testing(name)) : tests.refused ? t.notRun(name) : tests.problems.length ? t.testsRefused : tests.tests.length ? `${name}: ${t.testsSum(ok, bad)}` : t.testsNone;
    const good = !bad && !tests.refused && !tests.problems.length;
    const example = 'test "' + (app.language === "es" ? "suma" : "adds") + '" {\n  assert 1 + 1 == 2;\n}';
    fill(
      this.tests,
      h(
        "div",
        { class: `outcome ${tests.running ? "going" : good ? "good" : "bad"}` },
        tests.running ? h("span", { class: "spin", "aria-hidden": "true" }) : icon(good ? "test" : "fail"),
        h("h2", {}, title),
        old ? h("small", {}, t.testOld) : null,
        tests.running
          ? h("button", { class: "button", "data-key": "stop", on: { click: () => app.programs.stop() } }, icon("stop"), t.stop)
          : app.docs.find(tests.path)
            ? h("button", { class: "button", "data-key": "again", on: { click: () => void app.programs.start("test", app.docs.find(tests.path)) } }, icon("reload"), t.tests)
            : null,
      ),
      tests.refused ? h("p", {}, tests.refused) : null,
      ...tests.problems.map((problem) => this.problem(tests.path, problem)),
      !tests.running && !tests.tests.length && !tests.refused && !tests.problems.length ? h("div", {}, h("p", { class: "soft" }, t.testsExample), h("pre", { class: "answer" }, ...painted(example, colors(example, "a.tanda")))) : null,
      h(
        "ul",
        { class: "test-list" },
        ...tests.tests.map((test, i) =>
          h(
            "li",
            { class: test.ok ? "good" : "bad" },
            icon(test.ok ? "test" : "fail"),
            h("button", { class: "test-name", "data-key": `test-${i}`, on: { click: () => void app.docs.visit(tests.path, { line: test.line }) } }, h("span", { class: "unseen" }, `${test.ok ? t.testOk : t.testBad}: `), test.name),
            h("small", {}, t.goToLine(test.line)),
            test.problem ? this.problem(tests.path, test.problem) : null,
            test.printed ? h("pre", { class: "printed" }, test.printed) : null,
          ),
        ),
      ),
    );
  }

  // ---- Debug

  private drawDebug() {
    const { app } = this;
    const { t, debug } = app;
    const frame = debug.frames[debug.selectedFrame];
    const bps = debug.allBreakpoints();
    const state = debug.paused
      ? t.pausedAt(debug.activeLine ?? 1)
      : debug.running
        ? t.debugRunning(nameOf(debug.activePath ?? ""))
        : debug.lastEnded
          ? (debug.lastEnded.ok ? t.debugEndedOk : t.debugEndedFail)(nameOf(debug.lastEnded.path))
          : t.debugEmpty;
    fill(
      this.debugView,
      h(
        "div",
        { class: "debug-status" },
        debug.paused ? icon("debug") : debug.running ? h("span", { class: "spin", "aria-hidden": "true" }) : null,
        h("strong", {}, state),
        debug.paused
          ? h(
              "div",
              { class: "debug-bar" },
              h("button", { class: "button small main", "data-key": "dbg-continue", on: { click: () => void debug.resume("continue") } }, icon("run"), t.continueRun),
              h("button", { class: "button small", "data-key": "dbg-over", on: { click: () => void debug.resume("stepOver") } }, icon("stepOver"), t.stepOver),
              h("button", { class: "button small", "data-key": "dbg-in", on: { click: () => void debug.resume("stepIn") } }, icon("stepIn"), t.stepIn),
              h("button", { class: "button small", "data-key": "dbg-out", on: { click: () => void debug.resume("stepOut") } }, icon("stepOut"), t.stepOut),
              h("button", { class: "button small danger", "data-key": "dbg-stop", on: { click: () => void debug.stop() } }, icon("stop"), t.stop),
            )
          : debug.running
            ? h("button", { class: "button small danger", "data-key": "dbg-stop", on: { click: () => void debug.stop() } }, icon("stop"), t.stop)
            : null,
      ),
      h(
        "div",
        { class: "debug-columns" },
        h(
          "section",
          { "aria-label": t.callStack },
          h("h3", {}, t.callStack),
          debug.frames.length
            ? h(
                "ul",
                { class: "debug-list" },
                ...debug.frames.map((f, i) =>
                  h(
                    "li",
                    {},
                    h(
                      "button",
                      {
                        class: i === debug.selectedFrame ? "now" : "",
                        "data-key": `frame-${i}`,
                        on: { click: () => debug.selectFrame(i) },
                      },
                      h("span", { class: "code" }, f.fnName),
                      h("small", {}, t.goToLine(f.line)),
                    ),
                  ),
                ),
              )
            : h("p", { class: "soft" }, "—"),
        ),
        h(
          "section",
          { "aria-label": t.variables },
          h("h3", {}, t.variables),
          frame?.vars.length
            ? h(
                "ul",
                { class: "debug-vars" },
                ...frame.vars.map((v) =>
                  h(
                    "li",
                    {},
                    h("span", { class: "code var-name" }, v.name),
                    h("span", { class: "code var-type" }, v.typeName),
                    h("span", { class: "code var-val" }, v.valueText),
                  ),
                ),
              )
            : h("p", { class: "soft" }, t.noVariables),
        ),
        h(
          "section",
          { "aria-label": t.breakpoints },
          h("h3", {}, t.breakpoints),
          bps.length
            ? h(
                "ul",
                { class: "debug-list" },
                ...bps.map(({ path, line }) =>
                  h(
                    "li",
                    { class: "bp-row" },
                    h(
                      "button",
                      { "data-key": `bp-${path}-${line}`, on: { click: () => void app.docs.visit(path, { line }) } },
                      h("span", { class: "bp-dot", "aria-hidden": "true" }),
                      h("span", { class: "code" }, `${nameOf(path)}:${line}`),
                    ),
                    h(
                      "button",
                      { class: "bare", "aria-label": `${t.remove} ${path}:${line}`, on: { click: () => debug.removeBreakpoint(path, line) } },
                      icon("close"),
                    ),
                  ),
                ),
              )
            : h("p", { class: "soft" }, t.noBreakpoints),
        ),
      ),
    );
  }

  clear() {
    this.drawn = null;
    this.last = "";
  }
}
