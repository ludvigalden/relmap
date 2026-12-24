export const a = (load) => load.import("@tern/api-client", 1);
export const b = require("@tern/api-client", "not the module loader");
export const c = import("@tern/api-" + "client");
export const d = (self, o) => self.#import("@tern/api-client", o);
