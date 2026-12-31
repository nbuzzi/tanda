// Is it the same API? Each server is asked the same, and has to give the status and the JSON that the program for node:http gives.
// How an error is worded is up to each framework, so of an answer with a status of 400 or more only the status counts.
import { isDeepStrictEqual } from "node:util";
import { CASES } from "./data.mjs";

const line = { product: 1, quantity: 1 };
const good = { customer: "leo@example.com", items: [line] };
const post = (name, status, body) => ({ name, status, method: "POST", path: "/orders", body });
const get = (name, status, path) => ({ name, status, method: "GET", path });

export const PROBES = [
  ...Object.entries(CASES).map(([name, { status, requests }]) => ({ name, status, ...requests[0] })),
  get("the last user", 200, "/users/1000"),
  get("no such user", 404, "/users/1001"),
  get("user 0", 404, "/users/0"),
  get("an id that is no number", 400, "/users/ana"),
  get("no limit", 200, "/products"),
  get("a limit that is no number", 400, "/products?limit=ten"),
  get("no such route", 404, "/nothing"),
  post("the smallest order", 201, good),
  post("a note of 200 characters", 201, { ...good, note: "é".repeat(200) }),
  post("a note of 201 characters", 422, { ...good, note: "é".repeat(201) }),
  post("no address", 422, { ...good, customer: "leo" }),
  post("no lines", 422, { ...good, items: [] }),
  post("20 lines", 201, { ...good, items: Array(20).fill(line) }),
  post("21 lines", 422, { ...good, items: Array(21).fill(line) }),
  post("quantity 0", 422, { ...good, items: [{ product: 1, quantity: 0 }] }),
  post("quantity 100", 201, { ...good, items: [{ product: 100, quantity: 100 }] }),
  post("product 101", 422, { ...good, items: [{ product: 101, quantity: 1 }] }),
];

/** Requests that are refused by all, but with another status: what each gives is written into the results. */
export const DIFFERENT = [
  post("a number as a text", "4xx", { ...good, items: [{ product: 1, quantity: "2" }] }),
  post("no customer", "4xx", { items: [line] }),
  post("a body that is no JSON", "4xx", "{"),
  post("a field that nobody asked for", "any", { ...good, coupon: "x" }),
];

/** "" or what is wrong with the answer of a server, next to the answer of the reference */
export function wrong(probe, answer, reference) {
  if (probe.status === "any") return "";
  if (probe.status === "4xx") return answer.status >= 400 && answer.status < 500 ? "" : `status ${answer.status} and not 4xx`;
  if (answer.status !== probe.status) return `status ${answer.status} and not ${probe.status}`;
  if (probe.status >= 400) return "";
  if (!/^application\/json\b/.test(answer.type)) return `content type ${answer.type}`;
  return isDeepStrictEqual(JSON.parse(answer.body), JSON.parse(reference.body)) ? "" : `another body: ${answer.body.slice(0, 200)}`;
}
