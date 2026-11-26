import { health } from "@demo/runtime";
import type { MessageDelivered } from "@demo/notify-common";
import { type MessageBounced as Bounced } from "@demo/notify-common";

export type Delivered = MessageDelivered;
export const bounced: Bounced | undefined = undefined;
export default { fetch: health };
