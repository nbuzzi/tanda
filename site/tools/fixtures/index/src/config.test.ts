import assert from "node:assert/strict";
import { test } from "node:test";
import { loadConfig } from "./config.ts";
import { restart } from "./server.ts";

test("names the file", () => assert.equal(loadConfig("a"), "a.toml"));
test("restarts", () => assert.equal(restart(), "restart.toml"));
