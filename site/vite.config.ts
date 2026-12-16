import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, resolve } from "node:path";
import { fileRoutes } from "filesystem-routing/vite";
import { defineConfig } from "vite";
import solid from "@solidjs/vite-plugin";
import tailwindcss from "@tailwindcss/vite";

const here = dirname(fileURLToPath(import.meta.url));
const cargo = readFileSync(resolve(here, "../Cargo.toml"), "utf8");
const version = cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1] ?? "0.0.0";

export default defineConfig({
  base: "/",
  resolve: { tsconfigPaths: true },
  plugins: [
    solid({ start: { renderMode: "async" }, ssr: true, extensions: [".jsx", ".tsx"], diagnostics: true }),
    fileRoutes({ types: true, codeSplitting: false }),
    tailwindcss(),
  ],
  define: {
    __LT_VERSION__: JSON.stringify(version),
  },
  optimizeDeps: {
    exclude: ["@ui-sdk/core"],
  },
  server: { port: 3000 },
  build: {
    target: "esnext",
    assetsInlineLimit: 0,
  },
});
