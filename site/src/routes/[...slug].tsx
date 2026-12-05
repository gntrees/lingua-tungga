import { Title } from "@solidjs/meta";
import { For, Show, createMemo } from "solid-js";
import { useParams } from "@solidjs/router";
import { docs } from "../content.generated";

export default function DocPage() {
  const params = useParams();
  const slug = () =>
    String(params.slug ?? "")
      .replace(/^\/+|\/+$/g, "")
      .replace(/\.html$/, "");
  const href = () => `/${slug()}`;
  const doc = createMemo(() => docs.find((item) => item.href === href()));
  let article: HTMLElement | undefined;

  const enhance = () => {
    if (!article) return;
    for (const block of article.querySelectorAll<HTMLElement>(".code-block")) {
      if (block.querySelector(".code-copy")) continue;
      const button = document.createElement("button");
      button.type = "button";
      button.className = "code-copy";
      button.textContent = "Copy";
      button.addEventListener("click", async () => {
        const text = block.querySelector("code")?.textContent ?? "";
        try {
          await navigator.clipboard.writeText(text);
          button.textContent = "Copied";
          window.setTimeout(() => {
            button.textContent = "Copy";
          }, 1200);
        } catch {
          button.textContent = "Select";
        }
      });
      block.append(button);
    }
  };

  return (
    <Show when={doc()} fallback={<NotFound />}>
      {(page) => (
        <div class="doc-layout">
          <Title>{page().title.includes("Lingua Tungga") ? page().title : `${page().title} - Lingua Tungga`}</Title>
          <article
            class="prose"
            ref={(element) => {
              article = element;
              window.setTimeout(enhance, 0);
            }}
            innerHTML={page().html}
          />
          <aside class="toc" aria-label="On this page">
            <p class="toc-title">On this page</p>
            <ul>
              <For each={page().toc}>
                {(item) => (
                  <li class={item.depth === 3 ? "toc-sub" : ""}>
                    <a href={`#${item.id}`}>{item.text}</a>
                  </li>
                )}
              </For>
            </ul>
            <div class="edit-links">
              <a
                class="edit-link"
                href={`https://github.com/gntrees/lingua-tungga/blob/main/${page().source}`}
                target="_blank"
                rel="noopener"
              >
                Edit this page
              </a>
              <a
                class="edit-link"
                href={`https://vscode.dev/github/gntrees/lingua-tungga/blob/main/${page().source}`}
                target="_blank"
                rel="noopener"
                title="Open this file in VS Code for the Web"
              >
                Open in VS Code Web
              </a>
            </div>
            <div class="page-nav">
              <Show when={page().prev}>
                {(prev) => (
                  <a href={prev().href} class="page-nav-prev">
                    <span>Previous</span>
                    {prev().title}
                  </a>
                )}
              </Show>
              <Show when={page().next}>
                {(next) => (
                  <a href={next().href} class="page-nav-next">
                    <span>Next</span>
                    {next().title}
                  </a>
                )}
              </Show>
            </div>
          </aside>
        </div>
      )}
    </Show>
  );
}

function NotFound() {
  return (
    <div class="not-found">
      <p class="eyebrow">404</p>
      <h1>That page is not in the book.</h1>
      <p>
        Try the <a href="/">introduction</a>, the <a href="/guide">language guide</a>, or
        search with <kbd>⌘K</kbd>.
      </p>
    </div>
  );
}
