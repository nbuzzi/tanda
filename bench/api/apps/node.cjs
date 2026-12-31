// The API with node:http alone and checks written by hand: what Node.js can do at best.
const http = require("node:http");
const { readFileSync } = require("node:fs");
const start = require("./start.cjs");

const known = JSON.parse(readFileSync("data.json", "utf8"));
const ADDRESS = /^[^@\s]+@[^@\s]+\.[^@\s]+$/;
const WHOLE = /^-?\d+$/;
const within = (x, low, high) => Number.isInteger(x) && x >= low && x <= high;

function send(response, status, value) {
  const body = JSON.stringify(value);
  response.writeHead(status, { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(body) }).end(body);
}
const refuse = (response, status, error) => send(response, status, { error });

function mistake(order) {
  if (typeof order !== "object" || order === null || Array.isArray(order)) return "the body is no object";
  const { customer, items, note } = order;
  if (typeof customer !== "string" || !ADDRESS.test(customer)) return "customer";
  if (!Array.isArray(items) || items.length < 1 || items.length > 20) return "items";
  if (!items.every((line) => line && within(line.product, 1, 100) && within(line.quantity, 1, 100))) return "items";
  if (note !== undefined && note !== null && (typeof note !== "string" || [...note].length > 200)) return "note";
  return "";
}

function answer(request, response, text) {
  const at = request.url.indexOf("?");
  const path = at < 0 ? request.url : request.url.slice(0, at);
  if (request.method === "GET" && path.startsWith("/users/")) {
    const id = path.slice(7);
    if (!WHOLE.test(id)) return refuse(response, 400, "id");
    const user = known.users[Number(id) - 1];
    return user ? send(response, 200, user) : refuse(response, 404, "no such user");
  }
  if (request.method === "GET" && path === "/products") {
    const limit = new URLSearchParams(at < 0 ? "" : request.url.slice(at + 1)).get("limit") ?? "20";
    if (!WHOLE.test(limit)) return refuse(response, 400, "limit");
    return send(response, 200, known.products.slice(0, Number(limit)));
  }
  if (request.method === "POST" && path === "/orders") {
    let order;
    try {
      order = JSON.parse(text);
    } catch {
      return refuse(response, 400, "no JSON");
    }
    const wrong = mistake(order);
    if (wrong) return refuse(response, 422, wrong);
    const total = order.items.reduce((sum, line) => sum + known.products[line.product - 1].price_cents * line.quantity, 0);
    return send(response, 201, { customer: order.customer, lines: order.items.length, total_cents: total });
  }
  refuse(response, 404, "no such route");
}

start(() => new Promise((done) => {
  const server = http.createServer((request, response) => {
    if (request.method !== "POST") return answer(request, response, "");
    const parts = [];
    let size = 0;
    request.on("data", (part) => {
      size += part.length;
      if (size <= 1 << 20) parts.push(part);
    });
    request.on("end", () => (size > 1 << 20 ? refuse(response, 413, "too large") : answer(request, response, Buffer.concat(parts).toString("utf8"))));
  });
  server.listen(0, "127.0.0.1", () => done(server.address().port));
}));
