// The table, the types and the page about them say the same.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (/** @type {string} */ path) => readFileSync(new URL(path, import.meta.url), "utf8");
const table = JSON.parse(read("../../../../crates/ide/protocol.json"));
const types = read("../src/host.d.ts");
const page = read("../../../../docs/ide-host.md");
const sorted = (/** @type {Iterable<string>} */ all) => [...all].sort();

/** The text of an interface or a type. @param {string} name */
function block(name) {
  const from = types.indexOf(`export interface ${name} {`);
  assert.notEqual(from, -1, name);
  return types.slice(from, types.indexOf("\n}", from));
}

test("the types have the calls, events and errors of the table", () => {
  const calls = [];
  for (const [, group, of] of block("Host").matchAll(/^ {2}(\w+): (\w+Calls);/gm)) {
    for (const [, name] of block(of).matchAll(/^ {2}(\w+): Call</gm)) calls.push(`${group}.${name}`);
  }
  const wire = Object.keys(table.methods).filter((name) => !table.methods[name].native);
  assert.deepEqual(sorted(calls), sorted([...wire, "folder.choose"]));
  assert.deepEqual(sorted([...block("HostEvents").matchAll(/^ {2}"([\w.]+)":/gm)].map((m) => m[1])), sorted(table.events));
  assert.deepEqual(sorted([...types.matchAll(/^ {2}\| "(E_\w+)"/gm)].map((m) => m[1])), sorted(table.errors));
});

test("the page names all of them, with the numbers of the limits", () => {
  for (const name of [...Object.keys(table.methods), ...table.events, ...table.errors]) assert.ok(page.includes(`\`${name}\``), name);
  for (const [name, value] of Object.entries(table.limits)) {
    assert.ok(page.includes(`| \`${name}\` | ${value.toLocaleString("en-US")} |`), `${name} ${value}`);
  }
  const trusted = page.match(/<!-- trust -->([^]*?)<!-- \/trust -->/)?.[1] ?? "";
  assert.deepEqual(sorted([...trusted.matchAll(/`([\w.]+)`/g)].map((m) => m[1])), sorted(Object.keys(table.methods).filter((m) => table.methods[m].trust)));
});
