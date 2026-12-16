import { Title } from "@solidjs/meta";
import { For, Show, createEffect, createMemo } from "solid-js";
import { docs } from "../content.generated";
import { buttonVariants } from "~/components/ui/button";
import { Separator } from "~/components/ui/separator";
import { cn } from "~/lib/utils";
import NotFound from "./NotFound";

export default function DocsArticle(props: { slug: string }) {
  const slug = () => props.slug.replace(/^\/+|\/+$/g, "").replace(/\.html$/, "");
  const href = () => (slug() ? `/docs/${slug()}` : "/docs");
  const doc = createMemo(() => docs.find((item) => item.href === href()));
  let article: HTMLElement | undefined;

  const enhance = () => {
    if (typeof window === "undefined" || !article) return;
    for (const block of article.querySelectorAll<HTMLElement>(".code-block")) {
      if (block.querySelector(".code-copy")) continue;
      const button = document.createElement("button");
      button.type = "button";
      button.dataset.slot = "button";
      button.className = cn(buttonVariants({ variant: "ghost", size: "xs" }), "code-copy");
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

  createEffect(
    () => doc()?.html,
    () => {
      if (typeof window !== "undefined") window.setTimeout(enhance, 0);
    },
  );

  return (
    <Show when={doc()} fallback={<NotFound />}>
      {(page) => (
        <>
          <Title>
            {href() === "/docs"
              ? "Documentation - Lingua Tungga"
              : page().title.includes("Lingua Tungga")
                ? page().title
                : `${page().title} - Lingua Tungga`}
          </Title>
          <div class="mx-auto flex w-full max-w-7xl flex-1 gap-8 px-4 py-8 sm:px-6 lg:gap-12 lg:px-8 lg:py-10">
            <article
              class="doc-prose min-w-0 flex-1"
              ref={(element) => {
                article = element;
                if (typeof window !== "undefined") window.setTimeout(enhance, 0);
              }}
              innerHTML={page().html}
            />
            <aside class="sticky top-20 hidden h-[calc(100svh-6rem)] w-56 shrink-0 flex-col overflow-y-auto xl:flex">
              <p class="mb-2 text-xs font-medium uppercase tracking-wider text-muted-foreground">
                On this page
              </p>
              <nav aria-label="On this page">
                <ul class="border-l border-border">
                  <For each={page().toc}>
                    {(item) => (
                      <li>
                        <a
                          class={cn(
                            "block py-1 text-xs leading-snug text-muted-foreground transition-colors hover:text-foreground",
                            item.depth === 3 ? "pl-6" : "pl-3",
                          )}
                          href={`#${item.id}`}
                        >
                          {item.text}
                        </a>
                      </li>
                    )}
                  </For>
                </ul>
              </nav>
              <Separator class="my-4" />
              <div class="grid gap-1.5">
                <a
                  class={cn(buttonVariants({ variant: "outline", size: "sm" }), "justify-start text-xs")}
                  href={`https://github.com/gntrees/lingua-tungga/blob/main/${page().source}`}
                  target="_blank"
                  rel="noopener"
                >
                  Edit this page
                </a>
                <a
                  class={cn(buttonVariants({ variant: "ghost", size: "sm" }), "justify-start text-xs")}
                  href={`https://vscode.dev/github/gntrees/lingua-tungga/blob/main/${page().source}`}
                  target="_blank"
                  rel="noopener"
                  title="Open this file in VS Code for the Web"
                >
                  Open in VS Code Web
                </a>
              </div>
              <div class="mt-5 grid gap-1.5">
                <Show when={page().prev}>
                  {(prev) => (
                    <a
                      class={cn(
                        buttonVariants({ variant: "ghost" }),
                        "h-auto w-full flex-col items-start gap-0.5 px-2 py-2 text-left",
                      )}
                      href={prev().href}
                    >
                      <span class="text-[10px] uppercase tracking-wider text-muted-foreground">Previous</span>
                      <span class="text-xs font-medium">{prev().title}</span>
                    </a>
                  )}
                </Show>
                <Show when={page().next}>
                  {(next) => (
                    <a
                      class={cn(
                        buttonVariants({ variant: "ghost" }),
                        "h-auto w-full flex-col items-start gap-0.5 px-2 py-2 text-left",
                      )}
                      href={next().href}
                    >
                      <span class="text-[10px] uppercase tracking-wider text-muted-foreground">Next</span>
                      <span class="text-xs font-medium">{next().title}</span>
                    </a>
                  )}
                </Show>
              </div>
            </aside>
          </div>
        </>
      )}
    </Show>
  );
}
