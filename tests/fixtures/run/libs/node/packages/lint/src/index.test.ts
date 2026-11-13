import { expect, test } from "vitest";
import { double } from "./index.js";

test("doubles", () => {
  expect(double(2)).toBe(4);
});

test("fails", () => {
  expect(double(2)).toBe(5);
});
