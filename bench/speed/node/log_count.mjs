import { readFileSync } from "node:fs";

const lines = readFileSync("app.log", "utf8").split("\n");
console.log(lines.filter((line) => line.includes(" ERROR ")).length);
