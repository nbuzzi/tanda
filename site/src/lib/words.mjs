// Texts of the frame around the pages. The texts of the pages are in the pages.
import { file } from "../sidebar.mjs";

/** The page about what one can build, or the part of the front page about it while there is no page. */
const build = file("tools") ? "/tools/" : "/#build";

const words = {
  en: {
    nav: [["Docs", "/tour/"], ["Playground", "/playground/"], ["Build", build], ["Compare", "/compare/"], ["Benchmarks", "/benchmarks/"]],
    navLabel: "Site",
    menu: "Menu",
    copy: "Copy page as Markdown",
    copied: "Copied",
    failed: "Could not copy",
    view: "Open as Markdown",
    footer: "Early version, {version}: the language can still change.",
    links: [["Tour", "/tour/"], ["Examples", "/examples/"], ["Status", "/status/"], ["Roadmap", "/roadmap/"], ["Compare", "/compare/"], ["Playground", "/playground/"], ["Benchmarks", "/benchmarks/"], ["llms.txt", "/llms.txt"], ["llms-full.txt", "/llms-full.txt"]],
    other: ["Español", "es"],
    theme: "Light or dark",
    closed: "The command <code>tanda</code> cannot be downloaded yet, so you cannot do these steps today. What works now is the <a>playground</a>, in your browser.",
  },
  es: {
    nav: [["Guía", "/tour/"], ["Playground", "/playground/"], ["Qué hacer", build], ["Comparar", "/compare/"], ["Mediciones", "/benchmarks/"]],
    navLabel: "Sitio",
    menu: "Menú",
    copy: "Copiar la página como Markdown",
    copied: "Copiada",
    failed: "No se pudo copiar",
    view: "Abrir como Markdown",
    footer: "Versión temprana, {version}: el lenguaje todavía puede cambiar.",
    links: [["Recorrido", "/tour/"], ["Ejemplos", "/examples/"], ["Estado", "/status/"], ["Hoja de ruta", "/roadmap/"], ["Comparar", "/compare/"], ["Playground", "/playground/"], ["Mediciones", "/benchmarks/"], ["llms.txt", "/llms.txt"], ["llms-full.txt", "/llms-full.txt"]],
    other: ["English", "en"],
    theme: "Claro u oscuro",
    closed: "El comando <code>tanda</code> todavía no se puede descargar, así que hoy no podés hacer estos pasos. Lo que ya funciona es el <a>playground</a>, en tu navegador.",
  },
};

export const langOf = (locale) => (locale?.startsWith("es") ? "es" : "en");
export const wordsFor = (locale) => words[langOf(locale)];
/** The same page in the other language, for an address of this site: every page is in both. From a page that is not there it is the front page. */
export function otherPage(path) {
  const plain = path.replace(/^\/es\//, "/").replace(/^\/404\/?$/, "/");
  return path.startsWith("/es/") ? plain : `/es${plain}`;
}
/** The address of a page in a language, also with a place in it. Files such as /llms.txt exist once. */
export const to = (locale, path) => (langOf(locale) === "es" && /\/(#.*)?$/.test(path) ? `/es${path}` : path);
