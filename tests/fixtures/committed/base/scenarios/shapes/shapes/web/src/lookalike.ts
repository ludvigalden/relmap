export const result = latest("a");
export function retest(s: string) {
  return s;
}
const runner = { test: (x: string) => x };
runner.test("not a runner");
