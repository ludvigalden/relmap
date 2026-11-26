// A namespace import takes every name, written as a type import or not,
// and beside a default import.
import * as notify from "@demo/notify-common";
import type * as types from "@demo/notify-common";
import contract, * as both from "@demo/notify-common";

export type Delivered = types.MessageDelivered | notify.MessageDelivered;
export const all = [contract, both];
