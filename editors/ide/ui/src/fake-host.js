// @ts-check
// A host without a computer, for tests of the screen. It keeps the rules of the real one: trust, questions with a token that works once,
// versions of files, paths, limits, cancelling. What a program does is written down by the test; nothing is really run.
import protocol from "../../../../crates/ide/protocol.json" with { type: "json" };
import en from "../../../../crates/ide/texts/en.json" with { type: "json" };
import es from "../../../../crates/ide/texts/es.json" with { type: "json" };
import { groups, hostError, listeners } from "./calls.js";

/** @typedef {import("./host").Permission} Permission */
/** @typedef {{ signal?: AbortSignal }} Going */

const { limits } = protocol;
const words = {
  en: "Programs in this folder can change its files. Trust it only when you know where it comes from.",
  es: "Los programas de esta carpeta pueden cambiar sus archivos. Confiá en ella solo si sabés de dónde viene.",
};
const agent = `${JSON.stringify({ mcpServers: { tanda: { command: "tanda", args: ["mcp", "--ide"] } } }, null, 2)}\n`;
const agentWords = {
  en: ".mcp.json is changed. With it, Claude Code can run Tanda programs that read and change the files of this folder.",
  es: "Se cambia .mcp.json. Con eso, Claude Code puede correr programas de Tanda que leen y cambian los archivos de esta carpeta.",
};
const bytes = (/** @type {string} */ text) => new TextEncoder().encode(text).length;
const parent = (/** @type {string} */ path) => path.slice(0, Math.max(0, path.lastIndexOf("/")));
/** The last line says it when no end of line comes after it, as in Git. */
const lines = (/** @type {string} */ text) => (text === "" ? [] : (text.endsWith("\n") ? text.slice(0, -1) : `${text}\n\\ No newline at end of file`).split(/\n(?!\\ No newline at end of file$)/));

/** One hunk around everything that is different. @param {string} path @param {string | undefined} before @param {string | undefined} after */
function change(path, before, after) {
  const [a, b] = [lines(before ?? ""), lines(after ?? "")];
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) head++;
  let tail = 0;
  while (tail < a.length - head && tail < b.length - head && a[a.length - 1 - tail] === b[b.length - 1 - tail]) tail++;
  const from = Math.max(0, head - 3);
  const below = Math.min(3, tail);
  const removed = a.slice(head, a.length - tail);
  const added = b.slice(head, b.length - tail);
  const span = (/** @type {string[]} */ all) => {
    const count = all.length - tail + below - from;
    return `${count ? from + 1 : from},${count}`;
  };
  const diff = [
    before === undefined ? "--- /dev/null" : `--- a/${path}`,
    after === undefined ? "+++ /dev/null" : `+++ b/${path}`,
    `@@ -${span(a)} +${span(b)} @@`,
    ...a.slice(from, head).map((line) => ` ${line}`),
    ...removed.map((line) => `-${line}`),
    ...added.map((line) => `+${line}`),
    ...a.slice(a.length - tail, a.length - tail + below).map((line) => ` ${line}`),
  ];
  const kind = before === undefined ? "create" : after === undefined ? "delete" : "edit";
  return /** @type {import("./host").Change} */ ({ path, kind, added: added.length, removed: removed.length, diff: diff.join("\n") + "\n" });
}

/** @type {typeof import("./fake-host").fakeHost} */
export function fakeHost(options = {}) {
  /** @type {Map<string, string | Uint8Array>} */
  const files = new Map(Object.entries(options.files ?? {}));
  const links = new Map(Object.entries(options.links ?? {}));
  /** @type {Map<string, number>} */
  const versions = new Map();
  const folders = new Set([""]);
  const known = (/** @type {string} */ path) => {
    for (let at = parent(path); at; at = parent(at)) folders.add(at);
  };
  [...files.keys(), ...links.keys()].forEach(known);

  const make = (/** @type {string} */ name) => ({ id: `folder-${name}`, name, place: `/home/ana/${name}`, trusted: options.trusted ?? false });
  /** @type {import("./host").Folder | null} */
  let folder = options.folder === null ? null : make(options.folder ?? "shop");
  const recent = folder ? [folder] : [];
  /** @type {import("./host").Settings} */
  let settings = {
    language: "auto",
    theme: "dark",
    textSize: 100,
    shell: "bash",
    runSeconds: 60,
    workers: 1,
    native: false,
    agents: false,
    uiFont: "Inter",
    codeFont: "JetBrains Mono",
    ligatures: true,
    opacity: 100,
    blur: false,
    inlineSuggestions: true,
    aiProvider: "off",
    aiModel: "",
    aiUrl: "",
    ...options.settings,
  };
  let aiKey = "";
  const shells = [{ id: "bash", name: "Bash" }, { id: "sh", name: "sh" }];
  /** @type {Map<string, import("./host").Draft>} */
  const drafts = new Map();
  /** @type {(Permission & { id: string })[]} */
  let granted = [];
  /** @type {Map<string, any>} */
  const questions = new Map();
  /** @type {Map<string, any>} */
  const kept = new Map();
  /** @type {Map<string, { unread: number }>} */
  const terminals = new Map();
  /** @type {Map<string, string | undefined>[]} */
  const undo = [];
  /** @type {AbortController | null} */
  let program = null;
  let language = false;
  let ended = false;
  let number = 0;
  /** @type {() => void} */
  let finish = () => {};
  const { on, tell } = listeners();
  /** @type {Map<string, any[]>} */
  const failing = new Map();

  const next = (/** @type {string} */ what) => `${what}-${++number}`;
  /** @param {import("./host").ErrorCode} code @param {any} [data] */
  const fail = (code, data) => hostError(code, `the fake host says ${code}`, data);
  const large = (/** @type {keyof typeof limits} */ limit) => fail("E_TOO_LARGE", { limit, most: limits[limit] });
  const version = (/** @type {string} */ path) => (files.has(path) ? `v${versions.get(path) ?? 0}` : null);

  /** The text of a path, and then the place at the end of its links. @param {any} path */
  function place(path, follow = true) {
    if (typeof path !== "string") throw fail("E_INPUT");
    if (bytes(path) > limits.pathBytes) throw fail("E_PATH");
    if (path && path.split("/").some((part) => ["", ".", ".."].includes(part) || part.includes("\0"))) throw fail("E_PATH");
    let real = "";
    const parts = path ? path.split("/") : [];
    parts.forEach((part, i) => {
      real = real ? `${real}/${part}` : part;
      const to = links.get(real);
      if (to === undefined || (!follow && i === parts.length - 1)) return;
      if (to === null) throw fail("E_OUTSIDE");
      real = to;
    });
    return real;
  }
  const there = (/** @type {string} */ path) => files.has(path) || folders.has(path) || links.has(path);

  /** @param {string} path @param {string | Uint8Array | undefined} content */
  function put(path, content) {
    versions.set(path, (versions.get(path) ?? 0) + 1);
    if (content === undefined) return void files.delete(path);
    files.set(path, content);
    known(path);
  }

  const wait = (/** @type {number} */ time, /** @type {AbortSignal | undefined} */ signal) =>
    /** @type {Promise<void>} */ (
      new Promise((resolve, reject) => {
        if (signal?.aborted) return reject(fail("E_CANCELLED"));
        const timer = setTimeout(resolve, time);
        signal?.addEventListener("abort", () => (clearTimeout(timer), reject(fail("E_CANCELLED"))), { once: true });
      })
    );

  /** @param {string} tag @param {string} path @param {Permission[]} needs @param {AbortSignal} signal */
  async function permit(tag, path, needs, signal) {
    const has = (/** @type {Permission} */ need) =>
      granted.some((g) => g.kind === need.kind && (!g.names.length || (need.names.length > 0 && need.names.every((n) => g.names.includes(n)))));
    const permissions = needs.filter((need) => !has(need));
    if (!permissions.length) return;
    const token = next("token");
    const answer = await new Promise((resolve, reject) => {
      questions.set(token, { permissions, resolve });
      signal.addEventListener("abort", () => {
        if (questions.delete(token)) tell("permissions.closed", { tag });
        reject(fail("E_CANCELLED"));
      });
      tell("permissions.asked", { tag, path, permissions, token });
    });
    if (answer === "no") throw fail("E_DENIED");
    if (answer === "folder") granted.push(...permissions.map((permission) => ({ ...permission, id: next("permission") })));
  }

  /** @param {any} input @param {Going} going @param {"plan" | "run" | "test"} how */
  async function start({ tag, path, text }, { signal }, how) {
    if (typeof tag !== "string" || tag.length > limits.tagCharacters || typeof text !== "string") throw fail("E_INPUT");
    place(path);
    if (program) throw fail("E_BUSY");
    const own = (program = new AbortController());
    const stop = () => own.abort();
    signal?.addEventListener("abort", stop, { once: true });
    if (signal?.aborted) stop();
    try {
      const script = options.programs?.[path] ?? {};
      const began = Date.now();
      await permit(tag, path, script.needs ?? [], own.signal);
      if (script.printed?.length && how !== "test") tell("program.printed", { tag, lines: script.printed });
      await wait(script.milliseconds ?? 0, own.signal);
      if (how === "test") {
        const tests = script.problems ? [] : (script.tests ?? []);
        for (const test of tests) tell("program.tested", { tag, test });
        return { tests, problems: script.problems ?? [] };
      }
      const ok = !script.problems?.length;
      const writes = ok ? Object.entries(script.writes ?? {}) : [];
      const old = new Map(writes.map(([name]) => [name, /** @type {string | undefined} */ (files.get(name))]));
      const changes = writes.map(([name, after]) => change(name, old.get(name), after ?? undefined));
      if (how === "run" && writes.length) {
        for (const [name, after] of writes) put(name, after ?? undefined);
        undo.push(new Map([...old].map(([name, before]) => [`${name}\0${version(name)}`, before])));
        tell("files.changed", { paths: writes.map(([name]) => name) });
      }
      const printed = (script.printed ?? []).map((line) => `${line}\n`).join("");
      const problems = script.problems ?? [];
      return { ok, value: ok ? (script.value ?? "") : "", printed, changes, problems, ran: script.ran ?? [], milliseconds: Date.now() - began };
    } finally {
      signal?.removeEventListener("abort", stop);
      program = null;
    }
  }

  function stopAll() {
    program?.abort();
    for (const terminal of terminals.keys()) tell("terminal.ended", { terminal, code: null });
    terminals.clear();
  }
  const setFolder = (/** @type {import("./host").Folder | null} */ now) => {
    folder = now;
    if (now && !recent.some((r) => r.id === now.id)) recent.unshift(now);
    tell("folder.changed", { folder });
  };
  const terminal = (/** @type {string} */ id) => {
    const found = terminals.get(id);
    if (!found) throw fail("E_NOT_FOUND");
    return found;
  };
  const show = (/** @type {string} */ id, /** @type {string} */ text) => {
    terminal(id).unread += bytes(text);
    tell("terminal.data", { terminal: id, text, bytes: bytes(text) });
  };
  const quietLanguage = (/** @type {any} */ message, /** @type {(message: any) => void} */ send) => {
    if (message.id === undefined) return;
    const result = message.method === "initialize" ? { capabilities: { textDocumentSync: 1 }, serverInfo: { name: "fake" } } : null;
    send({ jsonrpc: "2.0", id: message.id, result });
  };

  /** @type {Record<string, (input: any, going: Going) => any>} */
  const calls = {
    "folder.choose": () => {
      const { chosen } = control;
      if (chosen) (stopAll(), setFolder(chosen));
      return { folder: chosen };
    },
    "folder.current": () => ({ folder }),
    "folder.recent": () => ({ folders: recent }),
    "folder.reopen": ({ id }) => {
      const found = recent.find((r) => r.id === id);
      if (!found) throw fail("E_NOT_FOUND");
      stopAll();
      setFolder(found);
      return { folder };
    },
    "folder.close": () => (stopAll(), (language = false), setFolder(null), {}),

    "files.list": ({ path }) => {
      const real = place(path);
      if (!folders.has(real)) throw fail(there(real) ? "E_INPUT" : "E_NOT_FOUND");
      const below = (/** @type {string} */ name) => name !== "" && parent(name) === real;
      const entry = (/** @type {string} */ from, /** @type {any} */ more) => {
        const name = from.slice(real ? real.length + 1 : 0);
        return { name, path: path ? `${path}/${name}` : name, ...more, quiet: name.startsWith(".") };
      };
      const kind = (/** @type {string} */ to) => (files.has(to) ? "file" : folders.has(to) ? "folder" : "nothing");
      const entries = [
        ...[...folders].filter(below).map((name) => entry(name, { kind: "folder" })),
        ...[...files].filter(([name]) => below(name)).map(([name, text]) => entry(name, { kind: "file", size: typeof text === "string" ? bytes(text) : text.length })),
        ...[...links].filter(([name]) => below(name)).map(([name, to]) => entry(name, { kind: "link", to: to === null ? "outside" : kind(to) })),
      ];
      const order = (/** @type {any} */ e) => (e.kind === "folder" ? 0 : 1);
      entries.sort((a, b) => order(a) - order(b) || a.name.localeCompare(b.name));
      return { entries: entries.slice(0, limits.listEntries), more: entries.length > limits.listEntries };
    },
    "files.read": ({ path }) => {
      const real = place(path);
      const content = files.get(real);
      if (content === undefined) throw fail(folders.has(real) ? "E_NOT_TEXT" : "E_NOT_FOUND");
      if (typeof content !== "string") throw fail("E_NOT_TEXT");
      if (bytes(content) > limits.fileBytes) throw large("fileBytes");
      const mark = content.startsWith("\ufeff");
      return { path, text: mark ? content.slice(1) : content, mark, version: version(real), writable: true };
    },
    "files.write": ({ path, text, mark, version: old }) => {
      const real = place(path);
      if (typeof text !== "string" || !real || old === undefined) throw fail("E_INPUT");
      if (bytes(text) > limits.fileBytes) throw large("fileBytes");
      if (folders.has(real) || (old === null && there(real))) throw fail("E_EXISTS");
      if (version(real) !== old) throw fail("E_CHANGED", { version: version(real) });
      put(real, (mark ? "\ufeff" : "") + text);
      return { version: version(real) };
    },
    "files.create": ({ path, kind }) => {
      const real = place(path);
      if (there(real)) throw fail("E_EXISTS");
      if (kind === "folder") (folders.add(real), known(real));
      else if (kind === "file") put(real, "");
      else throw fail("E_INPUT");
      return {};
    },
    "files.rename": ({ from, to }) => {
      const [a, b] = [place(from, false), place(to, false)];
      if (!a || !b || b.startsWith(`${a}/`)) throw fail("E_INPUT");
      if (!there(a)) throw fail("E_NOT_FOUND");
      if (there(b)) throw fail("E_EXISTS");
      for (const all of [files, links]) {
        for (const [name, content] of [...all]) {
          if (name !== a && !name.startsWith(`${a}/`)) continue;
          all.delete(name);
          /** @type {Map<string, any>} */ (all).set(b + name.slice(a.length), content);
        }
      }
      for (const name of [...folders]) if (name === a || name.startsWith(`${a}/`)) (folders.delete(name), folders.add(b + name.slice(a.length)));
      known(b);
      return {};
    },
    "files.remove": ({ path, forever }) => {
      const real = place(path, false);
      if (!real) throw fail("E_INPUT");
      if (!there(real)) throw fail("E_NOT_FOUND");
      const inside = (/** @type {string} */ name) => name === real || name.startsWith(`${real}/`);
      const took = { path: real, files: [...files].filter(([n]) => inside(n)), links: [...links].filter(([n]) => inside(n)), folders: [...folders].filter(inside) };
      took.files.forEach(([name]) => files.delete(name));
      took.links.forEach(([name]) => links.delete(name));
      took.folders.forEach((name) => folders.delete(name));
      if (forever) return { restore: null };
      const restore = next("restore");
      kept.set(restore, took);
      return { restore };
    },
    "files.restore": ({ restore }) => {
      const took = kept.get(restore);
      if (!took) throw fail("E_NOT_FOUND");
      if (there(took.path)) throw fail("E_EXISTS");
      kept.delete(restore);
      took.files.forEach((/** @type {[string, string]} */ [name, text]) => files.set(name, text));
      took.links.forEach((/** @type {[string, string]} */ [name, to]) => links.set(name, to));
      took.folders.forEach((/** @type {string} */ name) => folders.add(name));
      known(took.path);
      return { path: took.path };
    },

    "drafts.save": (draft) => (place(draft.path), drafts.set(draft.path, draft), {}),
    "drafts.list": () => ({ drafts: [...drafts.values()] }),
    "drafts.drop": ({ path }) => (drafts.delete(path), {}),

    "search.run": async (input, { signal }) => {
      if (typeof input.text !== "string" || !input.text || bytes(input.text) > limits.patternBytes) throw fail("E_INPUT");
      const plain = input.regex ? input.text : input.text.replace(/[\\^$.*+?()[\]{}|]/g, "\\$&");
      let wanted;
      try {
        wanted = new RegExp(input.word ? `\\b(?:${plain})\\b` : plain, input.case ? "gu" : "giu");
      } catch {
        throw fail("E_INPUT", { reason: "pattern" });
      }
      const glob = (/** @type {string} */ g) =>
        new RegExp(`^${g.replace(/[.+^$(){}|[\]\\]/g, "\\$&").replace(/\*\*\/?|\*|\?/g, (s) => (s === "*" ? "[^/]*" : s === "?" ? "[^/]" : ".*"))}$`);
      const [include, exclude] = [(input.include ?? []).map(glob), (input.exclude ?? []).map(glob)];
      const fits = (/** @type {RegExp[]} */ all, /** @type {string} */ path) => all.some((g) => g.test(path));
      const count = { files: 0, hits: 0, more: false };
      for (const [path, content] of [...files].sort(([a], [b]) => (a < b ? -1 : 1))) {
        if (typeof content !== "string" || (include.length && !fits(include, path)) || fits(exclude, path)) continue;
        if (!input.ignored && path.split("/").some((part) => part.startsWith("."))) continue;
        await wait(0, signal);
        /** @type {import("./host").Found[]} */
        const found = [];
        for (const [at, text] of content.split(/\r?\n/).entries()) {
          const marks = [...text.matchAll(wanted)].filter((m) => m[0]).map((m) => [m.index, m.index + m[0].length]);
          if (!marks.length) continue;
          if (count.hits === limits.searchHits) {
            count.more = true;
            break;
          }
          count.hits++;
          const from = Math.max(0, Math.min(marks[0][0] - 100, text.length - limits.searchHitCharacters));
          const part = text.slice(from, from + limits.searchHitCharacters);
          found.push({ path, line: at + 1, text: part, marks: /** @type {any} */ (marks.map((m) => m.map((n) => n - from)).filter((m) => m[1] <= part.length)) });
        }
        if (!found.length) continue;
        count.files++;
        tell("search.found", { tag: input.tag, found });
      }
      return count;
    },

    "program.plan": (input, going) => start(input, going, "plan"),
    "program.run": (input, going) => start(input, going, "run"),
    "program.test": (input, going) => start(input, going, "test"),
    "program.undo": () => {
      if (program) throw fail("E_BUSY");
      const last = undo.at(-1);
      if (!last) throw fail("E_NOT_FOUND");
      const all = [...last].map(([key, before]) => ({ path: key.split("\0")[0], then: key.split("\0")[1], before }));
      if (all.some(({ path, then }) => String(version(path)) !== then)) throw fail("E_CHANGED");
      undo.pop();
      const changes = all.map(({ path, before }) => change(path, /** @type {any} */ (files.get(path)), before));
      all.forEach(({ path, before }) => put(path, before));
      tell("files.changed", { paths: all.map(({ path }) => path) });
      return { changes };
    },

    "debug.start": ({ tag, path }) => {
      queueMicrotask(() => tell("debug.ended", { tag, path, ok: true, value: "", printed: "", problems: [], milliseconds: 0 }));
      return { ok: true, tag };
    },
    "debug.breakpoints": ({ lines }) => ({ lines: [...(lines ?? [])].filter((n) => n > 0).sort((a, b) => a - b) }),
    "debug.continue": () => ({ ok: false }),
    "debug.stepOver": () => ({ ok: false }),
    "debug.stepIn": () => ({ ok: false }),
    "debug.stepOut": () => ({ ok: false }),
    "debug.stop": () => ({ ok: false }),

    "permissions.answer": ({ token, answer }) => {
      const question = questions.get(token);
      if (!question?.resolve) throw fail("E_TOKEN");
      if (!["no", "once", "folder"].includes(answer)) throw fail("E_INPUT");
      questions.delete(token);
      question.resolve(answer);
      return {};
    },
    "permissions.list": () => ({ permissions: granted }),
    "permissions.forget": ({ id }) => ((granted = id === undefined ? [] : granted.filter((g) => g.id !== id)), {}),
    "trust.ask": () => {
      const token = next("token");
      questions.set(token, { trust: true });
      return { folder, words, token };
    },
    "trust.answer": ({ token, trust }) => {
      if (!questions.get(token)?.trust) throw fail("E_TOKEN");
      if (typeof trust !== "boolean") throw fail("E_INPUT");
      questions.delete(token);
      if (folder && folder.trusted !== trust) setFolder(Object.assign(folder, { trusted: trust }));
      return { folder };
    },
    "trust.forget": () => {
      stopAll();
      granted = [];
      questions.clear();
      if (folder) setFolder(Object.assign(folder, { trusted: false }));
      return { folder };
    },

    "language.start": () => ((language = true), {}),
    "language.send": ({ message }) => {
      if (!language) throw fail("E_ENDED");
      (options.language ?? quietLanguage)(message, (answer) => queueMicrotask(() => language && tell("language.message", { message: answer })));
      return {};
    },
    "language.stop": () => ((language = false), {}),
    "language.check": ({ path, text }) => ({ problems: (options.checks?.[path] ?? []).filter((one) => text.includes(one.if)).map(({ if: _, ...problem }) => problem) }),

    // It repeats what is written, as a terminal does, and knows `exit`.
    "terminal.open": ({ columns, rows, path }) => {
      if (!(columns > 0 && rows > 0)) throw fail("E_INPUT");
      if (path !== undefined && !folders.has(place(path))) throw fail("E_NOT_FOUND");
      if (terminals.size === limits.terminals) throw fail("E_BUSY");
      const id = next("terminal");
      terminals.set(id, { unread: 0 });
      queueMicrotask(() => terminals.has(id) && show(id, "$ "));
      return { terminal: id };
    },
    "terminal.write": ({ terminal: id, text }) => {
      terminal(id);
      if (bytes(text) > limits.terminalInputBytes) throw large("terminalInputBytes");
      show(id, text.replaceAll("\r", "\r\n$ "));
      if (text.trim() === "exit") (terminals.delete(id), tell("terminal.ended", { terminal: id, code: 0 }));
      return {};
    },
    "terminal.resize": ({ terminal: id }) => (terminal(id), {}),
    "terminal.taken": ({ terminal: id, bytes: count }) => ((terminal(id).unread -= count), {}),
    "terminal.close": ({ terminal: id }) => {
      terminal(id);
      terminals.delete(id);
      tell("terminal.ended", { terminal: id, code: null });
      return {};
    },

    // One agent, with a file that has only our server
    "agents.list": () => ({ agents: [{ id: "claude", name: "Claude Code", path: ".mcp.json", ready: files.get(".mcp.json") === agent }], sharing: settings.agents }),
    "agents.show": ({ agent: id }) => {
      if (id !== "claude") throw fail("E_INPUT");
      const token = next("token");
      questions.set(token, { version: version(".mcp.json") });
      const { diff } = change(".mcp.json", /** @type {any} */ (files.get(".mcp.json")), agent);
      return { agent: id, path: ".mcp.json", diff: diff ?? "", words: agentWords, token };
    },
    "agents.write": ({ token }) => {
      const shown = questions.get(token);
      if (!shown || !("version" in shown)) throw fail("E_TOKEN");
      questions.delete(token);
      if (version(".mcp.json") !== shown.version) throw fail("E_CHANGED", { version: version(".mcp.json") });
      put(".mcp.json", agent);
      settings = { ...settings, agents: true };
      tell("files.changed", { paths: [".mcp.json"] });
      tell("settings.changed", { settings });
      return { path: ".mcp.json" };
    },
    "agents.look": ({ path }) => (path !== null && place(path), {}),

    "settings.get": () => ({ settings, shells }),
    "settings.set": ({ settings: some }) => {
      const now = { ...settings, ...some };
      const between = (/** @type {number} */ n, /** @type {number} */ a, /** @type {number} */ b) => Number.isInteger(n) && n >= a && n <= b;
      const uiFonts = ["Inter", "Geist", "Figtree", "System UI"];
      const codeFonts = ["JetBrains Mono", "Fira Code", "Geist Mono", "IBM Plex Mono", "Source Code Pro", "Roboto Mono", "Inconsolata", "System Mono"];
      const providers = ["off", "ollama", "openai", "anthropic", "gemini"];
      const allowedKeys = new Set([
        "language", "theme", "textSize", "shell", "runSeconds", "workers", "native", "agents",
        "uiFont", "codeFont", "ligatures", "opacity", "blur",
        "inlineSuggestions", "aiProvider", "aiModel", "aiUrl",
      ]);
      const good =
        ["auto", "en", "es"].includes(now.language) &&
        ["auto", "light", "dark"].includes(now.theme) &&
        between(now.textSize, 80, 200) &&
        between(now.runSeconds, 1, 3600) &&
        between(now.workers ?? 1, 1, 64) &&
        shells.some((shell) => shell.id === now.shell) &&
        typeof now.agents === "boolean" &&
        typeof (now.native ?? false) === "boolean" &&
        uiFonts.includes(now.uiFont ?? "Inter") &&
        codeFonts.includes(now.codeFont ?? "JetBrains Mono") &&
        typeof now.ligatures === "boolean" &&
        between(now.opacity ?? 100, 50, 100) &&
        typeof now.blur === "boolean" &&
        typeof now.inlineSuggestions === "boolean" &&
        providers.includes(now.aiProvider ?? "off") &&
        typeof now.aiModel === "string" &&
        typeof now.aiUrl === "string" &&
        (now.aiUrl === "" || now.aiUrl.startsWith("http://") || now.aiUrl.startsWith("https://")) &&
        Object.keys(now).every((k) => allowedKeys.has(k));
      if (!good) throw fail("E_INPUT");
      settings = now;
      tell("settings.changed", { settings });
      return { settings };
    },
    "ai.status": () => ({ provider: settings.aiProvider ?? "off", model: settings.aiModel ?? "", url: settings.aiUrl ?? "", hasKey: aiKey.length > 0 }),
    "ai.setKey": ({ key }) => {
      if (typeof key !== "string") throw fail("E_INPUT");
      aiKey = key.trim();
      return { hasKey: aiKey.length > 0 };
    },
    "ai.complete": () => ({ suggestion: null, source: settings.aiProvider === "off" || !settings.aiProvider ? "off" : "ai" }),
    "ai.test": () =>
      settings.aiProvider === "off" || !settings.aiProvider
        ? { ok: false, message: "Select an AI provider first." }
        : { ok: true, message: "Connected (fake)." },
    "texts.get": ({ language: wanted }) => {
      if (wanted !== "en" && wanted !== "es") throw fail("E_INPUT");
      return { language: wanted, texts: wanted === "es" ? es : en };
    },
  };

  const missing = new Set(options.missing ?? []);
  const table = /** @type {Record<string, { folder: boolean, trust: boolean, native?: boolean }>} */ (protocol.methods);
  /** @type {import("./fake-host").Control} */
  const control = {
    calls: [],
    text: (path) => /** @type {string | undefined} */ (files.get(path)),
    change(path, text) {
      put(path, text ?? undefined);
      tell("files.changed", { paths: [path] });
    },
    fail: (method, code, data) => void failing.set(method, [...(failing.get(method) ?? []), fail(code, data)]),
    tell,
    languageDies() {
      language = false;
      tell("language.ended", {});
    },
    end() {
      stopAll();
      language = false;
      ended = true;
      finish();
    },
    chosen: null,
    running: () => terminals.size + Number(language) + Number(program !== null),
  };

  /** The same order as in crates/ide/src/session.rs. @param {string} method @param {any} input @param {Going} [going] */
  async function ask(method, input, going = {}) {
    if (ended) throw fail("E_ENDED");
    // As over the wire: nobody holds the object of somebody else.
    const own = JSON.parse(JSON.stringify(input));
    control.calls.push({ method, input: own });
    const rule = table[method] ?? { folder: false, trust: false };
    if (missing.has(method)) throw fail("E_NOT_BUILT");
    if (rule.folder && !folder) throw fail("E_NO_FOLDER");
    if (rule.trust && !folder?.trusted) throw fail("E_TRUST");
    const wrong = failing.get(method)?.shift();
    if (wrong) throw wrong;
    await wait(options.delay ?? 0, going.signal);
    const answer = await calls[method](own, going);
    if (ended) throw fail("E_ENDED");
    return JSON.parse(JSON.stringify(answer));
  }

  const all = groups(ask);
  all.folder.choose = (/** @type {any} */ input, /** @type {any} */ more) => ask("folder.choose", input ?? {}, more);
  const about = { protocol: protocol.version, tanda: "0.0.0", system: "linux", limits, methods: Object.keys(table).filter((m) => !missing.has(m)) };
  const host = { ...all, about, on, ended: /** @type {Promise<void>} */ (new Promise((resolve) => (finish = resolve))) };
  return { host: /** @type {any} */ (host), control };
}
