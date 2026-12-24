// The programs of the front page come to life: they run in this browser and can be changed. Until somebody asks for that, nothing of it is
// loaded. What a program gives back is shown as text and never as HTML.
import { clip } from "./clip.mjs";
import { runner } from "./runner.mjs";

const words = {
  en: { output: "output, from your browser just now", loading: "loading the language ...", running: "running ...", refused: "refused before it ran", failed: "stopped with an error, no file was changed", load: "The language could not be loaded. The connection may be gone.", stopped: "It took too long and was ended.", field: "The program", leave: "Escape and then Tab leaves the field.", nothing: "(it printed nothing)", more: "(there is more, the playground shows it)" },
  es: { output: "salida, recién de tu navegador", loading: "cargando el lenguaje ...", running: "ejecutando ...", refused: "rechazado antes de ejecutarse", failed: "se detuvo con un error, no cambió ningún archivo", load: "No se pudo cargar el lenguaje. Puede ser la conexión.", stopped: "Tardó demasiado y se cortó.", field: "El programa", leave: "Escape y después Tab sale del campo.", nothing: "(no mostró nada)", more: "(hay más, el playground lo muestra)" },
};

let machine;
async function engine() {
  machine ??= import("./tanda.wasm?url").then(({ default: url }) => runner(new URL(url, location.href).href));
  return machine;
}

class TryIt extends HTMLElement {
  connectedCallback() {
    this.text = words[this.dataset.lang];
    this.cases = [...this.querySelectorAll(".case")].map((box) => {
      const link = box.querySelector(".tanda-try");
      const [, name] = link?.getAttribute("href").match(/#example=(.*)$/) ?? [];
      return { box, name, listing: box.querySelector(".tanda-program")?.closest(".expressive-code"), output: box.querySelector(".tanda-output")?.closest(".expressive-code"), href: link?.getAttribute("href") };
    });
    this.act = Object.fromEntries([...this.querySelectorAll("[data-act]")].map((element) => [element.dataset.act, element]));
    this.act.run.addEventListener("click", () => this.run());
    this.act.edit.addEventListener("click", () => this.edit());
    this.act.reset.addEventListener("click", () => this.reset());
    this.addEventListener("change", () => this.picked());
    this.act.open.addEventListener("click", (event) => this.open(event));
    this.classList.add("live");
    this.picked();
  }

  get now() {
    return this.cases[Number(this.querySelector("input:checked").value) - 1];
  }

  picked() {
    const { name, href, source } = this.now;
    this.act.run.disabled = !name;
    this.act.edit.disabled = !name || source !== undefined;
    this.act.edit.hidden = source !== undefined;
    this.act.reset.hidden = source === undefined;
    this.act.open.hidden = !name;
    if (href) this.act.open.href = href;
  }

  /** The program with its files, as the page has them. */
  async project(one) {
    if (!one.project) {
      const [, page, id] = one.name.match(/^(.*)\/([^/]*)$/);
      const answer = await fetch(`${this.dataset.base}/playground/programs/${page}.json`);
      if (!answer.ok) throw new Error(String(answer.status));
      one.project = (await answer.json()).find((program) => program.id === id);
    }
    return one.project;
  }

  say(one, title, body, bad = false) {
    if (!one.answer) {
      one.answer = document.createElement("div");
      one.answer.className = "answer not-content";
      one.answer.setAttribute("role", "status");
      one.answer.append(document.createElement("p"), document.createElement("pre"));
      one.box.append(one.answer);
      if (one.output) one.output.hidden = true;
    }
    const [head, text] = one.answer.children;
    one.answer.classList.toggle("bad", bad);
    head.textContent = title;
    const { shown, left } = clip(body, 20_000);
    text.textContent = left ? `${shown}\n${this.text.more}` : shown;
    text.hidden = !body;
  }

  async run() {
    const one = this.now;
    const { text } = this;
    if (one.busy) return;
    one.busy = true;
    try {
      this.say(one, machine ? text.running : text.loading, "");
      const { source, files, mode } = await this.project(one);
      const answer = await (await engine()).ask({ do: mode, source: one.source ?? source, files });
      if (answer.ended) return this.say(one, answer.ended === "load" ? text.load : text.stopped, "", true);
      this.mark(one, answer.problems);
      if (answer.ok) return this.say(one, `${text.output}, ${answer.ms.toLocaleString(this.dataset.lang, { maximumFractionDigits: answer.ms < 10 ? 1 : 0 })} ms`, answer.out || text.nothing);
      this.say(one, answer.steps === undefined && !answer.broke ? text.refused : text.failed, [answer.out, answer.error].filter(Boolean).join("\n"), true);
    } catch {
      this.say(one, text.load, "", true);
    } finally {
      one.busy = false;
    }
  }

  mark(one, problems = []) {
    one.editor?.mark(problems.filter(({ from, file }) => from !== undefined && !file).map(({ from, to, code, msg }) => ({ from, to, message: `${code} ${msg}` })));
  }

  async edit() {
    const one = this.now;
    if (one.source !== undefined || one.busy) return;
    one.busy = true;
    try {
      const [{ editor }, { source, files }] = await Promise.all([import("./editor.mjs"), this.project(one)]);
      const place = document.createElement("div");
      place.className = "field not-content";
      place.style.setProperty("--lines", source.trimEnd().split("\n").length + 1);
      one.listing.after(place);
      one.listing.hidden = true;
      one.source = source;
      let wait;
      const check = async () => {
        const asked = one.source;
        const answer = await (await engine()).ask({ do: "check", source: asked, files });
        if (one.source === asked && !answer.ended) this.mark(one, answer.problems);
      };
      one.editor = editor(place, {
        name: () => this.text.field,
        leave: this.text.leave,
        changed: (now) => {
          one.source = now;
          clearTimeout(wait);
          wait = setTimeout(check, 250);
        },
        keys: [{ key: "Mod-Enter", run: () => (this.run(), true) }],
      });
      one.place = place;
      one.editor.show(one.editor.state(source.trimEnd(), "", true));
      one.editor.focus();
    } catch {
      this.say(one, this.text.load, "", true);
    } finally {
      one.busy = false;
      this.picked();
    }
  }

  reset() {
    const one = this.now;
    one.place.remove();
    one.answer?.remove();
    one.listing.hidden = false;
    if (one.output) one.output.hidden = false;
    one.source = one.editor = one.place = one.answer = undefined;
    this.picked();
    this.act.edit.focus();
  }

  /** What was changed here goes along in the address, which no server sees. */
  async open(event) {
    const one = this.now;
    if (one.source === undefined) return;
    event.preventDefault();
    const { pack } = await import("./project.mjs");
    location.href = `${one.href.split("#")[0]}#code=${await pack({ source: one.source, files: (await this.project(one)).files })}`;
  }
}
customElements.define("try-it", TryIt);
