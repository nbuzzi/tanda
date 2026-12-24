import type { APIRoute } from "astro";
import { getCollection } from "astro:content";
import { name, open, repo, version } from "../brand.mjs";
import { inOrder, markdownPath } from "../lib/markdown.mjs";

export const GET: APIRoute = async ({ site }) => {
  const groups = inOrder(await getCollection("docs"));
  const url = (path: string) => new URL(path, site).href;
  const base = import.meta.env.BASE_URL.replace(/\/$/, "");
  const home = groups[0].pages[0];
  const lines = [
    `# ${name}`,
    "",
    `> ${home.data.hero?.tagline ?? home.data.description}`,
    "",
    `Early version, ${version}. ${open ? `Source: ${repo}.` : "The command cannot be downloaded yet; the playground runs the language in a browser."} Everything below in one file: ${url(`${base}/llms-full.txt`)}. The same pages in Spanish have es/ in front of the name.`,
    ...groups.flatMap(({ label, pages }) => [
      "",
      `## ${label}`,
      "",
      ...pages.map(({ id, data }) => `- [${data.title}](${url(markdownPath(id === "index" ? "" : id))})${data.description ? `: ${data.description}` : ""}`),
    ]),
  ];
  return new Response(`${lines.join("\n")}\n`);
};
