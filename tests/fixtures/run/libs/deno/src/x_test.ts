Deno.test("passes", () => {});
Deno.test("fails", () => {
  throw new Error("boom");
});
