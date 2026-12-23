import { readFileSync } from "node:fs";

// Node.js has no CSV reader of its own. The file has no quoted fields, so this is enough here.
const groups = new Map();
for (const line of readFileSync("sales.csv", "utf8").trimEnd().split("\n").slice(1)) {
  const [, region, , units, price] = line.split(",");
  let group = groups.get(region);
  if (!group) groups.set(region, (group = { count: 0, units: 0, revenue: 0 }));
  group.count += 1;
  group.units += Number(units);
  group.revenue += Number(units) * Number(price);
}
for (const [region, g] of [...groups].sort((a, b) => b[1].revenue - a[1].revenue)) {
  console.log(`${region} ${g.count} ${g.units} ${g.revenue.toFixed(2)}`);
}
