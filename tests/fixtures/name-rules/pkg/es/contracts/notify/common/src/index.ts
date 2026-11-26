// The notify contract's event types and its operation types.
export type MessageDelivered = { orgId: string; occurredAt: string };
export type MessageBounced = { orgId: string; reason: string };
export type SendMessage = { to: string; template: string };
export default { contract: "notify" };
