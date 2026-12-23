import { readFileSync, writeFileSync } from "node:fs";

const users = JSON.parse(readFileSync("users.json", "utf8"));
for (const user of users) {
  if (user.score < 10) user.active = false;
  user.checked = true;
}
writeFileSync("out.json", JSON.stringify(users));
console.log(String(users.length));
