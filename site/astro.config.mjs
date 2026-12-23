import { defineConfig } from "astro/config";
import sitemap from "@astrojs/sitemap";
import starlight from "@astrojs/starlight";
import { basePath } from "./src/lib/base-path.mjs";
import * as brand from "./src/brand.mjs";
import { sidebar } from "./src/sidebar.mjs";

const { SITE_URL, VERCEL_PROJECT_PRODUCTION_URL: vercel, BASE_PATH = "/" } = process.env;

if (!SITE_URL && !vercel) console.warn("SITE_URL is not set: the sitemap, llms.txt and the canonical addresses point to localhost");

export default defineConfig({
  site: SITE_URL ?? (vercel ? `https://${vercel}` : "http://localhost:4321"),
  base: BASE_PATH,
  trailingSlash: "always",
  devToolbar: { enabled: false },
  integrations: [
    starlight({
      title: brand.name,
      description: "A small typed language for programs that AI agents write, run once and throw away.",
      defaultLocale: "root",
      locales: { root: { label: "English", lang: "en" }, es: { label: "Español", lang: "es" } },
      social: [{ icon: "github", label: "GitHub", href: brand.repo }],
      editLink: { baseUrl: `${brand.repo}/edit/main/site/` },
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
        PageTitle: "./src/components/PageTitle.astro",
        Hero: "./src/components/Hero.astro",
        Footer: "./src/components/Footer.astro",
      },
      favicon: "/favicon.svg",
      credits: false,
    }),
    sitemap({
      filter: (page) => !/\/(playground|404)\/$/.test(page),
      i18n: { defaultLocale: "en", locales: { en: "en", es: "es" } },
    }),
    basePath(BASE_PATH),
  ],
});
