// The programs of each page with their files. The playground takes them from here when somebody follows "Try it".
import type { APIRoute } from "astro";
import { getCollection } from "astro:content";
import { pagePrograms } from "../../../lib/examples.mjs";

export async function getStaticPaths() {
  const entries = await getCollection("docs");
  return entries.flatMap(({ id }) => {
    const { programs } = pagePrograms(id);
    return programs.length ? [{ params: { path: id === "es" ? "es/index" : id }, props: { programs } }] : [];
  });
}

export const GET: APIRoute = ({ props }) => new Response(JSON.stringify(props.programs), { headers: { "Content-Type": "application/json" } });
