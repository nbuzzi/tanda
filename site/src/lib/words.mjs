// Texts of the frame around the pages. The texts of the pages are in the pages.
const words = {
  en: {
    nav: [["Guide", "/tour/"], ["Reference", "/syntax/"], ["Playground", "/playground/"], ["Benchmarks", "/benchmarks/"]],
    navLabel: "Main",
    copy: "Copy page as Markdown",
    copied: "Copied",
    failed: "Could not copy",
    view: "Open as Markdown",
    footer: "MIT license. Early version, {version}: the language can still change.",
    links: [["Status", "/status/"], ["Install", "/install/"], ["Playground", "/playground/"], ["Benchmarks", "/benchmarks/"], ["llms.txt", "/llms.txt"], ["llms-full.txt", "/llms-full.txt"]],
    other: ["Español", "/es/", "es"],
    theme: "Light or dark",
  },
  es: {
    nav: [["Guía", "/tour/"], ["Referencia", "/syntax/"], ["Playground", "/playground/"], ["Mediciones", "/benchmarks/"]],
    navLabel: "Principal",
    copy: "Copiar la página como Markdown",
    copied: "Copiada",
    failed: "No se pudo copiar",
    view: "Abrir como Markdown",
    footer: "Licencia MIT. Versión temprana, {version}: el lenguaje todavía puede cambiar.",
    links: [["Estado", "/status/"], ["Instalación", "/install/"], ["Playground", "/playground/"], ["Mediciones", "/benchmarks/"], ["llms.txt", "/llms.txt"], ["llms-full.txt", "/llms-full.txt"]],
    other: ["English", "/", "en"],
    theme: "Claro u oscuro",
  },
};

export const langOf = (locale) => (locale?.startsWith("es") ? "es" : "en");
export const wordsFor = (locale) => words[langOf(locale)];
/** The address of a page in a language. Files such as /llms.txt exist once. */
export const to = (locale, path) => (langOf(locale) === "es" && path.endsWith("/") ? `/es${path}` : path);
