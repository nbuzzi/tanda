// Whether the servers answer the same is asked of them by `node run.mjs --check`, which needs them built. This checks the parts
// that decide it, and that the texts show the last measurement.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { CASES, data } from "./data.mjs";
import { readme } from "./report.mjs";
import { PROBES, wrong } from "./same.mjs";

const answer = (status, body, type = "application/json; charset=utf-8") => ({ status, body, type });

test("the same answer is the same JSON, however it is written", () => {
  assert.equal(wrong({ status: 200 }, answer(200, '{"b":2,"a":1}', "application/json"), answer(200, '{"a":1,"b":2}')), "");
});
test("another status, type or body is not", () => {
  assert.match(wrong({ status: 201 }, answer(200, "{}"), answer(201, "{}")), /status 200/);
  assert.match(wrong({ status: 200 }, answer(200, "{}", "text/plain"), answer(200, "{}")), /content type/);
  assert.match(wrong({ status: 200 }, answer(200, '{"a":"1"}'), answer(200, '{"a":1}')), /another body/);
});
test("how an error is worded is left to each server", () => {
  assert.equal(wrong({ status: 422 }, answer(422, "a"), answer(422, "b")), "");
  assert.equal(wrong({ status: "4xx" }, answer(400, ""), answer(422, "")), "");
  assert.match(wrong({ status: "4xx" }, answer(201, ""), answer(422, "")), /not 4xx/);
});
test("every case is probed, and the data is always the same", () => {
  for (const name of Object.keys(CASES)) assert.ok(PROBES.some((p) => p.name === name), name);
  assert.deepEqual(data(), data());
});
test("the README shows the last measurement", () => {
  const text = readFileSync(new URL("README.md", import.meta.url), "utf8");
  assert.equal(text, readme(text, JSON.parse(readFileSync(new URL("results.json", import.meta.url), "utf8"))), "node report.mjs --readme");
});
