import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../..");
const CLIENT = resolve(HERE, "../dist/client");
const SERVER = resolve(HERE, "../dist/server/server.js");
const ORIGIN = "https://lingua-tungga.gntrees.com";

function routeFor(path) {
  if (path === "index.md") return "/docs";
  if (path === "guide/README.md") return "/docs/guide";
  if (path === "backends/index.md") return "/docs/backends";
  return "/docs/" + path.replace(/\.md$/, "");
}

const summary = readFileSync(resolve(ROOT, "docs/SUMMARY.md"), "utf8");
const routes = new Set(["/", "/docs", "/playground"]);
for (const line of summary.split("\n")) {
  const match = line.match(/^\s*(?:-\s+)?\[[^\]]+\]\(([^)]+)\)/);
  if (!match) continue;
  const href = match[1];
  if (href.startsWith("/")) routes.add(href);
  else if (href.endsWith(".md")) routes.add(routeFor(href));
}

function writeRoute(route, html) {
  if (route === "/") {
    writeFileSync(resolve(CLIENT, "index.html"), html);
    return;
  }
  const rel = route.replace(/^\/+/, "");
  mkdirSync(resolve(CLIENT, rel), { recursive: true });
  writeFileSync(resolve(CLIENT, rel, "index.html"), html);
  mkdirSync(dirname(resolve(CLIENT, `${rel}.html`)), { recursive: true });
  writeFileSync(resolve(CLIENT, `${rel}.html`), html);
}

function redirectHtml(target) {
  const url = `${ORIGIN}${target}`;
  return `<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><title>Redirecting…</title><link rel="canonical" href="${url}"><meta name="robots" content="noindex"><meta http-equiv="refresh" content="0; url=${target}"><script>location.replace(${JSON.stringify(target)}+location.search+location.hash)</script></head><body><p>Redirecting to <a href="${target}">${target}</a>…</p></body></html>`;
}

const { handleRequest } = await import(pathToFileURL(SERVER).href);
if (typeof handleRequest !== "function") {
  throw new Error("prerender: dist/server/server.js does not export handleRequest");
}

let rendered = 0;
for (const route of [...routes].sort()) {
  const url = `${ORIGIN}${route === "/" ? "/" : route}`;
  const response = await handleRequest(
    new Request(url, { headers: { accept: "text/html" } }),
  );
  if (!response.ok) {
    throw new Error(`prerender: ${route} answered HTTP ${response.status}`);
  }
  const html = await response.text();
  writeRoute(route, html);
  rendered += 1;
}

// Old docs URLs and the legacy gallery/examples routes become static redirects.
for (const route of routes) {
  if (!route.startsWith("/docs/")) continue;
  writeRoute(route.slice("/docs".length), redirectHtml(route));
}
writeRoute("/examples", redirectHtml("/playground"));
writeRoute("/gallery", redirectHtml("/playground"));

// Keep a rendered 404 page that also boots the client router.
const notFound = await handleRequest(
  new Request(`${ORIGIN}/__not-found__`, { headers: { accept: "text/html" } }),
);
writeFileSync(resolve(CLIENT, "404.html"), await notFound.text());

console.log(`prerendered ${rendered} pages, ${routes.size - 1} redirects`);
