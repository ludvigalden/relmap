import { expect, test } from "vitest";

test.each([1])("n %i", (n) => {
  expect(n).toBe(1);
});
