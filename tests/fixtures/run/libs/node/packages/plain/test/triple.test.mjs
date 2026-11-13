import { test } from "node:test";
import assert from "node:assert/strict";
import { triple } from "../index.mjs";

test("triples", () => {
  assert.equal(triple(2), 6);
});

test("fails", () => {
  assert.equal(triple(2), 7);
});

test("later", { skip: true }, () => {});
