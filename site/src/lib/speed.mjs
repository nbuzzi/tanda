// What can be said about speed. All numbers come from src/data/speed/*.json, which tools/speed.mjs puts there, one file for each
// measurement. Any number of languages: their names and order are in src/data/languages.json.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const data = (path) => join(process.cwd(), "src/data", path);
const json = (path) => JSON.parse(readFileSync(data(path), "utf8"));
const known = json("languages.json").names;
const programWords = json("programs.json");
const files = Object.fromEntries(readdirSync(data("speed")).filter((name) => name.endsWith(".json")).map((name) => [name.slice(0, -5), json(`speed/${name}`)]));

export const words = {
  en: {
    preliminary: (all) => `A first measurement, with the build of ${all.date}${all.commit ? ` (commit ${all.commit})` : ""} and not with a release. It is repeated when something changes.`,
    hand: "Measured by hand, and not with the program that makes the other tables. It has times and no memory.",
    busy: (share) => `The machine was not quiet: other programs used up to ${share} of its processors. The times are longer than they should be, and small differences mean nothing.`,
    quiet: (share) => `The machine was quiet: other programs used at most ${share} of its processors.`,
    machine: ({ processor, cores, memory_gb, os, virtual_machine }) => `${processor}, ${cores} cores${virtual_machine ? " of a virtual machine" : ""}, ${memory_gb} GB, ${os}`,
    runs: ({ runs }) => `Median of up to ${runs} runs`,
    starts: (list) => `Every time is that of a whole process, so the start is in it: ${list}. In programs that take a few milliseconds the start is most of what you see.`,
    failed: "failed",
    time: "Time",
    memory: "Memory",
    program: "Program",
    other: "Compared with",
    slower: "Tanda slower",
    faster: "Tanda faster",
    side: { slower: "slower", faster: "faster", same: "about the same" },
    than: { slower: "slower than", faster: "faster than", same: "about as fast as" },
    count: (n, all, own = "Tanda") => `${own} is faster in ${n.faster} of ${all} programs, slower in ${n.slower}${n.same ? `, and too close to call in ${n.same}` : ""}.`,
    ratio: "Tanda against it",
    groups: { work: "Work: files, CSV, JSON", core: "Core: the language itself" },
    why: "Why it is slower.",
    native: "Why native code is slower here.",
    numbers: "All the numbers in a table",
    range: "middle half",
    least: "smallest",
    interpreter: "Its interpreter",
    times: "Time in ms: the median, and below it the middle half of the runs or the smallest",
    peaks: "Memory in MB: the most in use at one moment, median",
    mode: "Way to run",
    modes: { tanda: "tanda", "tanda-native": "tanda --native", "tanda-llvm": "tanda --llvm", "tanda-llvm-release": "tanda --llvm --release" },
    against: "Compared with",
    outcome: (n) => `${n.faster} faster, ${n.slower} slower, ${n.same} about the same`,
    tallies: "In how many programs each way of running Tanda is faster or slower",
    every: "Time in ms of a whole process, median. Marked: slower than the interpreter. For --llvm, with the code already kept",
    behind: "slower than the interpreter",
    first: "Time in ms of a first run, when clang has to make the code, and of a later one that finds it",
    cold: "first run",
    warm: "later runs",
    scale: "Shorter is better. Each group of bars starts at zero and has its own scale: compare bars inside of a group.",
    axis: "Each step of the scale is a factor of four. The same scale for every language.",
  },
  es: {
    preliminary: (all) => `Una primera medición, con la versión del ${all.date}${all.commit ? ` (commit ${all.commit})` : ""} y no con una publicada. Se repite cuando algo cambia.`,
    hand: "Se midió a mano, y no con el programa que arma las otras tablas. Tiene tiempos y no memoria.",
    busy: (share) => `La máquina no estaba libre: otros programas usaron hasta ${share} de sus procesadores. Los tiempos son más largos de lo que deberían, y las diferencias chicas no dicen nada.`,
    quiet: (share) => `La máquina estaba libre: otros programas usaron como máximo ${share} de sus procesadores.`,
    machine: ({ processor, cores, memory_gb, os, virtual_machine }) => `${processor}, ${cores} núcleos${virtual_machine ? " de una máquina virtual" : ""}, ${String(memory_gb).replace(".", ",")} GB, ${os}`,
    runs: ({ runs }) => `Mediana de hasta ${runs} corridas`,
    starts: (list) => `Cada tiempo es el de un proceso entero, así que incluye el arranque: ${list}. En los programas que tardan unos pocos milisegundos, casi todo lo que ves es el arranque.`,
    failed: "falló",
    time: "Tiempo",
    memory: "Memoria",
    program: "Programa",
    other: "Comparado con",
    slower: "Tanda más lento",
    faster: "Tanda más rápido",
    side: { slower: "más lento", faster: "más rápido", same: "casi igual" },
    than: { slower: "más lento que", faster: "más rápido que", same: "casi igual que" },
    count: (n, all, own = "Tanda") => `${own} es más rápido en ${n.faster} de ${all} programas, más lento en ${n.slower}${n.same ? `, y en ${n.same} la diferencia es muy chica para decidir` : ""}.`,
    ratio: "Tanda frente a él",
    groups: { work: "Trabajo: archivos, CSV, JSON", core: "Núcleo: el lenguaje solo" },
    why: "Por qué es más lento.",
    native: "Por qué el código nativo es más lento acá.",
    numbers: "Todos los números en una tabla",
    range: "mitad central",
    least: "mínimo",
    interpreter: "Su intérprete",
    times: "Tiempo en ms: la mediana y, debajo, la mitad central de las corridas o el mínimo",
    peaks: "Memoria en MB: la máxima en uso en un momento, mediana",
    mode: "Forma de correr",
    modes: { tanda: "tanda", "tanda-native": "tanda --native", "tanda-llvm": "tanda --llvm", "tanda-llvm-release": "tanda --llvm --release" },
    against: "Comparado con",
    outcome: (n) => `${n.faster} más rápido, ${n.slower} más lento, ${n.same} casi igual`,
    tallies: "En cuántos programas cada forma de correr Tanda es más rápida o más lenta",
    every: "Tiempo en ms de un proceso entero, mediana. Marcado: más lento que el intérprete. En --llvm, con el código ya guardado",
    behind: "más lento que el intérprete",
    first: "Tiempo en ms de una primera corrida, cuando clang tiene que generar el código, y de una posterior que lo encuentra",
    cold: "primera corrida",
    warm: "las siguientes",
    scale: "Más corta es mejor. Cada grupo de barras empieza en cero y tiene su propia escala: compará barras dentro de un grupo.",
    axis: "Cada paso de la escala es un factor de cuatro. La escala es la misma para todos los lenguajes.",
  },
};

/** One decimal below 10. In Spanish a space separates thousands, as in the pages. */
export const number = (lang, value) => {
  const digits = value < 10 ? 1 : 0;
  const text = new Intl.NumberFormat(lang, { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: "always" }).format(value);
  return lang === "es" ? text.replaceAll(".", "\u202f") : text;
};
export const nameOf = (language, lang) => known[language][lang] ?? known[language].name;
const percent = (lang, share) => new Intl.NumberFormat(lang, { style: "percent", maximumFractionDigits: 1 }).format(share);

/**
 * How much faster or slower `a` is than `b`. It is "same" when the middle halves of the runs overlap, as in bench/speed/report.py, and also
 * below a difference of 5%: nobody feels that, and another day it can be the other way round.
 */
export function compare(a, b) {
  const [one, two] = [a.wall_ms, b.wall_ms];
  const times = Math.max(one.median, two.median) / Math.min(one.median, two.median);
  const near = times < 1.05 || ("q1" in one && "q1" in two && one.q1 <= two.q3 && two.q1 <= one.q3);
  const side = one.median < two.median ? "faster" : "slower";
  return { side, word: near ? "same" : side, times };
}
const ran = (cell) => cell && !("error" in cell);

/** Everything that the charts show of a measurement. `own` is the Tanda that the others are compared with, and `only` names some programs. */
export function report(id, lang, own = "tanda", only) {
  const all = files[id];
  if (!all) throw new Error(`there is no measurement src/data/speed/${id}.json`);
  for (const name of only ?? []) if (!all.programs.some((program) => program.name === name)) throw new Error(`${id}.json has no program ${name}`);
  const w = words[lang];
  const used = Object.keys(known).filter((language) => all.programs.some((program) => language in program.languages));
  // Native code is compared with the interpreter as well. The interpreter is only compared with other languages.
  const others = used.filter((language) => language !== own && (own !== "tanda" || !language.startsWith("tanda")));
  const programs = all.programs.filter(({ name }) => !only || only.includes(name)).map(({ name, group, languages }) => {
    const mine = languages[own];
    const against = Object.fromEntries(others.filter((other) => ran(mine) && ran(languages[other])).map((other) => [other, compare(mine, languages[other])]));
    const [plain, native] = [languages.tanda, languages["tanda-native"]];
    const behind = used.some((other) => !other.startsWith("tanda") && !known[other].compiled && ran(plain) && ran(languages[other]) && compare(plain, languages[other]).word === "slower");
    const texts = programWords[name];
    return {
      name,
      group,
      about: texts[lang],
      cells: languages,
      against,
      why: [
        ...(behind && texts.slow ? [{ title: w.why, text: texts.slow[lang] }] : []),
        ...(ran(plain) && ran(native) && compare(native, plain).word === "slower" && texts.native ? [{ title: w.native, text: texts.native[lang] }] : []),
      ],
    };
  });
  const start = all.programs.find(({ name }) => name === "start")?.languages;
  const share = percent(lang, Math.max(all.load.others_before, all.load.others_during));
  return {
    id,
    own,
    os: all.system.os.split(" ")[0],
    date: all.date,
    used,
    others,
    memory: all.programs.some(({ languages }) => Object.values(languages).some((cell) => "peak_mb" in cell)),
    conditions: [
      `${w.machine(all.system)}.`,
      `${[...used.filter((language) => language === "tanda" || !language.startsWith("tanda")).map((language) => `${nameOf(language, lang)} ${all.versions[language].split(" ").at(-1)}`), ...(all.versions.clang ? [`clang ${all.versions.clang}`] : [])].join(", ")}.`,
      `${w.runs(all.settings)}, ${all.date}.`,
      all.quiet ? w.quiet(share) : w.busy(share),
      ...(all.preliminary === false ? [] : [w.preliminary(all)]),
      ...(all.by_hand ? [w.hand] : []),
    ],
    quiet: all.quiet,
    starts: start ? w.starts(used.filter((language) => ran(start[language])).map((language) => `${nameOf(language, lang)} ${number(lang, start[language].wall_ms.median)} ms`).join(", ")) : "",
    programs,
    groups: ["work", "core"].map((group) => ({ group, title: w.groups[group], programs: programs.filter((program) => program.group === group) })).filter(({ programs }) => programs.length),
    /** {faster, slower, same}: in how many programs */
    tally: Object.fromEntries(
      others.map((other) => {
        const found = programs.map((program) => program.against[other]).filter(Boolean);
        return [other, { all: found.length, ...Object.fromEntries(["faster", "slower", "same"].map((word) => [word, found.filter((one) => one.word === word).length])) }];
      }),
    ),
  };
}

/**
 * Every way of running Tanda beside each other and beside the other languages. `tallies` compares each with the interpreter and with
 * each other language, and `first` has the programs whose first run with LLVM was timed.
 */
export function modes(id, lang) {
  const all = report(id, lang);
  const tandas = all.used.filter((language) => language.startsWith("tanda"));
  const others = all.used.filter((language) => !language.startsWith("tanda"));
  const tallies = tandas.map((mode) => ({
    mode,
    against: ["tanda", ...others].map((other) => {
      if (mode === other) return null;
      const found = all.programs.filter(({ cells }) => ran(cells[mode]) && ran(cells[other])).map(({ cells }) => compare(cells[mode], cells[other]).word);
      return { other, ...Object.fromEntries(["faster", "slower", "same"].map((word) => [word, found.filter((one) => one === word).length])) };
    }),
  }));
  const cold = tandas.filter((mode) => all.programs.some(({ cells }) => cells[mode]?.first_ms));
  return { all, tandas, others, tallies, cold, first: all.programs.filter(({ cells }) => cold.some((mode) => cells[mode]?.first_ms)) };
}

/** Is this way of running slower in this program than the interpreter? */
export const behind = (cells, mode) => mode !== "tanda" && ran(cells[mode]) && ran(cells.tanda) && compare(cells[mode], cells.tanda).word === "slower";

/** The same as Markdown. */
export function modesText(id, lang) {
  const w = words[lang];
  const { all, others, tallies, cold, first } = modes(id, lang);
  const row = (cells) => `| ${cells.join(" | ")} |`;
  const table = (head, rows) => [row(head), row(head.map(() => "---")), ...rows.map(row)].join("\n");
  const heads = [w.interpreter, ...others.map((other) => nameOf(other, lang))];
  return [
    w.tallies,
    table([w.mode, ...heads], tallies.map(({ mode, against }) => [w.modes[mode], ...against.map((one) => (one ? w.outcome(one) : "–"))])),
    ...(cold.length
      ? [
          w.first,
          table(
            [w.program, ...cold.flatMap((mode) => [`${w.modes[mode]}, ${w.cold}`, `${w.modes[mode]}, ${w.warm}`])],
            first.map(({ name, cells }) => [name, ...cold.flatMap((mode) => [cells[mode]?.first_ms, cells[mode]?.wall_ms].map((time) => (time ? number(lang, time.median) : "–")))]),
          ),
        ]
      : []),
    speedText(id, lang),
  ].join("\n\n");
}

/** `3.2× slower`. The number stays where the difference is too small to call. */
export const verdict = (lang, { word, times }) => (word === "same" ? words[lang].side.same : `${times < 1.1 ? new Intl.NumberFormat(lang, { maximumFractionDigits: 2 }).format(times) : number(lang, times)}× ${words[lang].side[word]}`);

/** In how many programs it wins and loses, one line for each language, as Markdown. */
export function tallyText(id, lang, own = "tanda") {
  const all = report(id, lang, own);
  return all.others.map((other) => `- ${nameOf(other, lang)}: ${words[lang].count(all.tally[other], all.tally[other].all, nameOf(own, lang))}`).join("\n");
}

/** The same as Markdown, for llms.txt and "copy page". */
export function speedText(id, lang, only) {
  const w = words[lang];
  const all = report(id, lang, "tanda", only);
  const row = (cells) => `| ${cells.join(" | ")} |`;
  const table = (head, rows) => [row(head), row(head.map(() => "---")), ...rows.map(row)].join("\n");
  const head = [w.program, ...all.used.map((language) => nameOf(language, lang))];
  const cells = (show) => all.programs.map(({ name, about, cells }) => [`${name}: ${about}`, ...all.used.map((language) => (ran(cells[language]) ? show(cells[language]) : cells[language] ? w.failed : "–"))]);
  return [
    all.conditions.join(" "),
    all.starts,
    ...(only ? [] : [tallyText(id, lang)]),
    `${w.time}, ms`,
    table(head, cells((cell) => number(lang, cell.wall_ms.median))),
    ...(all.memory ? [w.peaks, table(head, cells((cell) => number(lang, cell.peak_mb)))] : []),
    ...all.programs.flatMap(({ name, why }) => why.map(({ title, text }) => `**${name}.** ${title} ${text}`)),
  ].join("\n\n");
}
