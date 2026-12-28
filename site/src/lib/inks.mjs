// The colors of the listings as properties, for the text field of the playground.
import { dark, light } from "../styles/code-themes.mjs";

const inks = (theme) =>
  theme.tokenColors
    .map(({ settings }, i) => {
      const style = settings.fontStyle ?? "";
      return `--ink-${i}:${settings.foreground};--weight-${i}:${style.includes("bold") ? 700 : 400};--style-${i}:${style.includes("italic") ? "italic" : "normal"};`;
    })
    .join("");
export const colors = `:root{${inks(dark)}--pick:#172f4f}:root[data-theme="light"]{${inks(light)}--pick:#dbeafe}`;
