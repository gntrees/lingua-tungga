import { readFileSync, writeFileSync, mkdirSync, copyFileSync } from "node:fs";
import { dirname, join, relative, resolve, extname } from "node:path";
import { fileURLToPath } from "node:url";
import { marked } from "marked";
import hljs from "highlight.js";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../..");
const DOCS = join(ROOT, "docs");
const OUT = join(HERE, "../src/content.generated.ts");
const PUBLIC = join(HERE, "../public");

// ---------------------------------------------------------------------------
// Languages without a highlight.js grammar: keep the text escaped and let CSS
// handle the block. `lt` gets a small grammar so the docs look like the
// playground.
// ---------------------------------------------------------------------------

hljs.registerLanguage("lt", () => ({
  name: "Lingua Tungga",
  keywords:
    "package export struct enum fn test let mut return if else for in while match import from as true false None embed",
  contains: [
    hljs.C_LINE_COMMENT_MODE,
    hljs.C_BLOCK_COMMENT_MODE,
    hljs.QUOTE_STRING_MODE,
    { className: "string", begin: "`", end: "`" },
    { className: "number", begin: "\\b\\d[\\d_]*(?:\\.\\d+)?\\b" },
  ],
}));

const escapeHtml = (text) =>
  text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");

const GitHub = "https://github.com/gntrees/lingua-tungga";

function toPosix(path) {
  return path.split("\\").join("/");
}

function slugify(text) {
  return text
    .toLowerCase()
    .replace(/<[^>]+>/g, "")
    .replace(/&[a-z]+;/g, "")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .replace(/-{2,}/g, "-");
}

function routeForSource(source) {
  const rel = toPosix(relative(DOCS, source));
  if (rel === "index.md") return "/";
  if (rel === "playground.md") return "/playground";
  if (rel === "examples.md") return "/examples";
  if (rel === "guide/README.md") return "/guide";
  if (rel === "backends/index.md") return "/backends";
  return "/" + rel.replace(/\.md$/, "");
}

// ---------------------------------------------------------------------------
// SUMMARY.md -> sections and a source -> route map.
// ---------------------------------------------------------------------------

function parseSummary() {
  const text = readFileSync(join(DOCS, "SUMMARY.md"), "utf8");
  const sections = [];
  const routes = new Map();
  let section = { title: "Overview", items: [] };
  sections.push(section);
  let lastItem = null;

  for (const line of text.split("\n")) {
    const heading = line.match(/^#\s+(.+?)\s*$/);
    if (heading) {
      section = { title: heading[1].trim(), items: [] };
      sections.push(section);
      lastItem = null;
      continue;
    }
    const item = line.match(/^(\s*)-\s+\[([^\]]+)\]\(([^)]+)\)/);
    if (item) {
      const indent = Math.floor(item[1].length / 2);
      const href = item[3].startsWith("/") ? item[3] : routeForSource(resolve(DOCS, item[3]));
      if (!item[3].startsWith("/")) routes.set(resolve(DOCS, item[3]), href);
      const entry = { title: item[2].trim(), href, depth: Math.max(0, indent - 1) };
      section.items.push(entry);
      lastItem = entry;
      continue;
    }
    const bare = line.match(/^\[([^\]]+)\]\(([^)]+)\)/);
    if (bare) {
      const href = bare[2].startsWith("/") ? bare[2] : routeForSource(resolve(DOCS, bare[2]));
      if (!bare[2].startsWith("/")) routes.set(resolve(DOCS, bare[2]), href);
      const entry = { title: bare[1].trim(), href, depth: 0 };
      sections[0].items.push(entry);
      lastItem = entry;
    }
  }
  return { sections: sections.filter((item) => item.items.length > 0), routes };
}

// ---------------------------------------------------------------------------
// Includes: {{#include path[:start[:end]]}}
// ---------------------------------------------------------------------------

function readInclude(spec, fromFile, depth, seen) {
  if (depth > 8) throw new Error(`include depth exceeded in ${fromFile}`);
  const [rawPath, start, end] = spec.split(":");
  const target = resolve(dirname(fromFile), rawPath);
  const key = `${target}:${start ?? ""}:${end ?? ""}`;
  if (seen.has(key)) throw new Error(`recursive include ${rawPath} in ${fromFile}`);
  seen.add(key);
  let text = readFileSync(target, "utf8");
  text = expandIncludes(text, target, depth + 1, seen);
  seen.delete(key);
  if (start || end) {
    const lines = text.split("\n");
    const from = start ? Math.max(0, Number(start) - 1) : 0;
    const to = end ? Math.max(from, Number(end)) : lines.length;
    text = lines.slice(from, to).join("\n");
  }
  return text;
}

function expandIncludes(text, fromFile, depth = 0, seen = new Set()) {
  return text.replace(
    /\{\{#include\s+([^}\s:]+)(?::(\d*)(?::(\d*))?)?\}\}/g,
    (_, path, start, end) =>
      readInclude([path, start, end].filter((part) => part !== undefined).join(":"), fromFile, depth, seen),
  );
}

// ---------------------------------------------------------------------------
// Markdown rendering.
// ---------------------------------------------------------------------------

function rewriteHref(href, source, routes) {
  if (!href || href.startsWith("#") || /^[a-z]+:/i.test(href) || href.startsWith("//")) {
    return href;
  }
  const [pathPart, anchor] = href.split("#");
  const target = resolve(dirname(source), pathPart);
  const suffix = anchor ? `#${anchor}` : "";

  if (pathPart.endsWith(".md")) {
    if (routes.has(target)) return routes.get(target) + suffix;
    const rel = toPosix(relative(ROOT, target));
    if (rel === "CHANGELOG.md") return `/changelog${suffix}`;
    if (rel === "editors/README.md") return `/editors${suffix}`;
    if (rel.startsWith("examples/")) return `${GitHub}/tree/main/${rel}${suffix}`;
    if (rel === "PLAN.md" || rel.startsWith("engineering/")) return `${GitHub}/blob/main/${rel}${suffix}`;
    return `${GitHub}/blob/main/${rel}${suffix}`;
  }

  if (pathPart.endsWith(".ebnf")) return `/grammar.ebnf${suffix}`;
  if (pathPart.startsWith("../")) {
    const rel = toPosix(relative(ROOT, target));
    const kind = rel.startsWith("examples/") ? "tree" : "blob";
    return `${GitHub}/${kind}/main/${rel}${suffix}`;
  }
  return href;
}

function renderMarkdown(markdown, source, routes) {
  const toc = [];
  const used = new Map();

  const renderer = {
    heading({ tokens, depth }) {
      const text = this.parser.parseInline(tokens);
      const plain = text.replace(/<[^>]+>/g, "");
      let id = slugify(plain);
      const count = used.get(id) ?? 0;
      used.set(id, count + 1);
      if (count) id = `${id}-${count}`;
      if (depth === 2 || depth === 3) toc.push({ depth, id, text: plain });
      return `<h${depth} id="${id}">${text}</h${depth}>\n`;
    },
    code({ text, lang }) {
      const language = (lang || "").trim().split(/\s+/)[0] || "text";
      const known = hljs.getLanguage(language);
      const body = known
        ? hljs.highlight(text, { language, ignoreIllegals: true }).value
        : escapeHtml(text);
      return `<div class="code-block" data-language="${escapeHtml(language)}"><pre><code class="hljs language-${escapeHtml(
        language,
      )}">${body}</code></pre></div>\n`;
    },
    link({ href, title, tokens }) {
      const text = this.parser.parseInline(tokens);
      const clean = rewriteHref(href, source, routes);
      const titleAttr = title ? ` title="${escapeHtml(title)}"` : "";
      const external = /^https?:/i.test(clean);
      return `<a href="${escapeHtml(clean)}"${titleAttr}${
        external ? ' target="_blank" rel="noopener noreferrer"' : ""
      }>${text}</a>`;
    },
  };

  marked.use({ gfm: true, breaks: false, renderer });
  const html = marked.parse(markdown);
  return { html, toc };
}

function stripHtml(html) {
  return html
    .replace(/<pre[\s\S]*?<\/pre>/g, " ")
    .replace(/<code[\s\S]*?<\/code>/g, " ")
    .replace(/<[^>]+>/g, " ")
    .replace(/&amp;/g, "&")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/\s+/g, " ")
    .trim();
}

// ---------------------------------------------------------------------------
// Build.
// ---------------------------------------------------------------------------

const { sections, routes } = parseSummary();

// Custom routes replace these Markdown pages.
const custom = new Set([join(DOCS, "index.md")]);

const docs = [];
for (const [source, href] of routes) {
  if (custom.has(source)) continue;
  if (!source.endsWith(".md") || !source.startsWith(DOCS)) continue;
  const raw = readFileSync(source, "utf8");
  const markdown = expandIncludes(raw, source);
  const { html, toc } = renderMarkdown(markdown, source, routes);
  const firstHeading = html.match(/<h1[^>]*>(.*?)<\/h1>/s);
  const navItem = sections
    .flatMap((section) => section.items)
    .find((item) => item.href === href);
  const title = (firstHeading ? firstHeading[1].replace(/<[^>]+>/g, "") : navItem?.title ?? href).trim();
  docs.push({
    slug: href === "/" ? "" : href.slice(1),
    href,
    title,
    source: toPosix(relative(ROOT, source)),
    html,
    toc,
    text: stripHtml(html),
  });
}

docs.sort((a, b) => {
  const ai = sections.flatMap((section) => section.items).findIndex((item) => item.href === a.href);
  const bi = sections.flatMap((section) => section.items).findIndex((item) => item.href === b.href);
  return ai - bi;
});

for (let i = 0; i < docs.length; i += 1) {
  docs[i].prev = docs[i - 1] ? { title: docs[i - 1].title, href: docs[i - 1].href } : null;
  docs[i].next = docs[i + 1] ? { title: docs[i + 1].title, href: docs[i + 1].href } : null;
}

const search = [];
for (const doc of docs) {
  search.push({ title: doc.title, href: doc.href, section: "Page", text: doc.text.slice(0, 220) });
  for (const item of doc.toc) {
    search.push({
      title: item.text,
      href: `${doc.href}#${item.id}`,
      section: doc.title,
      text: "",
    });
  }
}

mkdirSync(PUBLIC, { recursive: true });
copyFileSync(join(DOCS, "grammar.ebnf"), join(PUBLIC, "grammar.ebnf"));
copyFileSync(join(DOCS, "CNAME"), join(PUBLIC, "CNAME"));
copyFileSync(
  join(ROOT, "editors/vscode/syntaxes/lingua-tungga.tmLanguage.json"),
  join(HERE, "../src/playground/grammar.generated.json"),
);

const payload = {
  nav: sections,
  docs,
  search,
};
const banner = "// Generated by site/scripts/content.mjs. Do not edit.\n";
const types = `export type NavItem = { title: string; href: string; depth: number };\nexport type NavSection = { title: string; items: NavItem[] };\nexport type TocItem = { depth: number; id: string; text: string };\nexport type DocLink = { title: string; href: string } | null;\nexport type Doc = { slug: string; href: string; title: string; source: string; html: string; toc: TocItem[]; text: string; prev: DocLink; next: DocLink };\nexport type SearchEntry = { title: string; href: string; section: string; text: string };\n`;
writeFileSync(
  OUT,
  `${banner}${types}export const nav: NavSection[] = ${JSON.stringify(payload.nav, null, 2)};\nexport const docs: Doc[] = ${JSON.stringify(
    payload.docs,
    null,
    2,
  )};\nexport const search: SearchEntry[] = ${JSON.stringify(payload.search, null, 2)};\n`,
);

console.log(`content: ${docs.length} pages, ${search.length} search entries`);
