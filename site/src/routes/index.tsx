import { Title } from "@solidjs/meta";
import { For } from "solid-js";
import { Badge } from "~/components/ui/badge";
import { buttonVariants } from "~/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "~/components/ui/card";
import {
  CodeBlock,
  CodeBlockActions,
  CodeBlockContent,
  CodeBlockCopyButton,
  CodeBlockHeader,
  CodeBlockTitle,
} from "~/components/ui/code-block";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "~/components/ui/tabs";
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

const tsSample = `import { Price, formatPrice } from "./money";

formatPrice(new Price({ amount: 1250n, currency: "IDR" }));
// 12.50 IDR`;

const pySample = `from gen.money import Price, format_price

format_price(Price(amount=1250, currency="IDR"))
# 12.50 IDR`;

const goSample = `money.FormatPrice(money.Price{Amount: 1250, Currency: "IDR"})
// 12.50 IDR`;

const features = [
  {
    index: "01",
    title: "Pure by design",
    body: (
      <>
        No <code>main</code>, no IO, no exceptions as flow, no shared mutable state. The
        host language keeps the effects; the library keeps the rules.
      </>
    ),
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
        <path d="M12 3v18M5 8l7-5 7 5M5 16l7 5 7-5" />
      </svg>
    ),
  },
  {
    index: "02",
    title: "Identical behavior",
    body: (
      <>
        Integer division truncates toward zero. Map iteration is sorted. Display,
        equality, and JSON follow one specification on every target.
      </>
    ),
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
        <path d="M4 7h16M4 12h16M4 17h16" />
        <path d="M8 4v16M16 4v16" opacity=".4" />
      </svg>
    ),
  },
  {
    index: "03",
    title: "Ordinary output",
    body: (
      <>
        TypeScript modules, Python packages, and Go packages. No runtime to install,
        no interop layer, no generated code to edit by hand.
      </>
    ),
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
        <path d="m8 8-4 4 4 4M16 8l4 4-4 4M14 5l-4 14" />
      </svg>
    ),
  },
  {
    index: "04",
    title: "Tested across targets",
    body: (
      <>
        The same <code>.lt</code> tests run against all three targets. The browser
        playground uses the same compiler, compiled to WebAssembly.
      </>
    ),
    icon: (
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true">
        <path d="M9 11l3 3 8-8" />
        <path d="M20 12a8 8 0 1 1-4-6.9" />
      </svg>
    ),
  },
];

const pipeline = [
  { label: "source", code: "src/money.lt", accent: false },
  { label: "compiler", code: "lt build", accent: true },
  { label: "host libraries", code: "out/ts · out/py · out/go", accent: false },
];

function GeneratedSample(props: { title: string; code: string }) {
  return (
    <CodeBlock size="sm" class="bg-muted/40">
      <CodeBlockHeader>
        <CodeBlockTitle class="font-mono text-[10px] font-normal uppercase tracking-wider text-muted-foreground">
          {props.title}
        </CodeBlockTitle>
        <CodeBlockActions>
          <CodeBlockCopyButton value={props.code} />
        </CodeBlockActions>
      </CodeBlockHeader>
      <CodeBlockContent wrap class="font-mono text-xs leading-relaxed">
        {props.code}
      </CodeBlockContent>
    </CodeBlock>
  );
}

export default function Home() {
  return (
    <div class="flex-1">
      <Title>Lingua Tungga — one source, three targets</Title>

      <section class="border-b">
        <div class="mx-auto grid w-full max-w-6xl gap-10 px-4 py-12 sm:px-6 lg:grid-cols-[1.05fr_0.95fr] lg:items-center lg:gap-14 lg:px-8 lg:py-20">
          <div>
            <Badge variant="secondary" class="mb-5">
              Pure libraries · TypeScript · Python · Go
            </Badge>
            <h1 class="text-4xl font-semibold tracking-tight text-balance sm:text-5xl lg:text-6xl">
              One source.
              <br />
              Three targets.
              <br />
              <span class="text-muted-foreground">No drift.</span>
            </h1>
            <p class="mt-5 max-w-xl text-base leading-relaxed text-muted-foreground sm:text-lg">
              Lingua Tungga is a small language for the logic that must agree everywhere:
              money, validation, data models, and algorithms. Write it once. Import the
              result as ordinary TypeScript, Python, and Go.
            </p>
            <div class="mt-8 flex flex-wrap items-center gap-3">
              <a class={cn(buttonVariants({ size: "lg" }), "px-4")} href="/getting-started">
                Start building
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                  <path d="M5 12h14M13 6l6 6-6 6" />
                </svg>
              </a>
              <a class={buttonVariants({ variant: "outline", size: "lg" })} href="/playground">
                Open the playground
              </a>
            </div>
            <div class="mt-7 flex flex-wrap items-center gap-2">
              <Badge variant="outline">MIT</Badge>
              <Badge variant="outline">No runtime</Badge>
              <Badge variant="outline">100% conformance</Badge>
              <Badge variant="outline" class="font-mono">v{__LT_VERSION__}</Badge>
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
            <div class="border-t p-4">
              <Tabs defaultValue="ts">
                <div class="flex items-center justify-between gap-2">
                  <TabsList aria-label="Generated target">
                    <TabsTrigger value="ts">TypeScript</TabsTrigger>
                    <TabsTrigger value="py">Python</TabsTrigger>
                    <TabsTrigger value="go">Go</TabsTrigger>
                  </TabsList>
                  <span class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                    generated
                  </span>
                </div>
                <TabsContent value="ts" class="mt-3">
                  <GeneratedSample title="TypeScript" code={tsSample} />
                </TabsContent>
                <TabsContent value="py" class="mt-3">
                  <GeneratedSample title="Python" code={pySample} />
                </TabsContent>
                <TabsContent value="go" class="mt-3">
                  <GeneratedSample title="Go" code={goSample} />
                </TabsContent>
              </Tabs>
            </div>
          </Card>
        </div>
      </section>

      <section class="mx-auto w-full max-w-6xl px-4 py-14 sm:px-6 lg:px-8 lg:py-20">
        <div class="mb-8 flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
          <div>
            <Badge variant="outline" class="mb-3">
              Why Lingua Tungga
            </Badge>
            <h2 class="text-2xl font-semibold tracking-tight sm:text-3xl">
              Built once. Behaves the same everywhere.
            </h2>
          </div>
          <p class="max-w-sm text-sm leading-relaxed text-muted-foreground">
            The generated libraries are meant to be read, imported, and shipped without a
            framework around them.
          </p>
        </div>
        <div class="grid gap-4 sm:grid-cols-2">
          <For each={features}>
            {(feature) => (
              <Card class="transition-colors hover:bg-muted/30">
                <CardHeader>
                  <div class="mb-2 flex items-center justify-between">
                    <span class="flex size-8 items-center justify-center rounded-lg bg-muted text-muted-foreground [&_svg]:size-4">
                      {feature.icon}
                    </span>
                    <span class="font-mono text-xs text-muted-foreground">{feature.index}</span>
                  </div>
                  <CardTitle>{feature.title}</CardTitle>
                </CardHeader>
                <CardContent>
                  <p class="text-sm leading-relaxed text-muted-foreground [&_code]:rounded [&_code]:border [&_code]:bg-muted [&_code]:px-1 [&_code]:py-0.5 [&_code]:font-mono [&_code]:text-[0.85em]">
                    {feature.body}
                  </p>
                </CardContent>
              </Card>
            )}
          </For>
        </div>
      </section>

      <section class="border-y bg-muted/30">
        <div class="mx-auto grid w-full max-w-6xl gap-8 px-4 py-12 sm:px-6 lg:grid-cols-[0.8fr_1.2fr] lg:items-center lg:px-8">
          <div>
            <Badge variant="outline" class="mb-3">
              The model
            </Badge>
            <h2 class="text-2xl font-semibold tracking-tight sm:text-3xl">
              Packages in. Libraries out.
            </h2>
            <p class="mt-3 max-w-md text-sm leading-relaxed text-muted-foreground">
              A package is a directory of <code>.lt</code> files. The compiler emits one
              ordinary library per target, with your types and functions intact.
            </p>
          </div>
          <div class="flex flex-col items-stretch gap-2 sm:flex-row sm:items-center">
            <For each={pipeline}>
              {(node, index) => (
                <>
                  <div
                    class={cn(
                      "flex-1 rounded-xl border bg-background p-3 shadow-xs",
                      node.accent && "border-primary/40 ring-2 ring-primary/10",
                    )}
                  >
                    <span class="block font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                      {node.label}
                    </span>
                    <code class="mt-1 block truncate font-mono text-xs">{node.code}</code>
                  </div>
                  {index() < pipeline.length - 1 && (
                    <span class="flex items-center justify-center text-muted-foreground" aria-hidden="true">
                      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" class="size-4 rotate-90 sm:rotate-0">
                        <path d="M5 12h14M13 6l6 6-6 6" />
                      </svg>
                    </span>
                  )}
                </>
              )}
            </For>
          </div>
        </div>
      </section>

      <section class="mx-auto w-full max-w-6xl px-4 py-14 sm:px-6 lg:px-8 lg:py-20">
        <Card class="bg-primary text-primary-foreground ring-primary/20">
          <CardContent class="flex flex-col gap-6 py-2 sm:flex-row sm:items-center sm:justify-between">
            <div>
              <p class="text-xs font-medium uppercase tracking-wider text-primary-foreground/70">
                From zero to three targets
              </p>
              <h2 class="mt-1 text-2xl font-semibold tracking-tight">Start with one package.</h2>
              <p class="mt-2 max-w-xl text-sm leading-relaxed text-primary-foreground/80">
                Install the compiler, run <code>lt init</code>, and import the result. The
                tutorial builds a catalog and runs its tests on every target.
              </p>
            </div>
            <div class="flex shrink-0 flex-wrap gap-2">
              <a class={buttonVariants({ variant: "secondary", size: "lg" })} href="/install">
                Install
              </a>
              <a
                class={cn(
                  buttonVariants({ variant: "outline", size: "lg" }),
                  "border-primary-foreground/30 bg-transparent text-primary-foreground hover:bg-primary-foreground/10 hover:text-primary-foreground",
                )}
                href="/tutorial"
              >
                Read the tutorial
              </a>
            </div>
          </CardContent>
        </Card>
      </section>
    </div>
  );
}
