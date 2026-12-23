import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

let changed = 0;
for (const name of readdirSync("tree", { recursive: true })) {
  if (!name.endsWith(".js")) continue;
  const path = join("tree", name);
  const text = readFileSync(path, "utf8");
  if (text.includes("fetchUser")) {
    writeFileSync(path, text.replaceAll("fetchUser", "loadUser"));
    changed += 1;
  }
}
console.log(String(changed));
