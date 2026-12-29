// The page /playground/: what is in Playground.astro comes to life here. Everything that a program or an address brings is shown as text
// and never as HTML.
import url from "./tanda.wasm?url";
import { clip } from "./clip.mjs";
import { editor } from "./editor.mjs";
import { PROGRAM, pack, plain, readProject, unpack, wrongName } from "./project.mjs";
import { runner } from "./runner.mjs";
import { words } from "./words.mjs";

/** More than this makes a page slow: files in the list, and changes under a result. */
const LISTED = 500;
const CHANGES = 100;
const LARGEST_FILE = 5 << 20;
/** Longer addresses are cut by some programs, and not taken by some browsers. */
const LONG = 8_000;
const TOO_LONG = 1_000_000;
const KEPT = "tanda.playground";

const root = document.getElementById("playground");
const { lang, first, programs: folder, install } = JSON.parse(root.querySelector("[data-start]").textContent);
const text = words[lang];
const at = (name) => root.querySelector(`[data-at="${name}"]`);
const fill = (text, values) => text.replace(/\{(\w+)\}/g, (_, name) => values[name]);
const many = new Intl.PluralRules(lang);
const number = (n) => n.toLocaleString(lang);
const count = (forms, n) => fill(forms[many.select(n)] ?? forms.other, { n: number(n) });

/** `make("p.error", "text", child)` */
function make(what, ...inside) {
  const [tag, ...names] = what.split(".");
  const element = document.createElement(tag);
  if (names.length) element.className = names.join(" ");
  element.append(...inside.filter((item) => item !== undefined && item !== ""));
  return element;
}
function button(label, act, look = "plain") {
  const element = make(`button.${look}`, label);
  element.type = "button";
  element.addEventListener("click", act);
  return element;
}

const machine = runner(new URL(url, location.href).href);

// ---- The project

/** By path: {text} or {base64}. */
let files = new Map();
let source = "";
/** The path that is in the editor. The program has the name PROGRAM. */
let open = PROGRAM;
/** The state of the editor for each file that was open, with its history. */
let states = new Map();
/** What the last run did to each file, for the list. */
let marks = new Map();
/** The files before the last run. */
let before;
/** Is there something that the person wrote? */
let own = false;
let running = false;
/** The page opened with its own example, and its plan was not shown yet. */
let greets = false;
/** What was asked for while that plan was made. */
let next;
let problems = [];
/** Counts the versions of the program, so that an answer about an old one is not used. */
let version = 0;

const project = () => ({
  source,
  files: [...files].map(([path, file]) => ({ path, ...file })),
  ...(at("args").value && { args: at("args").value }),
  ...(at("stdin").value && { stdin: at("stdin").value }),
});

const field = editor(at("editor"), {
  leave: text.leave,
  name: (path) => (path === PROGRAM ? text.program : fill(text.editor, { name: path })),
  changed: edited,
  keys: [
    { key: "Mod-Enter", run: () => (start("run"), true) },
    { key: "Mod-Shift-Enter", run: () => (start("plan"), true) },
    { key: "Mod-Alt-Enter", run: () => (start("test"), true) },
  ],
});

function edited(now) {
  if (open === PROGRAM) {
    source = now;
    changedProgram();
  } else {
    // The editor has only one kind of line end. A file keeps the one that it had.
    const crlf = /\r\n/.test(files.get(open)?.text ?? "");
    files.set(open, { text: crlf ? now.replace(/\n/g, "\r\n") : now });
    forgetRun();
  }
  mine();
}

/** The person changed something: the example is not the example any more, and the address does not say what is here. */
function mine() {
  own = true;
  // A file may be one that the program takes in.
  if (/\buse\s+"/.test(source)) changedProgram();
  at("own").hidden = false;
  at("example").value = "";
  if (location.hash) window.history.replaceState(null, "", location.pathname + location.search);
  keep();
}

let keeping;
function keep() {
  clearTimeout(keeping);
  keeping = setTimeout(keepNow, 400);
}
function keepNow() {
  clearTimeout(keeping);
  if (!own) return;
  try {
    localStorage.setItem(KEPT, JSON.stringify(project()));
  } catch {
    // It is full or not allowed. The page works without it.
  }
}
addEventListener("pagehide", keepNow);

function kept() {
  try {
    return readProject(JSON.parse(localStorage.getItem(KEPT)));
  } catch {
    return undefined;
  }
}

/** Shows another project. What the person wrote can be taken back. */
function use(next, { say, example = "", isOwn = false }) {
  const last = own ? project() : undefined;
  if (last) keepNow();
  if (running) machine.stop();
  source = next.source.replace(/\r\n?/g, "\n");
  files = new Map(next.files.map(({ path, ...file }) => [path, file]));
  at("args").value = next.args ?? "";
  at("stdin").value = next.stdin ?? "";
  [states, marks, before, own, greets] = [new Map(), new Map(), undefined, isOwn, false];
  at("own").hidden = !isOwn;
  at("example").value = example;
  show(PROGRAM);
  changedProgram();
  clearResult();
  const back = () => {
    if (location.hash) window.history.replaceState(null, "", location.pathname + location.search);
    use(last, { isOwn: true });
  };
  message(say, last && [text.back, back]);
}

// ---- Messages

/** One line under the buttons, which screen readers say. */
function message(say = "", action) {
  const place = at("message");
  place.replaceChildren(...(say ? [make("span", say)] : []));
  if (say && action) place.append(" ", button(action[0], action[1]));
}

// ---- The list of files

function show(path) {
  if (states.size && (open === PROGRAM || files.has(open))) states.set(open, field.now());
  open = path;
  const file = files.get(path);
  const binary = path !== PROGRAM && file?.text === undefined;
  at("editor").hidden = binary;
  at("binary").hidden = !binary;
  if (binary) {
    at("binary").textContent = fill(text.binary, { size: number(atob(file?.base64 ?? "").length) });
    const kind = path.match(/\.(bmp|gif|jpe?g|png|webp)$/i)?.[1].toLowerCase();
    if (kind && file) {
      const image = new Image();
      image.alt = path;
      image.src = `data:image/${kind === "jpg" ? "jpeg" : kind};base64,${file.base64}`;
      at("binary").append(image);
    }
  }
  else {
    if (!states.has(path)) states.set(path, field.state(path === PROGRAM ? source : file.text, path, path === PROGRAM));
    field.show(states.get(path));
  }
  at("open").textContent = path;
  at("file-tools").hidden = path === PROGRAM;
  closeForm();
  list();
  if (path === PROGRAM) mark();
}

function list() {
  const item = (path) => {
    const mark = marks.get(path);
    const element = button("", () => show(path), "file");
    if (path === open) element.setAttribute("aria-current", "true");
    element.append(make("span.path", path));
    if (mark) element.append(make(`span.mark.${mark}`, text.kinds[mark]));
    return make("li", element);
  };
  const names = [...files.keys()].sort();
  const some = names.slice(0, LISTED);
  if (files.has(open) && !some.includes(open)) some.unshift(open);
  at("files").replaceChildren(...[PROGRAM, ...some].map(item));
  if (names.length > some.length) at("files").append(make("li.quiet", count(text.moreFiles, names.length - some.length)));
}

/** After a change by hand the last run cannot be taken back any more. */
function forgetRun() {
  before = undefined;
  at("undo")?.remove();
}

let named;
function openForm(path) {
  named = path;
  at("form").hidden = false;
  at("path").value = path ?? "";
  at("submit").textContent = path ? text.save : text.create;
  at("wrong").textContent = "";
  at("path").removeAttribute("aria-invalid");
  at("path").focus();
}
function closeForm() {
  at("form").hidden = true;
}

at("form").addEventListener("submit", (event) => {
  event.preventDefault();
  const typed = at("path").value.trim();
  if (named && plain(typed) === named) return closeForm();
  const wrong = wrongName(typed, [...files.keys()].filter((path) => path !== named));
  if (wrong) {
    at("wrong").textContent = text[wrong];
    at("path").setAttribute("aria-invalid", "true");
    at("path").focus();
    return;
  }
  const path = plain(typed);
  if (named) {
    files.set(path, files.get(named));
    // The name is part of what a screen reader says about the field, so its state is made again.
    for (const map of [files, states, marks]) map.delete(named);
  } else files.set(path, { text: "" });
  forgetRun();
  mine();
  show(path);
  field.focus();
});
at("form").addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  closeForm();
  at(named ? "rename" : "add").focus();
});
at("cancel").addEventListener("click", () => {
  closeForm();
  at(named ? "rename" : "add").focus();
});
at("add").addEventListener("click", () => openForm());
at("rename").addEventListener("click", () => openForm(open));
at("remove").addEventListener("click", () => {
  const [path, file] = [open, files.get(open)];
  files.delete(path);
  states.delete(path);
  marks.delete(path);
  forgetRun();
  mine();
  show(PROGRAM);
  message(fill(text.deleted, { name: path }), [
    text.restore,
    () => {
      if (!wrongName(path, [...files.keys()])) files.set(path, file);
      mine();
      show(files.has(path) ? path : PROGRAM);
      message();
    },
  ]);
});
at("from-disk").addEventListener("change", async ({ target }) => {
  let last;
  const large = [];
  for (const file of target.files) {
    const path = plain(file.name);
    const others = [...files.keys()].filter((other) => other !== path);
    if (file.size > LARGEST_FILE) large.push(file.name);
    else if (path && !wrongName(path, others)) {
      const bytes = new Uint8Array(await file.arrayBuffer());
      files.set(path, contents(bytes));
      states.delete(path);
      last = path;
    }
  }
  target.value = "";
  if (last) {
    forgetRun();
    mine();
    show(last);
  }
  message(large.map((name) => fill(text.large, { name })).join(" "));
});

function contents(bytes) {
  try {
    const found = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
    if (!found.includes("\0")) return { text: found };
  } catch {
    // Not text
  }
  let letters = "";
  for (let i = 0; i < bytes.length; i += 8192) letters += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return { base64: btoa(letters) };
}

// ---- Mistakes

let checking;
function changedProgram() {
  version++;
  clearTimeout(checking);
  checking = setTimeout(check, 250);
  at("args-box").hidden = !/\bargs\s*\(/.test(source);
  at("stdin-box").hidden = !/\bstdin\s*\(/.test(source);
}

let loaded = false;
async function check() {
  const asked = version;
  if (!loaded) at("count").textContent = text.checking;
  const answer = await machine.ask({ do: "check", source, files: project().files });
  if (answer.ended === "load") return notLoaded();
  if (answer.ended || answer.broke) return asked === version && !running && answer.ended === "stop" ? changedProgram() : undefined;
  loaded = true;
  if (asked !== version) return;
  found(answer.problems);
  if (greets && !own && !answer.problems.length) greet();
}

/** The example shows at once what a program does here. A plan changes nothing. */
async function greet() {
  greets = false;
  next = "";
  await start("plan", true);
  const asked = next;
  next = undefined;
  if (asked) start(asked);
}

function notLoaded() {
  at("count").textContent = "";
  message(text.load, [text.retry, () => (message(), check())]);
}

const repairOf = ({ fix }) => fix && (fix.text ? fill(text.repair, { text: short(fix.text) }) : text.repairEmpty);
const short = (what) => (what.length > 60 ? `${what.slice(0, 57)}...` : what).replace(/\s*\n\s*/g, " ").trim();

function found(list, ran = false) {
  problems = list;
  mark();
  const items = list.map((problem) => {
    const item = make("li", make("p", make("strong", problem.code), ` ${problem.file ? `${problem.file}:${problem.line}: ` : ""}${problem.msg}`));
    const acts = make("p.acts");
    if (problem.from !== undefined && !problem.file) acts.append(button(fill(text.go, { line: problem.line }), () => goTo(problem)));
    if (problem.fix) acts.append(button(repairOf(problem), () => repair(problem), "act"));
    item.append(acts);
    return item;
  });
  at("problems").replaceChildren(...items);
  const say = list.length ? count(text.mistakes, list.length) : text.clean;
  if (at("count").textContent !== say) at("count").textContent = say;
  at("count").classList.toggle("bad", list.length > 0);
  at("repair-all").hidden = ran || list.filter(({ fix }) => fix).length < 2;
}

function mark() {
  if (open !== PROGRAM) return;
  field.mark(
    problems
      .filter(({ from }) => from !== undefined)
      .map((problem) => ({
        from: problem.from,
        to: problem.to,
        message: `${problem.code} ${problem.msg}`,
        repair: problem.fix && { label: repairOf(problem), run: () => repair(problem) },
      })),
  );
}

function goTo({ from }) {
  if (open !== PROGRAM) show(PROGRAM);
  field.go(from);
}

function repair(problem) {
  // The places are of the text that was checked. After a change they are gone, and the next answer brings new ones.
  if (!problems.includes(problem)) return;
  if (open !== PROGRAM) show(PROGRAM);
  const { from, to, text } = problem.fix;
  problems = [];
  field.replace({ from, to, insert: text });
  field.go(from + text.length);
}

at("repair-all").addEventListener("click", async () => {
  const asked = version;
  const answer = await machine.ask({ do: "fix", source, files: project().files });
  if (!answer.source || asked !== version) return;
  if (open !== PROGRAM) show(PROGRAM);
  field.replace({ from: 0, to: source.length, insert: answer.source });
  field.focus();
});

// ---- Running

async function start(what, quiet = false) {
  if (running) {
    if (next === "") next = what;
    return;
  }
  const asked = version;
  setRunning(true);
  if (!quiet) message();
  const ask = { do: what, ...project(), args: at("args-box").hidden ? [] : lines(at("args").value) };
  if (at("stdin-box").hidden) delete ask.stdin;
  else ask.stdin ??= "";
  const answer = await machine.ask(ask);
  setRunning(false);
  if (answer.ended === "load") {
    clearResult();
    return message(text.load, [text.retry, () => start(what)]);
  }
  if (answer.ended) {
    // Another program was opened while this one was running.
    if (asked !== version) return;
    changedProgram();
    return result(answer.ended === "stop" ? text.stopped : text.tooLong, "bad", []);
  }
  loaded = true;
  if (asked === version && (what !== "test" || answer.problems.length)) found(answer.problems, !/^[PC]/.test(answer.problems[0]?.code ?? "P"));
  if (what === "run" && answer.ok) take(answer);
  tell(what, answer, quiet);
}

const lines = (all) => all.replace(/\n$/, "").split("\n").filter((line, _, list) => line || list.length > 1);

function setRunning(now) {
  running = now;
  root.classList.toggle("running", now);
  for (const name of ["run", "plan", "test"]) at(name).setAttribute("aria-disabled", String(now));
  at("stop").hidden = !now;
  if (now) result(text.running, "", []);
  else if (at("stop") === document.activeElement) at("run").focus();
}

/** The files after a run. */
function take({ files: now, changes }) {
  forgetRun();
  marks = new Map();
  if (!now) return list();
  if (open !== PROGRAM && states.has(open)) states.set(open, field.now());
  before = { files };
  files = new Map(now.map(({ path, ...file }) => [path, file]));
  for (const { path, kind } of changes) marks.set(path.split(" -> ").at(-1), kind);
  afterFiles(before.files);
}

/** Files that did not change keep their history in the editor. */
function afterFiles(old) {
  for (const path of [...states.keys()]) {
    if (path !== PROGRAM && (files.get(path)?.text === undefined || files.get(path).text !== old.get(path)?.text)) states.delete(path);
  }
  if (own) keep();
  if (open === PROGRAM) return list();
  const next = files.has(open) ? open : PROGRAM;
  // `show` keeps the state of the open file, and this one is from before.
  if (!states.has(next)) states.set(next, field.state(next === PROGRAM ? source : (files.get(next).text ?? ""), next, next === PROGRAM));
  open = next;
  field.show(states.get(next));
  show(next);
}

function undo() {
  const old = files;
  files = before.files;
  marks = new Map();
  before = undefined;
  afterFiles(old);
  at("undo").remove();
  message(text.undone);
  at("run").focus();
}

// ---- The result

function result(say, look, parts, facts = "") {
  const head = at("said");
  head.className = `${head.className.replace(/ (good|bad)$/, "")}${look && ` ${look}`}`;
  head.textContent = say;
  at("facts").textContent = facts;
  at("result").replaceChildren(...parts);
}
const clearResult = () => result("", "", [make("p.quiet", text.empty)]);

function tell(what, answer, quiet) {
  const { ok, said, out, error, changes = [], tests, steps, ms, refused = [], dropped } = answer;
  const parts = [];
  for (const kind of refused) {
    const why = make("p.why", text.why[kind]);
    if (["exec", "net", "lib", "listen", "server", "window", "sound"].includes(kind)) why.append(" ", link(text.install, install));
    parts.push(why);
  }
  const facts = [];
  if (steps !== undefined) facts.push(count(text.steps, steps));
  if (ms !== undefined) facts.push(fill(text.ms, { n: ms.toLocaleString(lang, { maximumFractionDigits: ms < 10 ? 1 : 0 }) }));

  let say = what === "plan" ? text.planned : text.ended;
  if (tests?.length === 0) say = text.noTests;
  else if (tests) {
    const bad = tests.filter((test) => !test.ok).length;
    say = bad ? fill(text.testsBad, { bad: number(bad), n: number(tests.length) }) : count(text.testsGood, tests.length);
    parts.push(make("ul.tests", ...tests.map(oneTest)));
  } else if (!ok) {
    say = steps === undefined && !answer.broke ? text.refused : text.failed;
    if (out) parts.push(block(text.output, out));
    parts.push(block(text.error, error, "bad"));
  } else {
    if (said) parts.push(block(text.output, said));
    else if (!changes.length) parts.push(make("p.quiet", text.nothing));
    if (changes.length) {
      const head = make("div.head", make("h3", count(what === "plan" ? text.would : text.changes, changes.length)));
      if (before && what === "run") {
        const back = button(text.undo, undo);
        back.dataset.at = "undo";
        head.append(back);
      }
      parts.push(make("div.changes", head, ...changes.slice(0, CHANGES).map(oneChange)));
      if (changes.length > CHANGES) parts.push(make("p.quiet", count(text.moreFiles, changes.length - CHANGES)));
    }
  }
  if (dropped) parts.push(make("p.why", count(text.dropped, dropped)));
  result(say, ok ? "good" : "bad", parts, facts.join(", "));
  if (quiet) return;
  // On a small screen the result is under the program.
  const box = at("said").getBoundingClientRect();
  if (box.top > innerHeight - 80 || box.bottom < 0) {
    at("said").scrollIntoView({ block: "center", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  }
}

function link(label, href) {
  const element = make("a", label);
  element.href = href;
  return element;
}

/** A listing with its name and a button that copies all of it. */
function block(name, all, look = "") {
  const copy = button(text.copy, async () => {
    copy.textContent = (await toClipboard(all)) ? text.copied : text.notCopied;
    setTimeout(() => (copy.textContent = text.copy), 2000);
  });
  const { shown, left } = clip(all);
  const pre = make("pre", make("code", ...bands(shown)));
  scrolls(pre, name);
  const part = make(`div.block${look && `.${look}`}`, make("div.head", make("h3", name), copy), pre);
  if (left) part.append(make("p.quiet", fill(text.more, { n: number(left) })));
  return part;
}

/** Many short lines cost more than their letters: after some of them the rest is one piece. */
function bands(all) {
  const every = all.replace(/\n$/, "").split("\n");
  const rows = every.slice(0, 1000).map((line) => make("span.row", `${line}\n`));
  if (every.length > 1000) rows.push(make("span.rest", every.slice(1000).join("\n")));
  return rows;
}

/** What scrolls can be reached with the keyboard, and has a name. */
function scrolls(element, name) {
  element.tabIndex = 0;
  element.setAttribute("role", "region");
  element.setAttribute("aria-label", name);
}

function oneTest({ name, ok, error, printed }) {
  const item = make(`li.${ok ? "good" : "bad"}`, make("p", make("strong", ok ? text.passed : text.notPassed), ` ${name}`));
  if (error) {
    item.append(make("p", `${error.code} ${error.line ? `${error.line}:${error.column} ` : ""}${error.msg}`));
    if (error.line) item.append(button(fill(text.go, { line: error.line }), () => goTo({ from: placeOf(error) })));
  }
  if (printed?.length) item.append(block(text.output, printed.join("\n")));
  return item;
}

/** The place of a line and column, which counts letters and not units. */
function placeOf({ line, column }) {
  const all = source.split("\n");
  const start = all.slice(0, line - 1).reduce((sum, text) => sum + text.length + 1, 0);
  return start + [...(all[line - 1] ?? "")].slice(0, column - 1).join("").length;
}

function oneChange({ path, kind, added, removed, diff }) {
  const numbers = [added && `+${number(added)}`, removed && `-${number(removed)}`].filter(Boolean).join(" ");
  const head = make("summary", make(`span.mark.${kind}`, text.kinds[kind]), make("span.path", path), make("span.numbers", numbers));
  const part = make("details", head);
  part.open = true;
  // The first two lines are the name of the file, which is above already.
  const body = (diff ?? "").replace(/^---.*\n\+\+\+.*\n/, "");
  if (!body) {
    part.append(make("p.quiet", text.noDiff));
    return part;
  }
  const rows = body.replace(/\n$/, "").split("\n");
  const look = { "+": ".added", "-": ".removed", "@": ".place", "\\": ".place" };
  const pre = make("pre", make("code", ...rows.slice(0, 1000).map((row) => make(`span.row${look[row[0]] ?? ""}`, `${row.slice(0, 2000)}\n`))));
  scrolls(pre, path);
  part.append(pre);
  const left = body.length - rows.slice(0, 1000).join("\n").length;
  if (rows.length > 1000) part.append(make("p.quiet", fill(text.more, { n: number(left) })));
  return part;
}

// ---- Sharing

async function toClipboard(all) {
  try {
    await navigator.clipboard.writeText(all);
    return true;
  } catch {
    return false;
  }
}

async function share() {
  const packed = await pack(project());
  if (packed.length > TOO_LONG) return message(text.sharedNever);
  const hash = `#code=${packed}`;
  window.history.replaceState(null, "", hash);
  const long = location.href.length > LONG;
  const copied = await toClipboard(location.href);
  message(copied ? (long ? fill(text.sharedLong, { n: number(location.href.length) }) : text.shared) : text.sharedHere);
}

/** Opens what an address says: `#code=...`, a whole project, or `#example=cookbook/ID`, a program of a page. */
async function fromAddress() {
  const [, kind, value] = location.hash.match(/^#(code|example)=(.*)$/) ?? [];
  if (kind === "code") {
    const next = await unpack(value);
    if (next) use(next, { say: text.openedShared });
    else message(text.broken);
    return Boolean(next);
  }
  return kind === "example" && (await example(value));
}

/** A program of the documentation, with its files. */
async function example(name) {
  const [, page, id] = name.match(/^((?:es\/)?[\w-]+)\/(\w+)$/) ?? [];
  let list;
  try {
    const answer = page ? await fetch(`${folder}${page}.json`) : undefined;
    if (answer && !answer.ok && answer.status !== 404) throw new Error(answer.status);
    list = answer?.ok ? await answer.json() : [];
  } catch {
    message(text.load, [text.retry, () => example(name)]);
    return false;
  }
  const one = list.find((program) => program.id === id);
  if (!one) {
    message(text.gone);
    return false;
  }
  const inList = [...at("example").options].some((option) => option.value === name);
  use(one, { say: fill(text.opened, { name: one.title }), example: inList ? name : "" });
  return true;
}

// ---- The buttons

for (const what of ["run", "plan", "test"]) at(what).addEventListener("click", () => start(what));
at("stop").addEventListener("click", () => machine.stop());
at("share").addEventListener("click", share);
at("example").addEventListener("change", ({ target }) => {
  if (!target.value) return;
  window.history.replaceState(null, "", `#example=${target.value}`);
  example(target.value);
});
for (const name of ["args", "stdin"]) at(name).addEventListener("input", mine);
document.addEventListener("keydown", (event) => {
  if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey) || event.defaultPrevented || event.target.closest?.("dialog")) return;
  event.preventDefault();
  start(event.shiftKey ? "plan" : event.altKey ? "test" : "run");
});
addEventListener("hashchange", fromAddress);

const mineBefore = kept();
if (mineBefore) use(mineBefore, { isOwn: true });
if (!(await fromAddress()) && !mineBefore) {
  const said = [...at("message").childNodes];
  use(first.program, { example: first.name });
  greets = true;
  at("message").replaceChildren(...said);
}
root.classList.add("ready");
