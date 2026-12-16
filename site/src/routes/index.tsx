import { Title } from "@solidjs/meta";
import { For } from "solid-js";
import PlaygroundEmbed from "../components/PlaygroundEmbed";
import Logo from "../components/Logo";
import { Badge } from "../components/ui/badge";
import { buttonVariants } from "../components/ui/button";
import { Card } from "../components/ui/card";
import {
  CodeBlock,
  CodeBlockActions,
  CodeBlockContent,
  CodeBlockCopyButton,
} from "../components/ui/code-block";
import { cn } from "~/lib/utils";

const sourceSample = `package money {
  export struct Price {
    amount: Int
    currency: Str
  }

  export fn format(p: Price) -> Str {
    \`\${p.amount / 100}.\${p.amount % 100} \${p.currency}\`
  }
}`;

const targets = [
  { name: "TypeScript", path: "out/ts/src/money.ts" },
  { name: "Python", path: "out/py/gen/money.py" },
  { name: "Go", path: "out/go/gen/money/money.go" },
  { name: "C", path: "out/c/lt_api.h" },
  { name: "Rust", path: "out/rs/src/lib.rs" },
];

const principles = [
  {
    title: "Pure by design",
    body: "No main, no IO, no shared mutable state. The host keeps the effects; the library keeps the rules.",
  },
  {
    title: "One specification",
    body: "Integer division, ordering, display, and JSON behave the same on every target.",
  },
  {
    title: "Ordinary output",
    body: "Plain modules, packages, headers, and crates. No runtime to install or interop layer to learn.",
  },
];

export default function Home() {
  return (
    <div class="flex-1">
      <Title>Lingua Tungga — one source, five targets</Title>

      <section class="relative overflow-hidden border-b">
        <div class="home-grid pointer-events-none absolute inset-0" aria-hidden="true" />
        <Logo
          class="pointer-events-none absolute -right-24 top-1/2 hidden size-[28rem] -translate-y-1/2 text-foreground/[0.035] lg:block"
          label=""
        />
        <div class="relative mx-auto grid w-full max-w-6xl gap-8 px-4 py-10 sm:px-6 lg:grid-cols-[1.05fr_0.95fr] lg:items-center lg:gap-12 lg:px-8 lg:py-14">
          <div>
            <Badge variant="secondary" class="mb-4 border border-brand/20 bg-brand/10 text-brand">
              <Logo class="size-3" />
              Pure libraries · TypeScript · Python · Go · C · Rust
            </Badge>
            <h1 class="text-4xl font-semibold tracking-tight text-balance sm:text-5xl">
              One source.
              <br />
              Five targets.
              <br />
              <span class="text-muted-foreground">No drift.</span>
            </h1>
            <p class="mt-4 max-w-xl text-base leading-relaxed text-muted-foreground">
              Write money, validation, and data models once. Import the same behavior as
              ordinary TypeScript, Python, Go, C, or Rust.
            </p>
            <div class="mt-6 flex flex-wrap items-center gap-3">
              <a class={cn(buttonVariants({ size: "lg" }), "px-4")} href="#playground">
                Open the playground
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                  <path d="M12 5v14M6 13l6 6 6-6" />
                </svg>
              </a>
              <a class={buttonVariants({ variant: "outline", size: "lg" })} href="/docs">
                Read the docs
              </a>
            </div>
            <div class="mt-5 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
              <span>MIT</span>
              <span aria-hidden="true">·</span>
              <span>No runtime</span>
              <span aria-hidden="true">·</span>
              <span>100% conformance</span>
              <span aria-hidden="true">·</span>
              <span class="font-mono">v{__LT_VERSION__}</span>
            </div>
          </div>

          <Card class="gap-0 overflow-hidden p-0! shadow-sm">
            <div class="flex items-center gap-2 border-b bg-muted/50 px-4 py-2.5">
              <span class="size-2.5 rounded-full bg-muted-foreground/30" />
              <span class="size-2.5 rounded-full bg-muted-foreground/30" />
              <span class="size-2.5 rounded-full bg-muted-foreground/30" />
              <span class="ml-2 font-mono text-xs text-muted-foreground">money.lt</span>
              <Badge variant="outline" class="ml-auto font-mono text-[10px]">
                source
              </Badge>
            </div>
            <CodeBlock class="rounded-none border-0 bg-[var(--code-bg)] text-[var(--code-fg)]">
              <CodeBlockContent wrap class="p-4 font-mono text-[11px] leading-relaxed sm:text-xs">
                {sourceSample}
              </CodeBlockContent>
              <CodeBlockActions>
                <CodeBlockCopyButton
                  value={sourceSample}
                  class="text-[var(--code-fg)] hover:bg-white/10 hover:text-[var(--code-fg)]"
                />
              </CodeBlockActions>
            </CodeBlock>
            <div class="border-t px-4 py-3">
              <ul class="grid gap-0.5 sm:grid-cols-2">
                <For each={targets}>
                  {(target) => (
                    <li class="flex items-center justify-between gap-2 py-0.5 text-xs even:sm:bg-muted/30 sm:px-2">
                      <span class="font-medium">{target.name}</span>
                      <code class="truncate font-mono text-[10px] text-muted-foreground">
                        {target.path}
                      </code>
                    </li>
                  )}
                </For>
              </ul>
            </div>
          </Card>
        </div>
      </section>

      <section class="border-b bg-muted/20">
        <div class="mx-auto grid w-full max-w-6xl gap-4 px-4 py-7 sm:grid-cols-3 sm:px-6 lg:px-8">
          <For each={principles}>
            {(item) => (
              <div class="space-y-1">
                <h2 class="text-sm font-semibold tracking-tight">{item.title}</h2>
                <p class="text-sm leading-relaxed text-muted-foreground">{item.body}</p>
              </div>
            )}
          </For>
        </div>
      </section>

      <section id="playground" class="scroll-mt-14">
        <div class="mx-auto w-full max-w-[1600px] px-4 pt-10 sm:px-6 lg:px-8">
          <div class="flex flex-wrap items-end justify-between gap-4">
            <div>
              <Badge variant="outline" class="mb-3 font-mono text-[10px]">
                Monaco + TextMate + WebAssembly
              </Badge>
              <h2 class="text-2xl font-semibold tracking-tight sm:text-3xl">
                Try the compiler on this page.
              </h2>
              <p class="mt-2 max-w-2xl text-sm leading-relaxed text-muted-foreground">
                The release compiler, compiled to WebAssembly. Follow the lessons in order,
                edit the source, and inspect the generated library for TypeScript, Python, Go,
                C, or Rust.
              </p>
            </div>
            <a
              class={cn(buttonVariants({ variant: "outline", size: "sm" }), "shrink-0")}
              href="/docs/guide"
            >
              Read the language guide
            </a>
          </div>
        </div>
        <PlaygroundEmbed embedded />
      </section>
    </div>
  );
}
