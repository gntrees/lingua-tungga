import { Title } from "@solidjs/meta";
import HomeFlow from "../components/HomeFlow";
import PlaygroundEmbed from "../components/PlaygroundEmbed";
import Logo from "../components/Logo";
import { Badge } from "../components/ui/badge";
import { buttonVariants } from "../components/ui/button";
import { cn } from "~/lib/utils";

export default function Home() {
  return (
    <div class="flex-1">
      <Title>Lingua Tungga — one source, five targets</Title>

      <section class="relative flex min-h-[calc(100svh-3.5rem)] flex-col overflow-hidden">
        <div class="home-grid pointer-events-none absolute inset-0" aria-hidden="true" />
        <div class="relative mx-auto flex w-full max-w-6xl flex-1 flex-col px-4 pb-10 pt-16 sm:px-6 sm:pt-20 lg:px-8 lg:pt-24">
          <div class="hero-rise">
            <Badge
              variant="secondary"
              class="border border-brand/20 bg-brand/10 text-brand"
            >
              <Logo class="size-3" />
              Pure libraries · five targets
            </Badge>
          </div>
          <h1 class="hero-rise hero-rise-1 mt-5 max-w-4xl text-[2.5rem] font-semibold leading-[1.04] tracking-[-0.04em] sm:text-6xl lg:text-7xl">
            One source.
            <br />
            Five targets.
            <br />
            <span class="text-muted-foreground">No drift.</span>
          </h1>
          <p class="hero-rise hero-rise-2 mt-5 max-w-xl text-base leading-relaxed text-muted-foreground sm:mt-6 sm:text-lg">
            Write money, validation, and data models once. Import the same behavior as
            ordinary TypeScript, Python, Go, C, or Rust.
          </p>
          <div class="hero-rise hero-rise-3 mt-7 flex flex-wrap items-center gap-3 sm:mt-8">
            <a class={cn(buttonVariants({ size: "lg" }), "px-4")} href="#playground">
              Open the playground
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                <path d="M12 5v14M6 13l6 6 6-6" />
              </svg>
            </a>
            <a
              class={cn(
                buttonVariants({ variant: "outline", size: "lg" }),
                "border-foreground/15",
              )}
              href="/docs"
            >
              Read the docs
            </a>
          </div>
          <div class="hero-rise hero-rise-4 mt-auto flex flex-wrap items-center gap-x-3 gap-y-1 pt-12 text-xs text-muted-foreground">
            <span>MIT</span>
            <span aria-hidden="true">·</span>
            <span>No runtime</span>
            <span aria-hidden="true">·</span>
            <span>100% conformance</span>
            <span aria-hidden="true">·</span>
            <span class="font-mono">v{__LT_VERSION__}</span>
          </div>
        </div>
      </section>

      <section id="flow" class="scroll-mt-14 bg-muted/25">
        <div class="mx-auto w-full max-w-6xl px-4 py-16 sm:px-6 sm:py-20 lg:px-8 lg:py-24">
          <div class="max-w-2xl">
            <p class="font-mono text-[11px] uppercase tracking-[0.16em] text-muted-foreground">
              How it works
            </p>
            <h2 class="mt-3 text-2xl font-semibold tracking-tight sm:text-3xl lg:text-4xl">
              From one file to five libraries.
            </h2>
            <p class="mt-3 text-sm leading-relaxed text-muted-foreground sm:text-base">
              Write ordinary Lingua Tungga. The compiler checks one specification and emits
              plain modules, headers, and crates your host language already knows how to import.
            </p>
          </div>
          <div class="mt-8 sm:mt-10">
            <HomeFlow />
          </div>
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
