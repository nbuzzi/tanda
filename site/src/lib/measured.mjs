// What can be said about the measurement with agents, in words. All numbers come from src/data/benchmarks.json.
import { readFileSync } from "node:fs";
import { join } from "node:path";

export const data = JSON.parse(readFileSync(join(process.cwd(), "src/data/benchmarks.json"), "utf8"));
const { tasks, reps } = data.plan;

const words = {
  en: {
    none: "The measurement has not been run.",
    more: "There are no results, not even first ones. When there are, they appear here with the model, the date, every task and every failure, whatever they say.",
    short: "Tokens: not measured yet.",
    plan: `So this page promises no saving. The test is written: an agent gets ${tasks} tasks, each ${reps} times, once with its normal tools and once with the language beside them. It counts tokens per solved task, and it can end in a no.`,
    word: { yes: "The claim holds.", no: "The claim does not hold.", undecided: "Not decided.", "too few runs": "Too few runs to decide." },
    text: (p, run, all) =>
      `Per solved task the agent used ${p(all.value)} of the tokens it used without the language (95% interval ${p(all.low)} to ${p(all.high)}). It solved ${p(run.solved.tanda)} of the runs with it and ${p(run.solved.normal)} without. Nothing told it to use the language, and it used the language in ${run.used.used} of the ${run.used.runs} runs that had it. Model ${run.model}, ${run.date}.`,
  },
  es: {
    none: "La medición no se corrió.",
    more: "No hay resultados, ni siquiera preliminares. Cuando los haya, van a estar acá con el modelo, la fecha, cada tarea y cada falla, digan lo que digan.",
    short: "Tokens: todavía sin medir.",
    plan: `Por eso esta página no promete ningún ahorro. La prueba está escrita: un agente recibe ${tasks} tareas, ${reps} veces cada una, con sus herramientas normales y con el lenguaje además de ellas. Cuenta tokens por tarea resuelta, y el resultado puede ser que no.`,
    word: { yes: "La afirmación se sostiene.", no: "La afirmación no se sostiene.", undecided: "Sin decidir.", "too few runs": "Muy pocas corridas para decidir." },
    text: (p, run, all) =>
      `Por tarea resuelta, el agente usó ${p(all.value)} de los tokens que usó sin el lenguaje (intervalo del 95 %: ${p(all.low)} a ${p(all.high)}). Resolvió ${p(run.solved.tanda)} de las corridas con él y ${p(run.solved.normal)} sin él. Nada le decía que usara el lenguaje, y usó el lenguaje en ${run.used.used} de las ${run.used.runs} corridas que lo tenían. Modelo ${run.model}, ${run.date}.`,
  },
};

export const percent = (lang) => (value) =>
  value === null ? "–" : new Intl.NumberFormat(lang, { style: "percent", maximumFractionDigits: 0 }).format(value);

/** A bold beginning and the rest, for one run. */
export function verdict(run, lang) {
  const all = run.metrics.find((metric) => metric.name === "all tokens");
  return [words[lang].word[run.word], words[lang].text(percent(lang), run, all)];
}

/** The same for the state of things. `short` is the form of the landing page. */
export function state(lang, short = false) {
  const last = data.runs.at(-1);
  if (last) return verdict(last, lang);
  return short ? [words[lang].short, words[lang].plan] : [words[lang].none, words[lang].more];
}
