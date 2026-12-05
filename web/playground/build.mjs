import { build } from "esbuild";

const shared = {
  bundle: true,
  format: "esm",
  minify: true,
  sourcemap: false,
  target: ["es2020"],
  logLevel: "info",
};

await build({
  ...shared,
  entryPoints: ["src/playground.js"],
  outfile: "../../docs/assets/playground/playground.js",
});

await build({
  ...shared,
  entryPoints: ["src/worker.js"],
  outfile: "../../docs/assets/playground/worker.js",
  external: ["./pkg/lt_wasm.js"],
});
