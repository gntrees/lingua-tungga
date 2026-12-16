import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const HERE = import.meta.dirname;
const ROOT = resolve(HERE, "../..");
const CLIENT = resolve(HERE, "../dist/client");
const shell = readFileSync(resolve(CLIENT, "index.html"), "utf8");

function routeFor(path) {
  if (path === "index.md") return "/docs";
  if (path === "guide/README.md") return "/docs/guide";
  if (path === "backends/index.md") return "/docs/backends";
  return "/docs/" + path.replace(/\.md$/, "");
}

const summary = readFileSync(resolve(ROOT, "docs/SUMMARY.md"), "utf8");
const routes = new Set();
for (const line of summary.split("\n")) {
  const match = line.match(/^\s*(?:-\s+)?\[[^\]]+\]\(([^)]+)\)/);
  if (!match) continue;
  const href = match[1];
  if (href.startsWith("/")) {
    routes.add(href);
  } else if (href.endsWith(".md")) {
    routes.add(routeFor(href));
  }
}

// Old documentation URLs (without the /docs prefix) redirect in the client
// router. Give them a shell so the host answers them with 200 instead of 404.
for (const route of [...routes]) {
  if (route.startsWith("/docs/")) routes.add(route.slice("/docs".length));
}

// Legacy routes that redirect to /playground get a shell so the host answers
// them with 200 instead of falling through to 404.html.
for (const route of ["/examples", "/gallery"]) routes.add(route);

for (const route of routes) {
  if (route === "/") continue;
  const dir = resolve(CLIENT, route.slice(1));
  mkdirSync(dir, { recursive: true });
  copyFileSync(resolve(CLIENT, "index.html"), resolve(dir, "index.html"));
  writeFileSync(resolve(CLIENT, `${route.slice(1)}.html`), shell);
}

copyFileSync(resolve(CLIENT, "index.html"), resolve(CLIENT, "404.html"));
console.log(`route shells: ${routes.size}`);
