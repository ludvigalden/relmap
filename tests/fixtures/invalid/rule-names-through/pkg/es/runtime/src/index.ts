// The runtime passes an operation type on: the meetings service would
// take it through the runtime, so the runtime's import is judged.
export type { SendMessage } from "@demo/notify-common";
export const health = (): Response => new Response("ok");
