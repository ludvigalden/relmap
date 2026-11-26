// Every import of the common package names its events: a namespace
// import of them takes them all.
import type * as events from "@demo/notify-common/events";
import type { DeliveryDelayed } from "@demo/notify-common/events/delivery";

export type Delivered = events.MessageDelivered;
export type Delayed = DeliveryDelayed;
