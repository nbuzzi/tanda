// Small tools to make the interface. Text always goes in as text: nothing here, or anywhere in the screen, reads HTML.
type Child = Node | string | number | null | undefined | false;
type Props = {
  class?: string;
  text?: string;
  on?: { [Name in keyof HTMLElementEventMap]?: (event: HTMLElementEventMap[Name]) => void };
  [attribute: string]: unknown;
};

/** An element. `true` sets an attribute without a value, `false`, null and undefined leave it out. */
export function h<Name extends keyof HTMLElementTagNameMap>(name: Name, props: Props = {}, ...children: Child[]): HTMLElementTagNameMap[Name] {
  const element = document.createElement(name);
  for (const [key, value] of Object.entries(props)) {
    if (value === false || value === null || value === undefined) continue;
    if (key === "text") element.textContent = String(value);
    else if (key === "on") for (const [type, listener] of Object.entries(value)) element.addEventListener(type, listener as EventListener);
    else element.setAttribute(key, value === true ? "" : String(value));
  }
  if (name === "button" && !element.hasAttribute("type")) element.setAttribute("type", "button");
  put(element, ...children);
  return element;
}

export function put(element: Element, ...children: Child[]) {
  for (const child of children) if (child !== null && child !== undefined && child !== false) element.append(typeof child === "number" ? String(child) : child);
}

/** Changes what is inside, and gives the focus back to the element with the same `data-key`. */
export function fill(element: Element, ...children: Child[]) {
  const active = (element.getRootNode() as ShadowRoot).activeElement;
  const key = active && element.contains(active) ? active.getAttribute("data-key") : null;
  const { scrollTop } = element;
  element.replaceChildren();
  put(element, ...children);
  element.scrollTop = scrollTop;
  if (key !== null) element.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)?.focus();
}

const SVG = "http://www.w3.org/2000/svg";
function svg(box: string, paths: string[], className: string) {
  const image = document.createElementNS(SVG, "svg");
  image.setAttribute("viewBox", box);
  image.setAttribute("aria-hidden", "true");
  image.setAttribute("class", className);
  for (const d of paths) image.appendChild(document.createElementNS(SVG, "path")).setAttribute("d", d);
  return image;
}

const icons = {
  close: "M4 4l8 8M12 4l-8 8",
  down: "M4 6l4 4 4-4",
  tour: "M3 13.500v-11M3 3h9.500l-2.500 3 2.500 3H3",
  up: "M4 10l4-4 4 4",
  changes: "M2 3.500h4.500M2 8h4.500M2 12.500h4.500M9.500 3.500H14M9.500 8H14M9.500 12.500H14",
  right: "M6 4l4 4-4 4",
  file: "M4 1.8h5l3 3v9.4H4zM9 1.8v3h3",
  folder: "M1.8 3.5h4.4l1.4 1.8h6.6v7.4H1.8z",
  link: "M6.5 9.5l3-3M7.5 4.5l1.6-1.6a2.4 2.4 0 013.4 3.4L11 8M8.500 11.500l-1.600 1.600a2.400 2.400 0 01-3.400-3.400L5 8",
  search: "M7 2.500a4.500 4.500 0 100 9 4.500 4.500 0 000-9zM10.300 10.300l3.700 3.700",
  run: "M4.500 2.800v10.400l8.500-5.200z",
  stop: "M4 4h8v8H4z",
  undo: "M5.500 3L2.500 6l3 3M2.500 6h7a3.700 3.700 0 010 7.400H6",
  test: "M2.500 8.500l3.500 3.500 7.500-8",
  fail: "M4 4l8 8M12 4l-8 8",
  warn: "M8 2l6.500 11.500h-13zM8 6.500v3.500M8 11.300v.9",
  plus: "M8 3v10M3 8h10",
  settings: "M2 4.500h6M12 4.500h2M2 11.500h2M8 11.500h6M10 2.700v3.600M6 9.700v3.600",
  terminal: "M2.500 4l4 4-4 4M8 12.500h5.500",
  outline: "M2.5 3.500h5M5.500 8h8M5.500 12.500h8M3.500 3.500v9h2M3.500 8h2",
  program: "M2 3.500h4M2 8h4M2 12.500h4M8 2.500c2 0 2.500 1 2.500 2.500S11 8 13.500 8C11 8 10.500 9.500 10.500 11s-.5 2.500-2.500 2.500",
  more: "M3 8h.01M8 8h.01M13 8h.01",
  menu: "M3 4h10M3 8h10M3 12h10",
  panel: "M2 2.500h12v11H2zM2 9.500h12",
  side: "M2 2.500h12v11H2zM6 2.500v11",
  reload: "M13 8a5 5 0 11-1.500-3.600M13 2v3h-3",
} as const;
export type Icon = keyof typeof icons;
export const icon = (name: Icon) => svg("0 0 16 16", [icons[name]], `icon icon-${name}`);

/** The logo: many lines, a brace, one line. */
export const mark = () =>
  svg("0 0 32 32", ["M1 6h8M1 12.6h8M1 19.4h8M1 26h8", "M12 3.5c4 0 5 1.800 5 5v3c0 3 1 4.500 4 4.500-3 0-4 1.500-4 4.500v3c0 3.200-1 5-5 5", "M23 16h8"], "mark");

/** The brace of the website, which grows with what it gathers. */
export function brace() {
  const part = (d: string) => svg("0 0 36 32", [d], "");
  // As tall as what stands beside it. Drawn like the ends, so that both have the same width to the pixel.
  const stem = () => {
    const all = part("M15 0H21V32H15Z");
    all.setAttribute("preserveAspectRatio", "none");
    all.setAttribute("class", "stem");
    return all;
  };
  return h(
    "div",
    { class: "brace", "aria-hidden": "true" },
    part("M0 0C13 0 21 7 21 21V32H15V21C15 10 10 2.5 0 2.5Z"),
    stem(),
    part("M15 0V9C15 22 22 30.5 36 32V31C28 29 21 21 21 9V0Z"),
    part("M15 32V23C15 10 22 1.5 36 0V1C28 3 21 11 21 23V32Z"),
    stem(),
    part("M0 32C13 32 21 25 21 11V0H15V11C15 22 10 29.5 0 29.5Z"),
  );
}

/** Arrow keys, Home and End inside of a group where only one element is reached with Tab. */
export function arrows(group: HTMLElement, pick: string, direction: "across" | "down", chosen?: (element: HTMLElement) => void) {
  group.addEventListener("keydown", (event) => {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const all = [...group.querySelectorAll<HTMLElement>(pick)].filter((e) => !(e as HTMLButtonElement).disabled);
    const at = all.indexOf((group.getRootNode() as ShadowRoot).activeElement as HTMLElement);
    if (at < 0) return;
    const [back, on] = direction === "across" ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
    const next = { [back]: at - 1, [on]: at + 1, Home: 0, End: all.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    const to = all[(next + all.length) % all.length];
    to.focus();
    chosen?.(to);
  });
}

export interface Later {
  (): void;
  waiting(): boolean;
  /** What waits, at once. Nothing when nothing waits */
  now(): void;
  stop(): void;
}
/** Runs once after the last call, when nothing came for a while. */
export function later(time: number, work: () => void): Later {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    clearTimeout(timer);
    timer = undefined;
  };
  const plan = () => {
    clearTimeout(timer);
    timer = setTimeout(() => ((timer = undefined), work()), time);
  };
  const now = () => {
    if (timer === undefined) return;
    stop();
    work();
  };
  return Object.assign(plan, { waiting: () => timer !== undefined, now, stop });
}

export const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1);
export const folderOf = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf("/")));
export const isTanda = (path: string) => path.endsWith(".tanda");
