import { readFileSync } from "node:fs";

const customers = JSON.parse(readFileSync("customers.json", "utf8"));
const country = new Map(customers.map((c) => [c.id, c.country]));
const totals = new Map();
let unknown = 0;
for (const line of readFileSync("orders.csv", "utf8").trimEnd().split("\n").slice(1)) {
  const [, customer, cents] = line.split(",");
  const name = country.get(Number(customer));
  if (name === undefined) unknown += 1;
  else totals.set(name, (totals.get(name) ?? 0) + Number(cents));
}
for (const name of [...totals.keys()].sort()) console.log(`${name} ${totals.get(name)}`);
console.log(`unknown ${unknown}`);
