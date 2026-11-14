async function f(): Promise<number> {
  return 1;
}
export function g(): void {
  f();
}
export const n: number = "x";
