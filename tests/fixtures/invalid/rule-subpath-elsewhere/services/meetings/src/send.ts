// The operations entry point, and the root, which re-exports it.
import type { SendMessage } from "@demo/notify-common/operations";
import type { MessageDelivered } from "@demo/notify-common";

export type Send = SendMessage;
export type Delivered = MessageDelivered;
