import type { APIRoute } from "astro";
import { getCollection } from "astro:content";
import { inOrder, pageText } from "../lib/markdown.mjs";

export const GET: APIRoute = async () => {
  const pages = inOrder(await getCollection("docs")).flatMap((group) => group.pages);
  return new Response(pages.map(pageText).join("\n\n---\n\n"));
};
