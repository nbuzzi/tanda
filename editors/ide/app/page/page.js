// @ts-check
// Puts the screen into the window, and the engine behind it. The other side is src/main.rs.
import { Channel, invoke } from "@tauri-apps/api/core";
import { mount } from "../../ui/dist/ide.js";
import { connect } from "../../ui/dist/wire.js";

const element = /** @type {HTMLElement} */ (document.querySelector("#ide"));
const system = navigator.language.startsWith("es") ? "es" : "en";
/** @typedef {import("../../ui/src/host").Settings} Settings */
/** @type {Pick<Settings, "language" | "theme" | "opacity" | "blur">} */
let settings = { language: "en", theme: "dark", opacity: 100, blur: false };
const spanish = () => (settings.language === "auto" ? system : settings.language) === "es";

// ---- The engine: lines of JSON, in their order

/** @type {(line: string) => void} */
let take = () => {};
let lost = () => {};
/** What came before the host was there @type {string[] | null} */
let early = [];
const lines = new Channel((/** @type {string} */ line) => void (early ? early.push(line) : take(line)));
/** @typedef {{ kind: "close" } | { kind: "enter" } | { kind: "open", file: string }} News */
const news = new Channel((/** @type {News} */ one) => void heard(one));

/** @type {string[]} */
let waiting = [];
let sending = false;
/** @param {string} line */
async function send(line) {
  waiting.push(line);
  if (sending) return;
  sending = true;
  try {
    while (waiting.length) {
      const now = waiting;
      waiting = [];
      for (const refused of await invoke("send", { lines: now })) take(refused);
    }
    sending = false;
  } catch (error) {
    console.error(error);
    lost();
  }
}

/** The errors of the engine, as wire.js makes them @param {any} fault */
const failed = (fault) => Object.assign(new Error(fault?.message ?? String(fault)), { name: "HostError", code: fault?.code ?? "E_INTERNAL", data: fault?.data });

const { about, file } = await invoke("connect", { lines, news, spanish: spanish() }).catch((error) => {
  element.textContent = spanish() ? "Tanda no pudo iniciar su motor. Cerrá la ventana y volvé a abrirla." : "Tanda could not start its engine. Close the window and open it again.";
  throw error;
});
const host = connect({
  send: (line) => void send(line),
  receive: (line, ended) => ([take, lost] = [line, ended]),
  about,
  choose: () =>
    invoke("choose", { spanish: spanish() }).then(
      ({ folder }) => folder,
      (fault) => Promise.reject(failed(fault)),
    ),
});

// ---- The frame around the page has the name of the folder, and is as light or dark as the screen.

/** @type {string | null} */
let folder = null;
/** null: it does not stand yet @type {import("../../ui/src/host").Screen | null} */
let screen = null;
let leaving = false;
const dress = () => invoke("dress", { folder, theme: settings.theme, opacity: settings.opacity ?? 100, blur: settings.blur ?? false });
host.on("folder.changed", (now) => {
  folder = now.folder?.name ?? null;
  void dress();
});
host.on("settings.changed", (now) => {
  settings = now.settings;
  void dress();
});
for (const line of early) take(line);
early = null;

// ---- The screen

/** @param {string | null} file */
function show(file) {
  const screen = mount(element, host, { language: system });
  if (file) screen.open({ path: file }).catch((error) => console.error(error));
  return screen;
}

settings = (await host.settings.get({})).settings;
folder = (await host.folder.current({})).folder?.name ?? null;
await dress();
screen = show(file);
// Not requestAnimationFrame: a window that nobody sees yet does not draw.
setTimeout(() => {
  performance.mark("ready"); // for the measurement of the start
  void invoke("ready");
}, 50);

/** @param {News} one */
async function heard(one) {
  // Nothing was opened yet, so nothing can be lost. What else came until now is what `connect` opens.
  if (!screen) return one.kind === "close" ? invoke("leave") : undefined;
  if (one.kind === "close") {
    void invoke("asking");
    if (leaving || !(await screen.leave()) || leaving) return;
    leaving = true;
    // Whatever happens there, the window closes now.
    await screen.dispose().catch((error) => console.error(error));
    await invoke("leave");
  } else if (one.kind === "open") await screen.open({ path: one.file }).catch((error) => console.error(error));
  else {
    await screen.dispose();
    screen = show(await invoke("place"));
  }
}

// ---- What a browser would do by itself, and a program must not

/** Keys that load the page again, print it, or open tools of the browser. The screen has the first word. */
addEventListener("keydown", (event) => {
  const key = event.key.toLowerCase();
  const control = event.ctrlKey && !event.altKey;
  if (["f3", "f5", "f7", "f12"].includes(key) || (control && ["f", "g", "h", "j", "n", "o", "p", "r", "s", "u", "+", "-", "=", "0"].includes(key))) event.preventDefault();
  if (event.altKey && ["arrowleft", "arrowright"].includes(key)) event.preventDefault();
});
addEventListener(
  "wheel",
  (event) => {
    if (event.ctrlKey) event.preventDefault();
  },
  { passive: false },
);
/** The menu of the browser is good where one writes, for copying and pasting. */
addEventListener("contextmenu", (event) => {
  const [at] = event.composedPath();
  if (!(at instanceof Element && at.closest("input, textarea, [contenteditable='true']"))) event.preventDefault();
});
for (const name of /** @type {const} */ (["dragover", "drop"])) {
  addEventListener(name, (event) => {
    if (event.dataTransfer?.types.includes("Files")) event.preventDefault();
  });
}
