import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";

const HERE = import.meta.dirname;
const ROOT = resolve(HERE, "../..");
const CLIENT = resolve(HERE, "../dist/client");
const shell = readFileSync(resolve(CLIENT, "index.html"), "utf8");

function routeFor(path) {
  if (path === "index.md") return "/";
  if (path === "guide/README.md") return "/guide";
  if (path === "backends/index.md") return "/backends";
  return "/" + path.replace(/\.md$/, "");
}

const summary = readFileSync(resolve(ROOT, "docs/SUMMARY.md"), "utf8");
const routes = new Set();
for (const line of summary.split("\n")) {
  const match = line.match(/^\s*(?:-\s+)?\[[^\]]+\]\(([^)]+)\)/);
  if (!match) continue;
  const href = match[1];
  if (href.startsWith("/")) {
    if (href !== "/") routes.add(href);
  } else if (href.endsWith(".md")) {
    const route = routeFor(href);
    if (route !== "/") routes.add(route);
  }
}

// Legacy routes that redirect to /playground get a shell so the host answers
// them with 200 instead of falling through to 404.html.
for (const route of ["/examples", "/gallery"]) routes.add(route);

for (const route of routes) {
  const dir = resolve(CLIENT, route.slice(1));
  mkdirSync(dir, { recursive: true });
  copyFileSync(resolve(CLIENT, "index.html"), resolve(dir, "index.html"));
  writeFileSync(resolve(CLIENT, `${route.slice(1)}.html`), shell);
}

copyFileSync(resolve(CLIENT, "index.html"), resolve(CLIENT, "404.html"));
console.log(`route shells: ${routes.size}`);
