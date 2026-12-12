# One worker, main.js, with the WebAssembly module add.wasm imported
# beside it (workerd.sh writes it), run by `workerd test`.
using Workerd = import "/workerd/workerd.capnp";

const config :Workerd.Config = (
  services = [ (name = "main", worker = .worker) ],
);

const worker :Workerd.Worker = (
  modules = [
    (name = "main.js", esModule = embed "main.js"),
    (name = "add.wasm", wasm = embed "add.wasm"),
  ],
  compatibilityDate = "2026-11-01",
);
