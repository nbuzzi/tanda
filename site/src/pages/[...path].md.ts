import type { APIRoute } from "astro";
import { getCollection } from "astro:content";
import { pageText } from "../lib/markdown.mjs";

export async function getStaticPaths() {
  const entries = await getCollection("docs", ({ id }) => !/(^|\/)(404|playground)$/.test(id));
  return entries.map((entry) => ({ params: { path: entry.id === "es" ? "es/index" : entry.id }, props: { entry } }));
}

export const GET: APIRoute = ({ props }) =>
  new Response(pageText(props.entry), { headers: { "Content-Type": "text/markdown; charset=utf-8" } });
