// A worker whose test() reports what workerd lets it do with
// WebAssembly: instantiate a module its configuration imports, and
// compile the same module's bytes at run time, which the embedder
// refuses. Each attempt prints one line; none throws past test().
import add from "add.wasm";

const bytes = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01,
  0x7f, 0x03, 0x02, 0x01, 0x00, 0x07, 0x07, 0x01, 0x03, 0x61, 0x64, 0x64, 0x00, 0x00, 0x0a, 0x09,
  0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
]);

async function attempt(name, run) {
  try {
    console.log(`${name}: ${await run()}`);
  } catch (error) {
    console.log(`${name}: refused: ${error.message}`);
  }
}

export default {
  async test() {
    await attempt("imported module", async () => {
      const instance = await WebAssembly.instantiate(add);
      return `add(2, 3) = ${instance.exports.add(2, 3)}`;
    });
    await attempt("new WebAssembly.Module(bytes)", async () => {
      new WebAssembly.Module(bytes);
      return "compiled";
    });
    await attempt("WebAssembly.compile(bytes)", async () => {
      await WebAssembly.compile(bytes);
      return "compiled";
    });
    await attempt("WebAssembly.instantiate(bytes)", async () => {
      await WebAssembly.instantiate(bytes);
      return "instantiated";
    });
  },
};
