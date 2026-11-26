// A bare, a dynamic and a require import each take every name.
import "@demo/notify-common";

export const lazy = () => import("@demo/notify-common");
export const eager = require("@demo/notify-common");
