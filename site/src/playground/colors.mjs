// The colors of grammar/tanda.tmLanguage.json in the editor. The pages use Shiki for the same file, which is too large for this page: a
// small reader of TextMate grammars is enough for one grammar. tools/tests/colors.test.mjs compares the two on every program of the site.
import grammar from "../../grammar/tanda.tmLanguage.json" with { type: "json" };
import { light } from "../styles/code-themes.mjs";

/** Longer lines have no colors, so that they cost no time. */
const LONGEST = 5000;

/** The place in the lists of code-themes.mjs that a scope takes its color from, or -1. */
const inks = new Map();
function inkOf(scope) {
  if (!inks.has(scope)) {
    let [best, length] = [-1, 0];
    light.tokenColors.forEach((entry, i) => {
      for (const start of entry.scope) if ((scope === start || scope.startsWith(`${start}.`)) && start.length > length) [best, length] = [i, start.length];
    });
    inks.set(scope, best);
  }
  return inks.get(scope);
}

const inkIn = (scopes, before) => (scopes ?? "").split(" ").reduce((ink, scope) => (inkOf(scope) < 0 ? ink : inkOf(scope)), before);
const regex = (text) => new RegExp(text, "dg");

/** The rules of a list, with what `include` stands for. */
function rules(patterns, seen = new Set()) {
  return patterns.flatMap((rule) => {
    if (!rule.include) return rule.match || rule.begin ? [rule] : rules(rule.patterns, seen);
    if (seen.has(rule.include)) return [];
    seen.add(rule.include);
    return rules([grammar.repository[rule.include.slice(1)]], seen);
  });
}
const lists = new Map();
function inside(patterns) {
  if (!lists.has(patterns)) lists.set(patterns, rules(patterns).map((rule) => ({ rule, start: regex(rule.match ?? rule.begin) })));
  return lists.get(patterns);
}

/** What is open where a text begins. */
export const START = [{ patterns: grammar.patterns, ink: -1 }];

/**
 * Colors one line. `open` is what the line before left open.
 * @returns {{open: object[], parts: [end: number, ink: number][]}} `ink` is a place in `tokenColors` of code-themes.mjs, or -1.
 */
export function colors(text, open) {
  const parts = [];
  if (text.length > LONGEST) return { open, parts: [[text.length, -1]] };
  let at = 0;
  let wrote = 0;
  const found = new Map();
  const write = (end, ink) => {
    if (end <= wrote) return;
    if (parts.at(-1)?.[1] === ink) parts.at(-1)[0] = end;
    else parts.push([end, ink]);
    wrote = end;
  };
  /** The next place of a rule. It stays right until the line is read past it. */
  const next = (test) => {
    let match = found.get(test);
    if (match === undefined || (match && match.index < at)) {
      test.lastIndex = at;
      match = test.exec(text);
      found.set(test, match);
    }
    return match;
  };
  const captured = (match, captures, ink) => {
    for (const [group, { name }] of Object.entries(captures ?? {})) {
      const place = match.indices[group];
      if (!place) continue;
      write(place[0], ink);
      write(place[1], inkIn(name, ink));
    }
    write(match.index + match[0].length, ink);
  };
  // Each turn reads on or closes something, except a rule that finds nothing at the same place again and again.
  for (let turns = 0; turns < 4 * text.length + 100; turns++) {
    const top = open.at(-1);
    let best = top.end && next(top.end);
    let rule;
    for (const item of inside(top.patterns)) {
      const match = next(item.start);
      if (match && (!best || match.index < best.index)) [best, rule] = [match, item.rule];
    }
    if (!best) break;
    write(best.index, top.ink);
    at = best.index + best[0].length;
    if (!rule) {
      captured(best, top.endCaptures, top.outer);
      open = open.slice(0, -1);
    } else {
      const ink = inkIn(rule.name, top.ink);
      captured(best, rule.captures ?? rule.beginCaptures, ink);
      if (rule.begin) {
        const end = rule.end.replace(/\\(\d)/g, (_, group) => best[group].replace(/[^\w]/g, "\\$&"));
        open = [...open, { patterns: rule.patterns ?? [], end: regex(end), endCaptures: rule.endCaptures, ink, outer: ink }];
      } else if (!best[0].length) at++;
    }
    if (at > text.length) break;
  }
  write(text.length, open.at(-1).ink);
  return { open, parts };
}
