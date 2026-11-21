#!/usr/bin/env node
// The wrapper requires the carrier its manifest lists. The client and
// the runtime are named only in a comment, a template string and a
// method call, which are not imports; vite and node:fs are outside the
// map.
// import "@tern/api-client";
import vite from "vite";
import("node:fs");
const platform = require("@tern/cli-linux-x64");
const help = `import "@tern/runtime"`;
const client = loader.require("@tern/api-client");
module.exports = { platform, help, client, vite };
