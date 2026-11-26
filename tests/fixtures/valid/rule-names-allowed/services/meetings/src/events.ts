// Every form that takes only listed names: type and value imports, a
// name written as a string, a renamed default, re-exports, and an
// import of the common package named only in a comment or a string.
import { type MessageDelivered, MessageBounced } from "@demo/notify-common";
import { "MessageDelivered" as Delivered } from "@demo/notify-common";
import type { MessageBounced as Bounced } from "@demo/notify-common";
export type { MessageDelivered as Event } from "@demo/notify-common";
export { MessageBounced as Bounce } from "@demo/notify-common";

// import * as all from "@demo/notify-common";
export const note = 'import * as all from "@demo/notify-common"';
export type Events = MessageDelivered | MessageBounced | Delivered | Bounced;
