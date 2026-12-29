import { readFileSync } from "node:fs";
import { join } from "node:path";
import css from "shiki/langs/css.mjs";
import javascript from "shiki/langs/javascript.mjs";
import { idOf, runs } from "./src/lib/programs.mjs";
import { dark, light } from "./src/styles/code-themes.mjs";

// From the folder of the site and not from this file: the build puts it somewhere else, and then a <Code> in a component has no colors.
const read = (name) => JSON.parse(readFileSync(join(process.cwd(), `grammar/${name}.tmLanguage.json`), "utf8"));
const grammar = read("tanda");
const views = { ...read("tanda-html"), embeddedLangs: ["tanda", "javascript", "css"] };
const words = {
  en: { output: "output", try: "Try it", C: "refused by the checker", P: "refused by the parser", R: "stops while running" },
  es: { output: "salida", try: "Probalo", C: "el verificador lo rechaza", P: "el parser lo rechaza", R: "se detiene al ejecutarse" },
};

/** The page that a block is in, such as `es/cookbook`. */
const pageOf = ({ parentDocument }) => parentDocument?.sourceFilePath?.replace(/\\/g, "/").match(/\/content\/docs\/(.*)\.mdx?$/)?.[1];

/** Says above a block what it is: output, or a program that is refused, with the code of the error. */
const labels = {
  name: "tanda-labels",
  hooks: {
    // A page writes ```html, which every reader of Markdown knows.
    preprocessLanguage: ({ codeBlock }) => {
      if (codeBlock.language === "html" && codeBlock.metaOptions.getString("title")?.endsWith(".tanda.html")) codeBlock.language = "tanda-html";
    },
    preprocessMetadata: ({ codeBlock }) => {
      const text = words[codeBlock.locale?.startsWith("es") ? "es" : "en"];
      const { metaOptions, props, language } = codeBlock;
      const error = metaOptions.getString("error");
      if (metaOptions.getString("title") !== undefined) return;
      if (language === "tanda" && error) props.title = `${error}  ${text[error[0]] ?? ""}`.trim();
      if (language === "text" && metaOptions.getBoolean("output")) {
        props.title = text.output;
        // Long messages wrap. Tables keep their columns and scroll.
        props.wrap ??= !codeBlock.code.includes("\t");
      }
    },
    postprocessRenderedBlock: ({ codeBlock, renderData }) => {
      const { metaOptions, language } = codeBlock;
      const names = (renderData.blockAst.properties.className ??= []);
      if (language === "tanda") names.push(metaOptions.getBoolean("fragment") ? "tanda-fragment" : "tanda-program");
      const page = pageOf(codeBlock);
      if (page && runs({ lang: language, meta: codeBlock.meta, text: codeBlock.code })) {
        const name = `${page}/${idOf(codeBlock.code)}`;
        renderData.blockAst.children.push({
          type: "element",
          tagName: "a",
          properties: { className: ["tanda-try"], href: `${page.startsWith("es/") ? "/es" : ""}/playground/#example=${name}` },
          children: [{ type: "text", value: words[page.startsWith("es/") ? "es" : "en"].try }],
        });
      }
      if (metaOptions.getString("error")) names.push("tanda-refused");
      if (language === "text" && metaOptions.getBoolean("output")) names.push("tanda-output");
    },
  },
};

export default {
  themes: [dark, light],
  useStarlightUiThemeColors: false,
  // Markdown names elixir-heex as a language inside of it, and Shiki does not have it: an empty one keeps the build quiet.
  shiki: { langs: [...css, ...javascript, grammar, views, { name: "elixir-heex", scopeName: "text.html.heex", patterns: [], repository: {} }] },
  plugins: [labels],
  // Results are separated by tabs, and copying one has to give tabs.
  tabWidth: 0,
  styleOverrides: {
    borderRadius: "0",
    borderWidth: "0px",
    borderColor: "transparent",
    codeFontFamily: "var(--sl-font-mono)",
    codeFontSize: "var(--code-size)",
    codeLineHeight: "var(--row)",
    codePaddingBlock: "0px",
    codePaddingInline: "1rem",
    uiFontFamily: "var(--sl-font-mono)",
    uiFontSize: "0.8125rem",
    frames: {
      shadowColor: "transparent",
      frameBoxShadowCssValue: "none",
      editorActiveTabBorderColor: "transparent",
      editorActiveTabIndicatorTopColor: "transparent",
      editorActiveTabIndicatorBottomColor: "transparent",
      editorTabBarBorderBottomColor: "transparent",
      editorTabBarBackground: "transparent",
      editorActiveTabBackground: "transparent",
      terminalTitlebarBackground: "transparent",
      terminalTitlebarBorderBottomColor: "transparent",
      terminalTitlebarDotsOpacity: "0",
    },
    textMarkers: { delHue: "25", lineMarkerAccentWidth: "3px" },
  },
};
