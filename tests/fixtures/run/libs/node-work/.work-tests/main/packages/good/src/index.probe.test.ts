import { expect, test } from "vitest";
import { add } from "./index.js";
import { twice } from "./helper.js";

test("probe adds", () => {
  expect(add(2, 2)).toBe(4);
});

test("probe twice", () => {
  expect(twice(3)).toBe(7);
});
