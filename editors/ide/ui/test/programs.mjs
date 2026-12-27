// What the programs of the examples do in the fake host.

/** @param {import("../src/host").Permission["kind"]} kind @param {import("../src/host").Permission["reach"]} reach @param {string} en @param {string} es @param {string[]} [names] @returns {import("../src/host").Permission[]} */
export const needs = (kind, reach, en, es, names = []) => [{ kind, names, reach, words: { en, es } }];

const moved = (/** @type {string} */ folder) =>
  Object.fromEntries(["orders", "stock", "users"].map((name) => [`${folder}/${name}.json`, `{\n  "name": "${name}",\n  "server": {\n    "host": "localhost",\n    "port": 9000\n  }\n}\n`]));
const raised = "name,kind,price\nDesk lamp,lamp,13200\nFloor lamp,lamp,37400\nOak table,table,98000\nReading lamp,lamp,17050\nStool,chair,21000\n";
const failed = { code: "R002", message: "assert failed: 1100 == 1101", line: 14, column: 3, fix: null };

/** @type {Record<string, import("../src/fake-host.js").Script>} */
export const programs = {
  "services/port.tanda": {
    needs: needs("write", "folder", "Write files in “services”.", "Escribir archivos en «services».", ["services"]),
    printed: ["3 files"],
    value: "Files with the new port: 3",
    writes: moved("services"),
  },
  "servicios/puerto.tanda": {
    needs: needs("write", "folder", "Write files in “servicios”.", "Escribir archivos en «servicios».", ["servicios"]),
    printed: ["3 archivos"],
    value: "Archivos con el puerto nuevo: 3",
    writes: moved("servicios"),
  },
  "prices/raise.tanda": {
    needs: needs("write", "folder", "Write files in “prices”.", "Escribir archivos en «prices».", ["prices"]),
    value: "All together: 180500 -> 186650",
    writes: { "prices/products.csv": raised, "prices/summary.txt": "before: 180500\nafter: 186650\n" },
    tests: [{ name: "ten percent more", line: 13, ok: false, printed: "", problem: failed }],
  },
  "precios/aumento.tanda": {
    needs: [
      ...needs("write", "folder", "Write files in “precios”.", "Escribir archivos en «precios».", ["precios"]),
      ...needs("exec", "all", "Start the program “git”.", "Iniciar el programa «git».", ["git"]),
    ],
    tests: [{ name: "diez por ciento más", line: 13, ok: true, printed: "", problem: null }],
  },
};
