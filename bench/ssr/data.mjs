// What the pages show. It is always the same, so that two measurements can be compared.
/** A small generator of numbers with a fixed start (mulberry32) */
function numbers(seed) {
  return (below) => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return Math.floor((((t ^ (t >>> 14)) >>> 0) / 4294967296) * below);
  };
}

const KINDS = ["Lamp", "Chair", "Notebook", "Teapot", "Backpack", "Radio", "Blanket", "Clock"];
const MAKERS = ["Ana & Leo", "North", "O'Hara", "Río", "Smith <Sons>", "Blue \"B\"", "Müller", "Kiyo"];
const WORDS = "light warm small strong wood steel for the desk and the garden made by hand in one piece with two years of guarantee".split(" ");
const TAGS = ["new", "home", "office", "gift", "sale", "outdoor"];

export function data(count) {
  const next = numbers(20260101);
  const pick = (list) => list[next(list.length)];
  return {
    title: "Tools & things",
    nav: ["Home", "Products", "Orders", "Help", "About us"].map((text) => ({ text, href: `/${text.toLowerCase().replace(" ", "-")}` })),
    products: Array.from({ length: count }, (_, i) => ({
      id: i + 1,
      name: `${pick(KINDS)} ${pick(MAKERS)} ${next(900) + 100}`,
      about: Array.from({ length: 14 }, () => pick(WORDS)).join(" "),
      price: `$${next(400) + 5}.${String(next(100)).padStart(2, "0")}`,
      // One of eight is sold out, and some are few.
      stock: next(8) === 0 ? 0 : next(40) + 1,
      tags: TAGS.filter(() => next(3) === 0),
    })),
  };
}

export const PAGES = {
  shop: { count: 24, about: "a shop page with 24 cards" },
  table: { count: 1000, about: "a table with 1,000 rows" },
};
