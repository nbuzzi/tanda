// What comes over the screen: questions, menus, the list where one types to find something, and notices. One at a time holds the keyboard, and
// gives it back when it goes. Nothing leaves the element of the screen, so the window around it goes on working.
import { arrows, fill, h, icon, type Icon } from "./dom.ts";

export interface Choice<Value> {
  text: string;
  value: Value;
  look?: "main" | "danger";
}
export interface Item {
  text: string;
  icon?: Icon;
  keys?: string;
  /** A small text at the end */
  note?: string;
  danger?: boolean;
  checked?: boolean;
  run(): void;
}
export interface Row {
  text: string;
  /** Places of `text` that were typed */
  marks?: number[];
  note?: string;
  keys?: string;
  icon?: Icon;
  run(): void;
}
export interface Finder {
  label: string;
  start?: string;
  /** The rows for what is written now, best first. `hint` stands instead of them. */
  rows(typed: string): { rows: Row[]; hint?: string };
}
interface Labels {
  close: string;
  notices: string;
  dismiss: string;
  nothingFound: string;
}

export class Layers {
  /** Stands above of the rest */
  readonly element = h("div", { class: "layers" });
  private readonly notes = h("div", { class: "notices", role: "region" });
  private readonly live = h("div", { class: "unseen", role: "status" });
  private readonly alarm = h("div", { class: "unseen", role: "alert" });
  private readonly open: { box: HTMLElement; back: HTMLElement | null; end(): void }[] = [];
  private readonly timers = new Set<ReturnType<typeof setTimeout>>();
  private number = 0;

  constructor(
    private readonly root: ShadowRoot,
    private readonly below: HTMLElement,
    private readonly labels: () => Labels,
  ) {
    this.element.append(this.notes, this.live, this.alarm);
  }

  get busy() {
    return this.open.length > 0;
  }

  /** Only for ears. */
  say(text: string) {
    this.live.textContent = "";
    this.live.textContent = text;
  }

  private put(box: HTMLElement, first: HTMLElement | null, end: () => void) {
    const active = this.root.activeElement as HTMLElement | null;
    this.below.inert = true;
    for (const { box } of this.open) box.inert = true;
    this.open.push({ box, back: active, end });
    this.element.insertBefore(box, this.notes);
    (first ?? box).focus();
  }

  private take(box: HTMLElement, focus = true) {
    const at = this.open.findIndex((layer) => layer.box === box);
    if (at < 0) return;
    const [{ back }] = this.open.splice(at, 1);
    box.remove();
    const top = this.open.at(-1);
    if (top) top.box.inert = false;
    else this.below.inert = false;
    if (!focus) return;
    if (back?.isConnected) back.focus();
    // A window without the focus gives nothing back; the screen stays reachable with Tab.
    if (this.root.activeElement === null) this.below.querySelector<HTMLElement>("[data-home]")?.focus();
  }

  /** Closes everything, as with Escape. */
  close() {
    for (const { end } of [...this.open].reverse()) end();
  }

  dispose() {
    this.close();
    this.timers.forEach(clearTimeout);
  }

  /** A question. Escape and a click outside are `no`. `body` may have fields; `read` makes the answer from them, or null to go on asking. */
  ask<Value>(question: {
    title: string;
    body: (Node | string)[];
    choices: Choice<Value>[];
    no: Value;
    /** Which button has the keyboard. Without it: the first field, or the first button */
    focus?: Value;
    kind?: string;
    signal?: AbortSignal;
    read?(value: Value): Value | null;
  }): Promise<Value> {
    let resolve: (value: Value) => void = () => {};
    const promise = new Promise<Value>((done) => (resolve = done));
    const id = `ask-${++this.number}`;
    const end = (value: Value) => {
      question.signal?.removeEventListener("abort", stop);
      this.take(shade);
      resolve(value);
    };
    const stop = () => end(question.no);
    const choose = (value: Value) => {
      const answer = question.read && value !== question.no ? question.read(value) : value;
      if (answer !== null) end(answer);
    };
    const buttons = question.choices.map(({ text, value, look }) => h("button", { class: `button ${look ?? ""}`, on: { click: () => choose(value) } }, text));
    const body = h("div", { class: "ask-body", id: `${id}-body` }, ...question.body);
    const form = h("form", {}, body, h("div", { class: "ask-buttons" }, ...buttons));
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      const main = question.choices.find(({ look }) => look);
      if (main) choose(main.value);
    });
    const box = h("div", { class: `ask ${question.kind ?? ""}`, role: "dialog", "aria-modal": "true", "aria-labelledby": id, "aria-describedby": `${id}-body` }, h("h2", { id }, question.title), form);
    const shade = h("div", { class: "shade" }, box);
    shade.addEventListener("mousedown", (event) => event.target === shade && (event.preventDefault(), stop()));
    this.trap(shade, stop);
    question.signal?.addEventListener("abort", stop);
    const wanted = question.focus === undefined ? undefined : buttons[question.choices.findIndex(({ value }) => value === question.focus)];
    this.put(shade, wanted ?? box.querySelector<HTMLElement>("input, select") ?? buttons[0] ?? null, stop);
    box.querySelector<HTMLInputElement>("input")?.select();
    if (question.signal?.aborted) stop();
    return promise;
  }

  /** Tab stays inside, Escape closes. A key that is still held down from before does not press a button. */
  private trap(box: HTMLElement, close: () => void) {
    box.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        close();
      } else if (event.repeat && (event.key === "Enter" || event.key === " ") && (event.target as Element).matches("button")) event.preventDefault();
      else if (event.key === "Tab") {
        const all = [...box.querySelectorAll<HTMLElement>("button, input, select, textarea, [tabindex='0']")].filter((e) => !(e as HTMLButtonElement).disabled && e.tabIndex >= 0);
        const at = all.indexOf(this.root.activeElement as HTMLElement);
        const to = event.shiftKey ? (at <= 0 ? all.length - 1 : -1) : at === all.length - 1 ? 0 : -1;
        if (to < 0) return;
        event.preventDefault();
        all[to]?.focus();
      }
    });
  }

  /** At an element, or at a place of the window. */
  menu(at: HTMLElement | { x: number; y: number }, label: string, groups: Item[][]) {
    const close = (focus = true) => this.take(shade, focus);
    const list = h("div", { class: "menu", role: "menu", "aria-label": label });
    groups.forEach((items, i) => {
      if (!items.length) return;
      if (i && list.childElementCount) list.append(h("div", { role: "separator" }));
      for (const item of items) {
        const radio = item.checked !== undefined;
        list.append(
          h(
            "button",
            {
              class: item.danger ? "danger" : "",
              role: radio ? "menuitemradio" : "menuitem",
              "aria-checked": radio ? String(item.checked) : null,
              tabindex: "-1",
              on: { click: () => (close(), item.run()) },
            },
            h("span", { class: "menu-icon" }, item.icon ? icon(item.icon) : item.checked ? icon("test") : null),
            h("span", { class: "menu-text" }, item.text),
            item.note ? h("small", {}, item.note) : null,
            item.keys ? h("kbd", {}, item.keys) : null,
          ),
        );
      }
    });
    const shade = h("div", { class: "shade clear" }, list);
    shade.addEventListener("mousedown", (event) => event.target === shade && (event.preventDefault(), close()));
    shade.addEventListener("contextmenu", (event) => event.preventDefault());
    this.trap(shade, close);
    list.addEventListener("keydown", (event) => {
      if (event.key === "Tab") (event.preventDefault(), event.stopPropagation(), close());
    });
    arrows(list, "button", "down");
    this.put(shade, list.querySelector("button"), close);
    const [outer, own] = [this.element.getBoundingClientRect(), list.getBoundingClientRect()];
    const place = at instanceof HTMLElement ? at.getBoundingClientRect() : { left: at.x, right: at.x, top: at.y, bottom: at.y };
    const below = place.bottom + own.height <= outer.bottom || place.top - own.height < outer.top;
    list.style.left = `${Math.max(4, Math.min(place.left - outer.left, outer.width - own.width - 4))}px`;
    list.style.top = `${Math.max(4, Math.min((below ? place.bottom : place.top - own.height) - outer.top, outer.height - own.height - 4))}px`;
  }

  /** The list where one types to find something. */
  find(finder: Finder) {
    const id = `find-${++this.number}`;
    let rows: Row[] = [];
    let at = 0;
    const close = () => this.take(shade);
    const input = h("input", {
      class: "find-input",
      type: "text",
      role: "combobox",
      "aria-label": finder.label,
      "aria-expanded": "true",
      "aria-controls": id,
      "aria-autocomplete": "list",
      autocomplete: "off",
      spellcheck: "false",
      placeholder: finder.label,
      value: finder.start ?? "",
    });
    const list = h("div", { class: "find-list", role: "listbox", id, "aria-label": finder.label });
    const hint = h("p", { class: "find-hint" });
    const choose = (to: number) => {
      at = rows.length ? (to + rows.length) % rows.length : 0;
      [...list.children].forEach((row, i) => row.setAttribute("aria-selected", String(i === at)));
      const row = list.children[at];
      if (row) (input.setAttribute("aria-activedescendant", row.id), row.scrollIntoView({ block: "nearest" }));
      else input.removeAttribute("aria-activedescendant");
    };
    const go = (row: Row | undefined) => row && (close(), row.run());
    // Who types fast presses Enter before the names of the files are here.
    let early = false;
    const show = () => {
      const found = finder.rows(input.value);
      rows = found.rows;
      if (early && rows.length) return go(rows[0]);
      hint.textContent = rows.length ? "" : (found.hint ?? this.labels().nothingFound);
      hint.hidden = rows.length > 0;
      list.replaceChildren(
        ...rows.map((row, i) =>
          h(
            "div",
            { class: "find-row", role: "option", id: `${id}-${i}`, on: { click: () => go(row) } },
            row.icon ? icon(row.icon) : null,
            h("span", { class: "find-text" }, ...marked(row.text, row.marks ?? [])),
            row.note ? h("small", {}, row.note) : null,
            row.keys ? h("kbd", {}, row.keys) : null,
          ),
        ),
      );
      choose(0);
    };
    input.addEventListener("input", show);
    const box = h("div", { class: "find", role: "dialog", "aria-modal": "true", "aria-label": finder.label }, input, list, hint);
    const shade = h("div", { class: "shade top" }, box);
    shade.addEventListener("mousedown", (event) => event.target !== input && (event.preventDefault(), event.target === shade && close()));
    this.trap(shade, close);
    box.addEventListener("keydown", (event) => {
      const page = { ArrowDown: at + 1, ArrowUp: at - 1, PageDown: Math.min(at + 10, rows.length - 1), PageUp: Math.max(at - 10, 0) }[event.key];
      if (page !== undefined) (event.preventDefault(), choose(page));
      else if (event.key === "Enter" && !event.isComposing) (event.preventDefault(), event.repeat || go(rows[at]), (early = !rows.length));
      else early = false;
    });
    this.put(shade, input, close);
    show();
    input.setSelectionRange(input.value.length, input.value.length);
    return { refresh: () => shade.isConnected && show() };
  }

  /** A short text in the corner. One with something to do, and every error, stays until it is closed. */
  notice(text: string, more: { bad?: boolean; actions?: { text: string; run(): void }[]; key?: string } = {}) {
    if (more.key) this.notes.querySelector(`[data-notice="${CSS.escape(more.key)}"]`)?.remove();
    const close = () => {
      const inside = note.contains(this.root.activeElement);
      note.remove();
      if (inside) this.below.querySelector<HTMLElement>("[data-home]")?.focus();
    };
    const note = h(
      "div",
      { class: `notice ${more.bad ? "bad" : ""}`, "data-notice": more.key ?? null },
      icon(more.bad ? "warn" : "test"),
      h("p", {}, text),
      ...(more.actions ?? []).map((action) => h("button", { class: "link", on: { click: () => (close(), action.run()) } }, action.text)),
      h("button", { class: "bare", "aria-label": this.labels().dismiss, title: this.labels().dismiss, on: { click: close } }, icon("close")),
    );
    this.notes.setAttribute("aria-label", this.labels().notices);
    this.notes.append(note);
    while (this.notes.childElementCount > 4) this.notes.firstElementChild!.remove();
    const ear = more.bad ? this.alarm : this.live;
    ear.textContent = "";
    ear.textContent = text;
    if (more.bad || more.actions?.length) return close;
    const wait = () => {
      const timer = setTimeout(() => {
        this.timers.delete(timer);
        if (note.matches(":hover, :focus-within")) wait();
        else close();
      }, 6000);
      this.timers.add(timer);
    };
    wait();
    return close;
  }

  clearNotices() {
    fill(this.notes);
  }
}

/** The letters that were typed stand out. */
function marked(text: string, marks: number[]): (string | HTMLElement)[] {
  const all: (string | HTMLElement)[] = [];
  const set = new Set(marks);
  for (let i = 0; i < text.length; ) {
    const on = set.has(i);
    let end = i;
    while (end < text.length && set.has(end) === on) end++;
    all.push(on ? h("b", {}, text.slice(i, end)) : text.slice(i, end));
    i = end;
  }
  return all;
}

/** How well `typed` fits: its letters in order, better together, at the beginning of a word, and in the last part of a path. null: not at all */
export function fits(typed: string, text: string): { score: number; marks: number[] } | null {
  if (!typed) return { score: 0, marks: [] };
  const plain = (s: string) => s.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
  const [wanted, letters] = [plain(typed).replaceAll(" ", ""), [...text].map(plain)];
  const name = text.lastIndexOf("/") + 1;
  let best: { score: number; marks: number[] } | null = null;
  // From the last part first: that is what one remembers.
  for (const from of name ? [name, 0] : [0]) {
    const marks: number[] = [];
    let score = from === name ? 20 : 0;
    let at = from;
    for (const letter of wanted) {
      let next = letters.indexOf(letter, at);
      if (next < 0) {
        marks.length = 0;
        break;
      }
      // A beginning of a word further on is better than a letter in the middle.
      if (next !== marks.at(-1)! + 1) {
        for (let i = next; i >= 0; i = letters.indexOf(letter, i + 1)) {
          if (i === from || /[\s/._-]/.test(text[i - 1])) {
            if (wanted.length === 1 || letters.indexOf(wanted[marks.length + 1] ?? "", i + 1) >= 0 || marks.length === wanted.length - 1) next = i;
            break;
          }
        }
      }
      score += next === marks.at(-1)! + 1 ? 6 : next === from || /[\s/._-]/.test(text[next - 1] ?? "/") ? 8 : 0;
      marks.push(next);
      at = next + 1;
    }
    if (marks.length === wanted.length) {
      score -= (marks[marks.length - 1] - marks[0]) / 4 + text.length / 40;
      if (!best || score > best.score) best = { score, marks };
    }
  }
  return best;
}
