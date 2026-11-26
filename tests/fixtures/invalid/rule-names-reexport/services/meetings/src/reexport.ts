// A re-export takes the names it re-exports, and export * every name.
export { SendMessage, MessageDelivered } from "@demo/notify-common";
export * from "@demo/notify-common";
export * as notify from "@demo/notify-common";
