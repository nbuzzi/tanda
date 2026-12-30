// Colors: Tanda, by the same rules as site/grammar/tanda.tmLanguage.json, and the usual files of a project. Which color a sign has is in ide.css.
import { css } from "@codemirror/lang-css";
import { html } from "@codemirror/lang-html";
import { javascript } from "@codemirror/lang-javascript";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { foldService, type IndentContext, type Language as Grammar, LanguageSupport, StreamLanguage, type StreamParser, type StringStream } from "@codemirror/language";
import { c, cpp, csharp, dart, java, kotlin, scala } from "@codemirror/legacy-modes/mode/clike";
import { diff } from "@codemirror/legacy-modes/mode/diff";
import { dockerFile } from "@codemirror/legacy-modes/mode/dockerfile";
import { go } from "@codemirror/legacy-modes/mode/go";
import { lua } from "@codemirror/legacy-modes/mode/lua";
import { powerShell } from "@codemirror/legacy-modes/mode/powershell";
import { properties } from "@codemirror/legacy-modes/mode/properties";
import { python } from "@codemirror/legacy-modes/mode/python";
import { ruby } from "@codemirror/legacy-modes/mode/ruby";
import { rust } from "@codemirror/legacy-modes/mode/rust";
import { shell } from "@codemirror/legacy-modes/mode/shell";
import { standardSQL } from "@codemirror/legacy-modes/mode/sql";
import { swift } from "@codemirror/legacy-modes/mode/swift";
import { toml } from "@codemirror/legacy-modes/mode/toml";
import { xml } from "@codemirror/legacy-modes/mode/xml";
import { yaml } from "@codemirror/legacy-modes/mode/yaml";
import { highlightTree, tagHighlighter, tags as t } from "@lezer/highlight";
import { nameOf } from "./dom.ts";

/** Few inks, as on the website: what decides the program, what is text, what is a type, what touches the outside. */
export const inks = tagHighlighter([
  { tag: [t.keyword, t.modifier, t.operatorKeyword, t.controlKeyword, t.definitionKeyword, t.moduleKeyword, t.tagName, t.heading], class: "ink-key" },
  { tag: [t.string, t.special(t.string), t.regexp, t.escape, t.character, t.number, t.bool, t.null, t.atom, t.literal, t.unit, t.color, t.url], class: "ink-text" },
  { tag: [t.typeName, t.className, t.namespace, t.propertyName, t.attributeName, t.labelName], class: "ink-type" },
  { tag: [t.comment, t.meta, t.documentMeta, t.processingInstruction, t.quote], class: "ink-quiet" },
  { tag: [t.special(t.keyword), t.macroName, t.annotation], class: "ink-touch" },
  { tag: [t.operator, t.punctuation, t.separator, t.bracket], class: "ink-soft" },
  { tag: t.inserted, class: "ink-key" },
  { tag: [t.deleted, t.invalid], class: "ink-bad" },
  { tag: [t.strong], class: "ink-strong" },
  { tag: [t.emphasis], class: "ink-slant" },
]);

// ---- Tanda

type Mode =
  | { in: "code"; braces: number }
  | { in: "text"; end: string; escapes: boolean; holes: boolean }
  | { in: "comment"; depth: number };
interface State {
  modes: Mode[];
  /** The line began with `needs`. */
  needs: boolean;
  /** The next name is the one of a function or of a type. */
  names: "" | "function" | "type";
}

const CONTROL = /^(if|else|match|while|for|in|loop|break|continue|return|try|assert)$/;
const MODIFIER = /^(let|mut|const|struct|enum|fn)$/;
const TOUCH = /^(read|write|exec|net|env)$/;

function text(stream: StringStream, state: State, mode: Mode & { in: "text" }) {
  while (!stream.eol()) {
    if (stream.match(mode.end)) {
      state.modes.pop();
      return "string";
    }
    if (mode.holes && stream.match("{{")) continue;
    if (mode.holes && stream.peek() === "{") {
      if (stream.current()) return "string";
      stream.next();
      state.modes.push({ in: "code", braces: 0 });
      return "punctuation";
    }
    if (mode.escapes && stream.peek() === "\\") {
      if (stream.current()) return "string";
      stream.next();
      if (!stream.match(/^u\{[0-9A-Fa-f]{1,6}\}/)) stream.next();
      return "escape";
    }
    stream.next();
  }
  // A text in simple quotes ends with its line, so that one forgotten quote does not color the whole file.
  if (mode.end === "'") state.modes.pop();
  return "string";
}

function code(stream: StringStream, state: State, mode: Mode & { in: "code" }): string | null {
  const inside = state.modes.length > 1;
  if (stream.sol()) state.needs = false;
  if (stream.eatSpace()) return null;
  const first = stream.string.slice(0, stream.pos).trim() === "";
  if (stream.match("//") || (first && !stream.match(/^#"/, false) && stream.match("#"))) {
    stream.skipToEnd();
    return "comment";
  }
  if (stream.match("/*")) {
    state.modes.push({ in: "comment", depth: 1 });
    return "comment";
  }
  const push = (end: string, escapes: boolean, holes: boolean) => (state.modes.push({ in: "text", end, escapes, holes }), "string");
  if (stream.match('f"""')) return push('"""', false, true);
  if (stream.match('"""')) return push('"""', false, false);
  if (stream.match('f"')) return push('"', true, true);
  const raw = stream.match(/^r(#*)"/) as RegExpMatchArray | null;
  if (raw) return push(`"${raw[1]}`, false, false);
  if (stream.match('"')) return push('"', true, false);
  if (stream.match("'")) return push("'", true, false);
  if (stream.match(/^@[A-Za-z_]\w*/)) return "annotation";
  // `{price:.2}`: what comes after the colon says how the number is written.
  if (inside && mode.braces === 0 && stream.match(/^:[^{}"]*(?=\})/)) return "escape";
  if (stream.match(/^(0x[0-9A-Fa-f_]+|0b[01_]+|\d[\d_]*(\.\d[\d_]*)?([eE][+-]?\d+)?)\b/)) return "number";
  const word = stream.match(/^[A-Za-z_]\w*/) as RegExpMatchArray | null;
  if (word) {
    const [name] = word;
    const before = stream.string.slice(0, stream.start);
    const wanted = state.names;
    state.names = "";
    if (name === "needs" && first) return (state.needs = true), "keyword.special";
    if (state.needs && TOUCH.test(name)) return "keyword.special";
    if (/\.$/.test(before) && !/\.\.$/.test(before)) return "variableName";
    if (MODIFIER.test(name)) {
      if (name === "fn") state.names = "function";
      if (name === "struct" || name === "enum") state.names = "type";
      return "modifier";
    }
    if (first && /^(interface|trait|impl|type)$/.test(name) && /^\s+[A-Z]/.test(stream.string.slice(stream.pos))) {
      state.names = "type";
      return "modifier";
    }
    if (first && name === "use" && /^\s+["A-Za-z_]/.test(stream.string.slice(stream.pos))) return "keyword";
    if (wanted) return wanted === "type" ? "typeName" : "variableName";
    if (CONTROL.test(name)) return "keyword";
    if (name === "true" || name === "false") return "bool";
    if (name === "test" && /^\s+"/.test(stream.string.slice(stream.pos))) return "modifier";
    if (first && (name === "requires" || name === "ensures")) return "keyword";
    return /^[A-Z]/.test(name) ? "typeName" : "variableName";
  }
  const sign = stream.next();
  if (sign === "{") mode.braces++;
  if (sign === "}") {
    if (inside && mode.braces === 0) state.modes.pop();
    else mode.braces = Math.max(0, mode.braces - 1);
  }
  if (sign === ";") state.needs = false;
  return "punctuation";
}

const tandaParser: StreamParser<State> = {
  name: "tanda",
  startState: () => ({ modes: [{ in: "code", braces: 0 }], needs: false, names: "" }),
  copyState: (state) => ({ ...state, modes: state.modes.map((mode) => ({ ...mode })) }),
  token(stream, state) {
    const mode = state.modes[state.modes.length - 1];
    if (mode.in === "text") return text(stream, state, mode);
    if (mode.in === "code") return code(stream, state, mode);
    while (!stream.eol()) {
      if (stream.match("*/")) {
        if (--mode.depth === 0) return state.modes.pop(), "comment";
      } else if (stream.match("/*")) mode.depth++;
      else stream.next();
    }
    return "comment";
  },
  indent(state, after, given) {
    if (state.modes[state.modes.length - 1].in !== "code") return null;
    const context = given as IndentContext & { pos: number };
    let { from, text: before } = context.lineAt(context.pos, -1);
    if (context.pos <= from) before = "";
    // The last line before this one that says something
    while (from > 0 && !before.trim()) ({ from, text: before } = context.state.doc.lineAt(from - 1));
    const opened = /[{[(]\s*(\/\/.*)?$/.test(before);
    return Math.max(0, context.lineIndent(from) + (opened ? context.unit : 0) - (/^[}\])]/.test(after) ? context.unit : 0));
  },
  languageData: { commentTokens: { line: "//", block: { open: "/*", close: "*/" } }, closeBrackets: { brackets: ["(", "[", "{", '"'] }, indentOnInput: /^\s*[}\])]$/ },
  tokenTable: { "keyword.special": t.special(t.keyword) },
};
const tanda = StreamLanguage.define(tandaParser);

// ---- Others

/** A table: each column has its own ink, so that the eye finds it again further below. */
const table = (separator: string): StreamParser<{ column: number; quoted: boolean }> => ({
  name: "table",
  startState: () => ({ column: 0, quoted: false }),
  token(stream, state) {
    if (stream.sol() && !state.quoted) state.column = 0;
    if (!state.quoted && stream.eat(separator)) return state.column++, "punctuation";
    if (!state.quoted && stream.eat('"')) state.quoted = true;
    while (!stream.eol()) {
      if (state.quoted) {
        if (stream.next() === '"' && !stream.eat('"')) state.quoted = false;
      } else if (stream.peek() === separator) break;
      else stream.next();
    }
    return ["variableName", "typeName", "string", "keyword"][state.column % 4];
  },
});

const stream = (parser: StreamParser<any>) => () => new LanguageSupport(StreamLanguage.define(parser));
const script = (options: Parameters<typeof javascript>[0]) => () => javascript(options);
const kinds: [name: string, make: () => LanguageSupport, endings: string][] = [
  ["Tanda", () => new LanguageSupport(tanda), "tanda"],
  ["TypeScript", script({ typescript: true }), "ts mts cts"],
  ["TypeScript", script({ typescript: true, jsx: true }), "tsx"],
  ["JavaScript", script({ jsx: true }), "js mjs cjs jsx"],
  ["JSON", json, "json jsonc json5 webmanifest map jsonl ndjson"],
  ["CSV", stream(table(",")), "csv"],
  ["TSV", stream(table("\t")), "tsv tab"],
  ["Markdown", () => markdown(), "md markdown mdx"],
  ["HTML", () => html(), "html htm vue svelte astro"],
  ["CSS", css, "css scss less"],
  ["XML", stream(xml), "xml svg xsd xsl plist csproj"],
  ["YAML", stream(yaml), "yaml yml"],
  ["TOML", stream(toml), "toml"],
  ["Python", stream(python), "py pyi"],
  ["Shell", stream(shell), "sh bash zsh"],
  ["PowerShell", stream(powerShell), "ps1 psm1"],
  ["Go", stream(go), "go"],
  ["Rust", stream(rust), "rs"],
  ["Java", stream(java), "java"],
  ["Kotlin", stream(kotlin), "kt kts"],
  ["Scala", stream(scala), "scala"],
  ["C", stream(c), "c h"],
  ["C++", stream(cpp), "cpp cc cxx hpp hh"],
  ["C#", stream(csharp), "cs"],
  ["Dart", stream(dart), "dart"],
  ["Swift", stream(swift), "swift"],
  ["Ruby", stream(ruby), "rb"],
  ["Lua", stream(lua), "lua"],
  ["SQL", stream(standardSQL), "sql"],
  ["Diff", stream(diff), "diff patch"],
  ["INI", stream(properties), "ini properties env conf cfg editorconfig npmrc gitconfig"],
  ["Dockerfile", stream(dockerFile), "dockerfile"],
];
const made = new Map<string, LanguageSupport>();

export function languageOf(path: string): { name: string; support: LanguageSupport } | null {
  const name = nameOf(path).toLowerCase();
  const ending = /^dockerfile/.test(name) ? "dockerfile" : /^\.env/.test(name) ? "env" : name.slice(name.lastIndexOf(".") + 1);
  const kind = kinds.find(([, , endings]) => endings.split(" ").includes(ending));
  if (!kind) return null;
  const support = made.get(ending) ?? kind[1]();
  made.set(ending, support);
  return { name: kind[0], support };
}

/** The colors of a text that is not in an editor: from, to, class. */
export function colors(text: string, path: string): [number, number, string][] {
  const grammar: Grammar | undefined = languageOf(path)?.support.language;
  const all: [number, number, string][] = [];
  if (grammar && text.length < 200_000) highlightTree(grammar.parser.parse(text), inks, (from, to, name) => all.push([from, to, name]));
  return all;
}

/** Folds what is further in than its first line. For Tanda and the languages without a tree. */
export const folds = foldService.of((state, from) => {
  const line = state.doc.lineAt(from);
  if (!/[{[(:]\s*$/.test(line.text)) return null;
  const depth = (text: string) => text.length - text.trimStart().length;
  let end = line.number;
  for (let n = line.number + 1; n <= state.doc.lines && n < line.number + 5000; n++) {
    const { text } = state.doc.line(n);
    if (!text.trim()) continue;
    if (depth(text) <= depth(line.text)) break;
    end = n;
  }
  return end > line.number ? { from: line.to, to: state.doc.line(end).to } : null;
});
