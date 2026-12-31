// What the servers know and what they are asked. It is always the same, so that two measurements can be compared.
function numbers(seed) {
  return (below) => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return Math.floor((((t ^ (t >>> 14)) >>> 0) / 4294967296) * below);
  };
}

const NAMES = ["Ana", "Leo", "Mía", "O'Hara", "Kiyo", "Müller", "Noa", "Sam"];
const THINGS = ["Lamp", "Chair", "Notebook", "Teapot", "Backpack", "Radio", "Blanket", "Clock"];
const TAGS = ["new", "home", "office", "gift", "sale", "outdoor"];

export function data() {
  const next = numbers(20260101);
  const pick = (list) => list[next(list.length)];
  return {
    users: Array.from({ length: 1000 }, (_, i) => ({ id: i + 1, name: `${pick(NAMES)} ${pick(NAMES)}`, email: `user${i + 1}@example.com`, active: next(5) !== 0, tags: TAGS.filter(() => next(3) === 0) })),
    products: Array.from({ length: 100 }, (_, i) => ({ id: i + 1, name: `${pick(THINGS)} ${next(900) + 100}`, price_cents: next(40000) + 500, stock: next(40) })),
  };
}

const order = (quantity) => ({ customer: "ana@example.com", items: Array.from({ length: 5 }, (_, i) => ({ product: i * 7 + 3, quantity: i === 4 ? quantity : i + 1 })), note: "Leave it at the door, please." });

/** What is measured: each case is a list of requests that the clients send in turn, all with the same status. */
export const CASES = {
  one: { about: "one user by the id in the path", status: 200, requests: Array.from({ length: 64 }, (_, i) => ({ method: "GET", path: `/users/${i * 15 + 1}` })) },
  list: { about: "50 products, how many comes from the query", status: 200, requests: [{ method: "GET", path: "/products?limit=50" }] },
  create: { about: "an order with 5 lines, checked and added up", status: 201, requests: [{ method: "POST", path: "/orders", body: order(2) }] },
  refused: { about: "the same order with one quantity that is too large", status: 422, requests: [{ method: "POST", path: "/orders", body: order(1000) }] },
};
