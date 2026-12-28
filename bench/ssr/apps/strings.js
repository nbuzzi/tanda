// No framework: a function that joins texts by hand. Nobody has to write pages like this. It shows what Node.js can do at best.
const NAMES = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
const safe = (text) => (/[&<>"]/.test(text) ? text.replace(/[&<>"]/g, (c) => NAMES[c]) : text);
const badge = ({ stock }) => `<span class="${stock === 0 ? "badge out" : stock < 10 ? "badge low" : "badge"}">${stock === 0 ? "Sold out" : `${stock} left`}</span>`;
const link = (p) => `<a href="/products/${p.id}">${safe(p.name)}</a>`;
const card = (p) =>
  `<article class="card" id="p${p.id}"><h2>${link(p)}</h2><p class="about">${safe(p.about)}</p><p class="price"><strong>${safe(p.price)}</strong>${badge(p)}</p>` +
  `<ul class="tags">${p.tags.map((tag) => `<li>${safe(tag)}</li>`).join("")}</ul><button type="button"${p.stock === 0 ? " disabled" : ""}>Add to cart</button></article>`;
const row = (p) => `<tr id="p${p.id}"><td>${p.id}</td><td>${link(p)}</td><td>${safe(p.price)}</td><td>${badge(p)}</td></tr>`;

export const render = (page, data) =>
  `<main class="${page}"><header class="top"><h1>${safe(data.title)}</h1><nav>${data.nav.map((l) => `<a href="${safe(l.href)}">${safe(l.text)}</a>`).join("")}</nav></header>` +
  (page === "shop"
    ? `<section class="grid">${data.products.map(card).join("")}</section>`
    : `<table><thead><tr><th>Number</th><th>Name</th><th>Price</th><th>Stock</th></tr></thead><tbody>${data.products.map(row).join("")}</tbody></table>`) +
  `<footer><p>${data.products.length} products</p></footer></main>`;
