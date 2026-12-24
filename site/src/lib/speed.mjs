// What can be said about speed. All numbers come from src/data/speed.json, which tools/speed.mjs makes.
import { readFileSync } from "node:fs";
import { join } from "node:path";

export const speed = JSON.parse(readFileSync(join(process.cwd(), "src/data/speed.json"), "utf8"));
export const measured = speed.state === "measured";
export const names = {
  tanda: "Tanda", tanda_native: "Tanda --native", python: "Python", node: "Node.js", rust: "Rust",
  c: "C", go: "Go", csharp: "C#", java: "Java", lua: "Lua", luajit: "LuaJIT",
};
const languages = measured ? Object.keys(speed.versions) : [];
const others = languages.filter((language) => !language.startsWith("tanda"));

export const words = {
  en: {
    none: ["Nothing measured yet.", "There is no result. When there is one, every program appears here, also those where Tanda is slower."],
    preliminary: ["Only a preliminary measurement.", "There is one of {date}, made with a build from before the release. Its numbers will change, so they are not shown."],
    busy: (share) => `The machine was not quiet: other programs used up to ${share} of its processors. The times are longer than they should be, and small differences mean nothing.`,
    machine: ({ processor, cores, memory, os, virtual }) => `${processor}, ${cores} cores${virtual ? " of a virtual machine" : ""}, ${memory} GB, ${os}`,
    setup: "Measured on",
    failed: "failed",
    failures: "Tanda failed in",
    time: "Time",
    memory: "Memory",
    program: "Program",
    against: "Tanda against",
    count: "By time, in how many of the programs:",
    slower: "slower",
    unclear: "unclear",
    faster: "faster",
    than: { slower: "slower than", faster: "faster than" },
    no: "none",
    groups: { work: "Work: what agents do", core: "Core: the language itself", long: "Core with more work: starting the process counts less" },
    times: "Time in ms: the median, and below it the middle half of the runs",
    peaks: "Memory in MB: the most in use at one moment, median",
    scale: "Less is better. Every group of bars starts at zero and has a scale of its own, in which the longest bar fills the width: compare bars inside of a group, and not between groups. The line under the name of a program compares the time.",
  },
  es: {
    none: ["Todavía no se midió nada.", "No hay resultados. Cuando los haya, van a estar acá todos los programas, también aquellos en los que Tanda es más lento."],
    preliminary: ["Solo hay una medición preliminar.", "Es del {date} y se hizo con una versión anterior a la publicación. Sus números van a cambiar, así que no se muestran."],
    busy: (share) => `La máquina no estaba libre: otros programas usaron hasta ${share} de sus procesadores. Los tiempos son más largos de lo que deberían, y las diferencias chicas no dicen nada.`,
    machine: ({ processor, cores, memory, os, virtual }) => `${processor}, ${cores} núcleos${virtual ? " de una máquina virtual" : ""}, ${memory} GB, ${os}`,
    setup: "Medido en",
    failed: "falló",
    failures: "Tanda falló en",
    time: "Tiempo",
    memory: "Memoria",
    program: "Programa",
    against: "Tanda frente a",
    count: "Por tiempo, en cuántos de los programas:",
    slower: "más lento",
    unclear: "dudoso",
    faster: "más rápido",
    than: { slower: "más lento que", faster: "más rápido que" },
    no: "ninguno",
    groups: { work: "Trabajo: lo que hacen los agentes", core: "Núcleo: el lenguaje solo", long: "Núcleo con más trabajo: el inicio del proceso pesa menos" },
    times: "Tiempo en ms: la mediana y, debajo, la mitad central de las corridas",
    peaks: "Memoria en MB: la máxima en uso en un momento, mediana",
    scale: "Menos es mejor. Cada grupo de barras empieza en cero y tiene su propia escala, en la que la barra más larga ocupa todo el ancho: compará barras dentro de un grupo, y no entre grupos. La línea debajo del nombre de un programa compara el tiempo.",
  },
};

/** A number with the same rounding in the charts and in the tables: one decimal below 10. In Spanish a space separates thousands, as in the pages. */
export const number = (lang, value) => {
  const digits = value < 10 ? 1 : 0;
  const text = new Intl.NumberFormat(lang, { minimumFractionDigits: digits, maximumFractionDigits: digits, useGrouping: "always" }).format(value);
  return lang === "es" ? text.replaceAll(".", "\u202f") : text;
};

/** Tanda against another language, as in bench/speed/report.py: when the middle halves of the runs overlap, it is unclear. */
function compare({ time: a }, { time: b }) {
  const faster = a.median < b.median;
  const side = faster ? "faster" : "slower";
  return { side, word: a.q1 <= b.q3 && b.q1 <= a.q3 ? "unclear" : side, times: faster ? b.median / a.median : a.median / b.median };
}

const ran = (cell) => cell && !("error" in cell);

/** `3.2× slower than Python`, with a word in front when that is not sure. */
export const verdict = (lang, v) => `${v.word === "unclear" ? `${words[lang].unclear}: ` : ""}${number(lang, v.times)}× ${words[lang].than[v.side]} ${names[v.other]}`;

/** Why there are no numbers: a beginning in bold, and the rest. */
export const reason = (lang) => words[lang][speed.state].map((text) => text.replace("{date}", speed.date));

/** Everything that the page shows, in words and numbers. Slower comes first. */
export function report(lang) {
  const w = words[lang];
  const verdicts = ({ languages: cells }) =>
    others.filter((other) => ran(cells.tanda) && ran(cells[other])).map((other) => ({ other, ...compare(cells.tanda, cells[other]) }));
  return {
    machine: `${w.setup}: ${w.machine(speed.system)}. ${languages.map((language) => `${names[language]} ${speed.versions[language]}`).join(", ")}. ${speed.date}.`,
    busy: speed.quiet ? "" : w.busy(new Intl.NumberFormat(lang, { style: "percent" }).format(speed.others)),
    failures: speed.programs.filter(({ languages: cells }) => cells.tanda?.error).map(({ name, languages: cells }) => ({ name, error: cells.tanda.error })),
    languages,
    summary: others.map((other) => ({
      other,
      ...Object.fromEntries(
        ["slower", "unclear", "faster"].map((word) => [
          word,
          speed.programs.flatMap((program) => verdicts(program).filter((v) => v.other === other && v.word === word).map((v) => ({ name: program.name, times: v.times }))),
        ]),
      ),
    })),
    groups: ["work", "core", "long"]
      .map((group) => ({ group, title: w.groups[group], programs: speed.programs.filter((program) => program.group === group).map((program) => ({ ...program, about: program.about[lang], verdicts: verdicts(program) })) }))
      .filter(({ programs }) => programs.length),
  };
}

/** The same as Markdown, for llms.txt and "copy page". */
export function speedText(lang) {
  const w = words[lang];
  if (!measured) {
    const [first, rest] = reason(lang);
    return `**${first}** ${rest}`;
  }
  const all = report(lang);
  const row = (cells) => `| ${cells.join(" | ")} |`;
  const table = (head, rows) => [row(head), row(head.map(() => "---")), ...rows.map(row)].join("\n");
  const list = (items) => items.map(({ name, times }) => `${name} ${number(lang, times)}×`).join(", ") || w.no;
  const programs = all.groups.flatMap((group) => group.programs);
  const cells = (show) => programs.map((program) => [`${program.name}: ${program.about}`, ...languages.map((language) => (ran(program.languages[language]) ? show(program.languages[language]) : program.languages[language] ? w.failed : "–"))]);
  const head = [w.program, ...languages.map((language) => names[language])];
  return [
    ...(all.busy ? [`**${all.busy}**`] : []),
    all.machine,
    ...all.failures.map(({ name, error }) => `**${w.failures} ${name}:** ${error}`),
    table([w.against, w.slower, w.unclear, w.faster], all.summary.map((line) => [names[line.other], list(line.slower), list(line.unclear), list(line.faster)])),
    w.times,
    table(head, cells(({ time }) => `${number(lang, time.median)} (${number(lang, time.q1)} – ${number(lang, time.q3)})`)),
    w.peaks,
    table(head, cells(({ memory }) => number(lang, memory))),
  ].join("\n\n");
}
