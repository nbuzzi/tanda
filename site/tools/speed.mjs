// Puts the results of bench/speed/run.py into src/data/speed.json, which the website reads. It changes no number and leaves nothing out that is worse.
// usage: node tools/speed.mjs [RESULTS.json]     without a file: ../bench/speed/results.json
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const site = new URL("../", import.meta.url);
const source = process.argv[2] ?? fileURLToPath(new URL("../bench/speed/results.json", site));
const target = process.env.SPEED_DATA ?? fileURLToPath(new URL("src/data/speed.json", site));
const known = ["tanda", "tanda_native", "python", "node", "rust", "c", "go", "csharp", "java", "lua", "luajit"];
const groups = ["work", "core", "long"];

// What each program does, in Spanish. The key is the English text of run.py: when it changes there, the old translation is not used for the new text.
const spanish = {
  "start and print one word": "iniciar y mostrar una palabra",
  "count the lines with ERROR in a log of 50,000 lines": "contar las líneas con ERROR en un log de 50 000 líneas",
  "group a CSV of 200,000 rows by region: count, sum, revenue": "agrupar por región un CSV de 200 000 filas: cantidad, suma, ingresos",
  "join 100,000 orders (CSV) with 20,000 customers (JSON)": "unir 100 000 pedidos (CSV) con 20 000 clientes (JSON)",
  "replace a name in the 200 of 300 files that have it": "reemplazar un nombre en los 200 de 300 archivos que lo tienen",
  "the 20 most frequent of 800,000 words": "las 20 más frecuentes de 800 000 palabras",
  "read a JSON file of 20 MB, change every record, write it": "leer un archivo JSON de 20 MB, cambiar cada registro y escribirlo",
  "fib(30) by recursion: 2.7 million calls": "fib(30) con recursión: 2,7 millones de llamadas",
  "5 million steps with whole numbers": "5 millones de pasos con números enteros",
  "300 x 300 points with floats": "300 x 300 puntos con floats",
  "20,000 steps of 5 bodies: fields of records in a list": "20 000 pasos de 5 cuerpos: campos de registros en una lista",
  "make and sort 1 million whole numbers": "generar y ordenar 1 millón de enteros",
  "put 1 million text keys in a map and find each one": "poner 1 millón de claves de texto en un mapa y buscar cada una",
  "make 1 million short texts and join them": "generar 1 millón de textos cortos y unirlos",
  "fib(38) by recursion: 126 million calls": "fib(38) con recursión: 126 millones de llamadas",
  "100 million steps with whole numbers": "100 millones de pasos con números enteros",
  "1,500 x 1,500 points with floats": "1500 x 1500 puntos con floats",
  "1 million steps of 5 bodies: fields of records in a list": "1 millón de pasos de 5 cuerpos: campos de registros en una lista",
};

function stop(why) {
  console.error(`stopped, ${target} stays as it was: ${why}`);
  process.exit(1);
}
const amount = (value, what) => (Number.isFinite(value) && value >= 0 ? value : stop(`${what} is ${value}, and not a number`));

if (!existsSync(source)) stop(`there is no ${source}`);
const results = JSON.parse(readFileSync(source, "utf8"));
if (results.format !== 1) stop(`this program reads format 1, not ${results.format}`);

function cell(result, what) {
  if ("error" in result) return { error: String(result.error) };
  const time = Object.fromEntries(["median", "min", "q1", "q3", "max"].map((key) => [key, amount(result.wall_ms[key], `${what} wall_ms.${key}`)]));
  return { runs: amount(result.runs, `${what} runs`), time, memory: amount(result.peak_mb, `${what} peak_mb`) };
}

function measured() {
  const { date, quiet, load, versions, settings } = results;
  const { processor, cores, memory_gb: memory, os, virtual_machine: virtual } = results.system;
  const languages = known.filter((language) => results.programs.some((program) => language in program.languages));
  if (!languages.includes("tanda") || languages.length < 2) stop("it does not compare Tanda with another language");
  const more = results.programs.flatMap((program) => Object.keys(program.languages)).find((language) => !known.includes(language));
  if (more) stop(`the site does not know the language ${more}`);
  return {
    state: "measured",
    date,
    quiet,
    others: Math.max(load.others_before, load.others_during),
    system: { processor, cores, memory, os, virtual },
    versions: Object.fromEntries(languages.map((language) => [language, versions[language].split(" ").at(-1)])),
    runs: { most: settings.runs, least: settings.least_runs },
    // How each language was built and started, and what could not be measured, with the reason. A program that is left out has no cell.
    options: results.options ?? {},
    leftOut: [
      ...Object.entries(results.left_out ?? {}).map(([language, reason]) => ({ language, reason })),
      ...results.programs.flatMap(({ name, languages: cells }) => Object.entries(cells).filter(([, cell]) => "left_out" in cell).map(([language, cell]) => ({ language, program: name, reason: cell.left_out }))),
    ],
    programs: results.programs.map(({ name, group, about, languages: cells }) => {
      if (!groups.includes(group)) stop(`the site does not know the group ${group} of ${name}`);
      return {
        name,
        group,
        about: { en: about, es: spanish[about] ?? stop(`there is no Spanish text for "${about}" (${name}): add it to tools/speed.mjs`) },
        languages: Object.fromEntries(languages.filter((language) => cells[language] && !("left_out" in cells[language])).map((language) => [language, cell(cells[language], `${name} ${language}`)])),
      };
    }),
  };
}

// Of a preliminary measurement the site gets no numbers, only that there is one.
const data = results.preliminary === false ? measured() : { state: "preliminary", date: results.date };
writeFileSync(target, `${JSON.stringify(data, null, 1)}\n`);
console.log(data.state === "measured" ? `${data.programs.length} programs of ${data.date}` : "preliminary: the site says so and shows no numbers");
