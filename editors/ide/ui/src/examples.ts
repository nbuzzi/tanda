// The examples of the first screen: small files and one program, in both languages. A test plans and tests each one with the real `tanda`.
import type { Language, Path } from "./host";

export interface Example {
  id: "prices" | "config" | "rename";
  /** The first one is the program; the rest is what it works on. */
  files: [Path, string][];
}

const prices = (w: Record<"folder" | "table" | "program" | "summary" | "head" | "kind" | "rows" | "intro" | "test" | "total" | "before" | "after", string>): Example => ({
  id: "prices",
  files: [
    [
      `${w.folder}/${w.program}.tanda`,
      `// ${w.intro}
needs write("${w.folder}")

struct Product { ${w.head.split(",").map((name, i) => `${name}: ${i === 2 ? "Int" : "Str"}`).join(", ")} }

const KIND: Str = "${w.kind}";
const PERCENT: Int = 10;

fn raised(price: Int) -> Int {
  price + price * PERCENT / 100
}

test "${w.test}" {
  assert raised(1000) == 1100;
}

let old = read("${w.folder}/${w.table}.csv").csv::<Product>();
let new = old.map(|p| if p.${w.head.split(",")[1]} == KIND { {${w.head.split(",")[2]}: raised(p.${w.head.split(",")[2]}), ..p} } else { p });
write("${w.folder}/${w.table}.csv", new.csv());

let before = old.map(|p| p.${w.head.split(",")[2]}).sum();
let after = new.map(|p| p.${w.head.split(",")[2]}).sum();
write("${w.folder}/${w.summary}.txt", f"${w.before}: {before}\\n${w.after}: {after}\\n");
f"${w.total}: {before} -> {after}"
`,
    ],
    [`${w.folder}/${w.table}.csv`, `${w.head}\n${w.rows}\n`],
  ],
});

const config = (w: Record<"folder" | "program" | "intro" | "test" | "missing" | "done", string>): Example => ({
  id: "config",
  files: [
    [
      `${w.folder}/${w.program}.tanda`,
      `// ${w.intro}
needs write("${w.folder}")

const PORT: Int = 9000;

fn moved(text: Str) -> Str {
  let mut conf = text.json();
  conf.server.port = PORT;
  conf.to_json_pretty() + "\\n"
}

test "${w.test}" {
  let conf = moved("{\\"name\\": \\"a\\", \\"server\\": {\\"port\\": 80}}").json();
  assert conf.server.port.int() == PORT;
  assert conf.name.str() == "a";
}

let all = files("${w.folder}/**/*.json");
for f in all {
  write(f.path, moved(read(f.path)));
}
for f in all {
  if read(f.path).json().server.port.int() != PORT {
    fail(f"${w.missing} {f.path}");
  }
}
f"${w.done}: {all.len()}"
`,
    ],
    ...["orders", "stock", "users"].map((name, i): [Path, string] => [
      `${w.folder}/${name}.json`,
      `{\n  "name": "${name}",\n  "server": {\n    "host": "localhost",\n    "port": ${8080 + i}\n  }\n}\n`,
    ]),
  ],
});

const rename = (w: Record<"folder" | "program" | "intro" | "test" | "nothing", string>): Example => ({
  id: "rename",
  files: [
    [
      `${w.folder}/${w.program}.tanda`,
      `// ${w.intro}
needs write("${w.folder}")

const OLD: Str = "getUser";
const NEW: Str = "loadUser";

fn renamed(text: Str) -> Str {
  text.replace_re(f"\\\\b{OLD}\\\\b", NEW)
}

test "${w.test}" {
  assert renamed("getUser(1) + getUserName()") == "loadUser(1) + getUserName()";
}

let places = search("${w.folder}/**/*.ts", f"\\\\b{OLD}\\\\b");
if places.is_empty() {
  fail(f"${w.nothing} {OLD}");
}
for path in places.map(|hit| hit.path).unique() {
  write(path, renamed(read(path)));
}
places
`,
    ],
    [
      `${w.folder}/src/users.ts`,
      `export interface User {\n  id: number;\n  name: string;\n}\n\nconst users: User[] = [{ id: 1, name: "Ana" }];\n\nexport function getUser(id: number): User | undefined {\n  return users.find((user) => user.id === id);\n}\n`,
    ],
    [`${w.folder}/src/names.ts`, `import { getUser } from "./users";\n\nexport function getUserName(id: number): string {\n  return getUser(id)?.name ?? "";\n}\n`],
    [`${w.folder}/src/index.ts`, `import { getUserName } from "./names";\nimport { getUser } from "./users";\n\nconsole.log(getUser(1), getUserName(1));\n`],
  ],
});

export const examples: Record<Language, Example[]> = {
  en: [
    prices({
      folder: "prices", table: "products", program: "raise", summary: "summary", head: "name,kind,price", kind: "lamp", test: "ten percent more",
      rows: "Desk lamp,lamp,12000\nFloor lamp,lamp,34000\nOak table,table,98000\nReading lamp,lamp,15500\nStool,chair,21000",
      intro: "Raises the price of all lamps by ten percent, and writes a summary.",
      total: "All together", before: "before", after: "after",
    }),
    config({
      folder: "services", program: "port", test: "changes the port and keeps the rest", missing: "the old port is still in", done: "Files with the new port",
      intro: "Writes the same port into every JSON file, and then checks each one.",
    }),
    rename({
      folder: "users", program: "rename", test: "leaves longer names alone", nothing: "nobody uses",
      intro: "Gives a function a new name in all TypeScript files. The answer shows where it was.",
    }),
  ],
  es: [
    prices({
      folder: "precios", table: "productos", program: "aumento", summary: "resumen", head: "nombre,tipo,precio", kind: "lámpara", test: "diez por ciento más",
      rows: "Lámpara de escritorio,lámpara,12000\nLámpara de pie,lámpara,34000\nMesa de roble,mesa,98000\nLámpara de lectura,lámpara,15500\nBanqueta,silla,21000",
      intro: "Sube diez por ciento el precio de todas las lámparas y escribe un resumen.",
      total: "En total", before: "antes", after: "después",
    }),
    config({
      folder: "servicios", program: "puerto", test: "cambia el puerto y deja lo demás", missing: "sigue el puerto viejo en", done: "Archivos con el puerto nuevo",
      intro: "Escribe el mismo puerto en cada archivo JSON y después controla uno por uno.",
    }),
    rename({
      folder: "usuarios", program: "renombrar", test: "no toca los nombres más largos", nothing: "nadie usa",
      intro: "Le cambia el nombre a una función en todos los archivos TypeScript. La respuesta muestra dónde estaba.",
    }),
  ],
};
