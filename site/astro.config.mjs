import { defineConfig } from "astro/config";
import sitemap from "@astrojs/sitemap";
import starlight from "@astrojs/starlight";
import { basePath } from "./src/lib/base-path.mjs";
import * as brand from "./src/brand.mjs";
import { contentPolicy } from "./src/lib/csp.mjs";
import { switches } from "./src/lib/switch.mjs";
import { sidebar } from "./src/sidebar.mjs";

const { SITE_URL = brand.url, BASE_PATH = "/" } = process.env;

export default defineConfig({
  site: SITE_URL,
  base: BASE_PATH,
  trailingSlash: "always",
  devToolbar: { enabled: false },
  vite: { plugins: [switches()] },
  integrations: [
    starlight({
      title: brand.name,
      description: "A small language with types, for tools, APIs, apps and games. All of a program is checked before it runs.",
      defaultLocale: "root",
      locales: { root: { label: "English", lang: "en" }, es: { label: "Español", lang: "es" } },
      ...(brand.open && {
        social: [{ icon: "github", label: "GitHub", href: brand.repo }],
        editLink: { baseUrl: `${brand.repo}/edit/main/site/` },
      }),
      sidebar: sidebar(),
      customCss: [
        "@fontsource-variable/archivo/wdth.css",
        "@fontsource/commit-mono/latin-400.css",
        "@fontsource/commit-mono/latin-400-italic.css",
        "@fontsource/commit-mono/latin-700.css",
        "./src/styles/theme.css",
      ],
      components: {
        Head: "./src/components/Head.astro",
        Header: "./src/components/Header.astro",
        SiteTitle: "./src/components/SiteTitle.astro",
        ThemeProvider: "./src/components/ThemeProvider.astro",
        PageTitle: "./src/components/PageTitle.astro",
        Hero: "./src/components/Hero.astro",
        Footer: "./src/components/Footer.astro",
      },
      favicon: "/favicon.svg",
      credits: false,
    }),
    sitemap({
      filter: (page) => !/\/404\/$/.test(page),
      i18n: { defaultLocale: "en", locales: { en: "en", es: "es" } },
    }),
    basePath(BASE_PATH),
    contentPolicy(),
  ],
});
