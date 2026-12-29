// Makes the reference of the builtins, in both languages, from the table that the language itself uses.
// usage: node tools/builtins.mjs [--check]     --check writes nothing and fails when the pages are out of date
import { existsSync, readFileSync, writeFileSync } from "node:fs";

const site = new URL("../", import.meta.url);
const core = new URL("../crates/core/src/", site);
const target = (lang) => new URL(`src/content/docs/${lang === "en" ? "" : `${lang}/`}builtins.md`, site);
const check = process.argv.includes("--check");

if (!existsSync(new URL("builtins.rs", core))) {
  if (existsSync(target("en"))) {
    console.warn("builtins: ../crates is not here, the pages stay as they are");
    process.exit(0);
  }
  throw new Error("crates/core/src/builtins.rs is not there");
}

// Reading Rust: only string literals inside of three tables.
const rust = readFileSync(new URL("builtins.rs", core), "utf8");
const types = readFileSync(new URL("types.rs", core), "utf8");
const table = (text, name) => {
  const start = text.indexOf(`pub const ${name}:`);
  if (start < 0) throw new Error(`there is no table ${name}`);
  return text.slice(start, text.indexOf("\n];", start) + 1 || text.indexOf("];", start));
};
const literal = String.raw`"((?:[^"\\]|\\.)*)"`;
const unescape = (text) => JSON.parse(`"${text.replace(/\\'/g, "'")}"`);
const all = table(rust, "ALL");
const everything = [...all.matchAll(new RegExp(`^ {4}(pure|machine|host)\\(\\s*${literal},\\s*${literal},\\s*(?:(\\w+),\\s*)?${literal},?\\s*\\)`, "gm"))].map(
  ([, run, name, sig, effect, about]) => ({ run, name, sig, effect: effect?.toLowerCase(), about: unescape(about) }),
);
const entries = [...all.matchAll(/^ {4}(pure|machine|host)\(/gm)].length;
if (!entries || entries !== everything.length) throw new Error(`read ${everything.length} of ${entries} builtins: the table has a form that this script does not know`);
// What the compiler calls for the files of views. No program can write these names.
const builtins = everything.filter((b) => !b.name.startsWith("html."));
const pairs = (text) => [...text.matchAll(new RegExp(`\\(${literal}, ${literal}\\)`, "g"))].map(([, a, b]) => [a, b]);
const same = pairs(table(rust, "SAME"));
const nothing = [...table(rust, "NOTHING").matchAll(new RegExp(literal, "g"))].map(([, name]) => name);
const records = pairs(table(types, "RECORDS"));

/** `([T], fn(T) -> U) -> [U]` of `list.map` as `[T].map(fn(T) -> U) -> [U]`. */
function call({ name, sig }) {
  let depth = 0;
  let end = 0;
  const commas = [];
  for (let i = 0; i < sig.length; i++) {
    if ("([{<".includes(sig[i])) depth++;
    if (")]}".includes(sig[i]) || (sig[i] === ">" && sig[i - 1] !== "-")) depth--;
    if (sig[i] === "," && depth === 1) commas.push(i);
    if (depth === 0) {
      end = i;
      break;
    }
  }
  const [receiver, method] = name.includes(".") ? name.split(".") : [undefined, name];
  const rest = sig.slice(end + 1);
  if (!receiver) return `${method}${sig}`;
  const first = sig.slice(1, commas[0] ?? end).replace(/^mut /, "");
  return `${first}.${method}(${commas.length ? sig.slice(commas[0] + 1, end).trim() : ""})${rest}`;
}

// They count as reading, and are no files.
const given = ["args", "stdin", "wait", "udp"];
const windows = (b) => ["window", "gamepad", "image", "picture", "image.size"].includes(b.name) || b.name.startsWith("window.") || b.name.startsWith("gl_");
const sounds = (b) => /^(sound|tone|playing)(\.|$)/.test(b.name);
const databases = (b) => ["sqlite", "postgres"].includes(b.name) || /^(db|cursor)\./.test(b.name);
const visitors = (b) => /^(session|password_|random_|jwt_|refresh_|oidc_)/.test(b.name) || ["http_cookies", "http_bearer", "http_set_cookie", "web_allow_origin", "hmac_sha256", "same_secret", "rate_limit"].includes(b.name);
const groups = [
  { id: "files", en: "Files", es: "Archivos", has: (b) => ["read", "write"].includes(b.effect) && !b.name.includes(".") && !given.includes(b.name) && !windows(b) && !sounds(b) && !databases(b) && !visitors(b) },
  { id: "databases", en: "Databases: Db and Cursor", es: "Bases de datos: Db y Cursor", has: databases },
  { id: "programs", en: "Programs, network and environment", es: "Programas, red y entorno", has: (b) => (["exec", "net", "listen", "env"].includes(b.effect) && !b.name.includes(".") && !visitors(b) && !databases(b)) || given.includes(b.name) },
  { id: "anywhere", en: "Everywhere", es: "En todas partes", has: (b) => !b.effect && !b.name.includes(".") && !visitors(b) },
  { id: "visitors", en: "Servers and their visitors", es: "Servidores y sus visitantes", has: visitors },
  ...[
    ["str", "Text: Str", "Texto: Str"],
    ["int", "Int", "Int"],
    ["float", "Float", "Float"],
    ["bytes", "Bytes", "Bytes"],
    ["json", "Json", "Json"],
    ["list", "Lists: [T]", "Listas: [T]"],
    ["map", "Maps: {K: V}", "Mapas: {K: V}"],
    ["option", "Option", "Option"],
    ["result", "Result", "Result"],
    ["shared", "One value for everybody: Shared<T>", "Un valor para todos: Shared<T>"],
    ["ws", "WebSocket connections", "Conexiones WebSocket"],
    ["tcp", "Connections: Tcp", "Conexiones: Tcp"],
    ["listener", "Waiting for connections: Listener", "Esperar conexiones: Listener"],
    ["udp", "Packets: Udp", "Paquetes: Udp"],
    ["open", "Everything that stays open: Tcp, Listener, Udp, Window, GlWindow, Image, Playing", "Todo lo que queda abierto: Tcp, Listener, Udp, Window, GlWindow, Image, Playing"],
  ].map(([id, en, es]) => ({ id, en, es, has: (b) => b.name.startsWith(`${id}.`) })),
  { id: "windows", en: "Windows: Window, GlWindow, Image", es: "Ventanas: Window, GlWindow, Image", has: windows },
  { id: "sounds", en: "Sound: Sound, Playing", es: "Sonido: Sound, Playing", has: sounds },
];
const lost = builtins.filter((b) => groups.filter((group) => group.has(b)).length !== 1);
if (lost.length) throw new Error(`in no group or in several: ${lost.map((b) => b.name)}`);

const words = {
  en: {
    title: "Builtin functions",
    description: `All ${builtins.length} builtin functions and methods, with their types and what they touch.`,
    intro: [
      `This page has every function that comes with Tanda, so that you can look up a name, its types and what it touches. There are ${builtins.length}. \`tanda builtins WORD\` finds the same in the terminal.`,
      "`[T].map(fn(T) -> U) -> [U]` is a method: it is called as `xs.map(f)`. `T`, `U`, `K`, `V` and `E` stand for any type. A function without a dot in front can also be called as a method of its first argument: `read(p)` and `p.read()` are the same. A range works wherever a list of Int does.",
      "A builtin that fails stops the program, and no file changes. [Errors](/errors/) says how to go on instead.",
    ],
    form: "Form", touches: "Touches", about: "What it does", changes: "Changes the variable.",
    records: "Records that builtins give back", recordsText: "These are ordinary records with a name.", record: "Record", fields: "Fields",
    same: "Names from other languages",
    sameText: "These names are accepted and mean the builtin beside them.",
    accepted: "Accepted", means: "Means",
    nothing: (list) => `These methods of other languages are accepted and do nothing, because values are copied when needed: ${list}.`,
  },
  es: {
    title: "Funciones incluidas",
    description: `Las ${builtins.length} funciones y métodos incluidos, con sus tipos y lo que tocan.`,
    intro: [
      `Esta página tiene todas las funciones que vienen con Tanda, para buscar un nombre, sus tipos y lo que toca. Son ${builtins.length}. \`tanda builtins PALABRA\` busca lo mismo en la terminal.`,
      "`[T].map(fn(T) -> U) -> [U]` es un método: se llama `xs.map(f)`. `T`, `U`, `K`, `V` y `E` son cualquier tipo. Una función sin punto adelante también se puede llamar como método de su primer argumento: `read(p)` y `p.read()` son lo mismo. Un rango sirve donde sirve una lista de Int.",
      "Una función incluida que falla detiene el programa, y no cambia ningún archivo. [Errores](/es/errors/) explica cómo seguir en ese caso.",
    ],
    form: "Forma", touches: "Toca", about: "Qué hace", changes: "Cambia la variable.",
    records: "Registros que devuelven", recordsText: "Son registros comunes, con nombre.", record: "Registro", fields: "Campos",
    same: "Nombres de otros lenguajes",
    sameText: "Estos nombres se aceptan y significan la función que está al lado.",
    accepted: "Se acepta", means: "Significa",
    nothing: (list) => `Estos métodos de otros lenguajes se aceptan y no hacen nada, porque los valores se copian cuando hace falta: ${list}.`,
  },
};

const code = (text) => `\`${text}\``;
/** The form as HTML: the name in bold, and arrows that do not break in two. src/lib/markdown.mjs turns it back for the plain pages. */
function form(b) {
  const name = b.name.split(".").pop();
  const html = call(b).replace(/[&<>{}]/g, (sign) => `&#${sign.charCodeAt(0)};`);
  const at = html.indexOf(`${name}(`);
  const rest = html.slice(at + name.length).replaceAll("-&#62;", "<i>-&#62;</i>");
  return `<code id="fn-${b.name.replace(".", "-")}">${html.slice(0, at)}<b>${name}</b>${rest}</code>`;
}
const cell = (text) => text.replace(/\s*\n\s*/g, " ").replace(/\\?\|/g, "\\|");
const rows = (head, lines) => [`| ${head.join(" | ")} |`, `|${head.map(() => "---").join("|")}|`, ...lines.map((line) => `| ${line.join(" | ")} |`)].join("\n");

function page(lang) {
  const w = words[lang];
  const file = new URL(`src/data/builtins.${lang}.json`, site);
  const texts = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : {};
  const unknown = Object.keys(texts).filter((name) => !builtins.some((b) => b.name === name));
  if (unknown.length) console.warn(`builtins: ${lang} explains what does not exist: ${unknown.join(", ")}`);
  const missing = builtins.filter((b) => !texts[b.name]).map((b) => b.name);
  if (missing.length) console.warn(`builtins: ${missing.length} without an explanation in ${lang}: ${missing.slice(0, 8).join(", ")}${missing.length > 8 ? " ..." : ""}`);
  const about = (b) => cell([texts[b.name] ?? b.about.replace(/[*_<\\]/g, "\\$&"), /^\(mut /.test(b.sig) ? w.changes : ""].filter(Boolean).join(" "));

  const sections = groups.map((group) => {
    const some = builtins.filter(group.has);
    const touching = some[0].effect !== undefined && group.id !== "visitors";
    const head = touching ? [w.form, w.touches, w.about] : [w.form, w.about];
    const lines = some.map((b) => {
      return touching ? [form(b), code(b.effect), about(b)] : [form(b), about(b)];
    });
    return `## ${group[lang]}\n\n${rows(head, lines)}`;
  });
  return `${[
    `---\ntitle: ${w.title}\ndescription: ${w.description}\neditUrl: false\n---`,
    "<!-- Made by tools/builtins.mjs. Change crates/core/src/builtins.rs or src/data/builtins.*.json instead. -->",
    ...w.intro,
    ...sections,
    `## ${w.records}`,
    w.recordsText,
    rows([w.record, w.fields], records.map(([name, fields]) => [`<span id="record-${name.toLowerCase()}">${code(name)}</span>`, code(fields)])),
    `## ${w.same}`,
    w.sameText,
    rows([w.accepted, w.means], same.map(([a, b]) => [code(a), code(b)])),
    w.nothing(nothing.map(code).join(", ")),
  ].join("\n\n")}\n`;
}

let old = 0;
for (const lang of ["en", "es"]) {
  const text = page(lang);
  if (existsSync(target(lang)) && readFileSync(target(lang), "utf8") === text) continue;
  old++;
  if (!check) writeFileSync(target(lang), text);
}
console.log(`builtins: ${builtins.length}, ${check ? `${old} pages out of date` : `${old} pages written`}`);
if (check && old) process.exit(1);
