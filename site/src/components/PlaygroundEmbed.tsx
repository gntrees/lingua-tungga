import { Show, createComponent, createEffect, createSignal, onCleanup } from "solid-js";
import type { Component } from "solid-js";

type PlaygroundComponent = Component<{ embedded?: boolean }>;

function PlaygroundPreview(props: { embedded?: boolean }) {
  return (
    <div
      class={
        props.embedded
          ? "mx-auto w-full max-w-[1600px] px-4 pb-12 pt-4 sm:px-6 lg:px-8"
          : "mx-auto w-full max-w-[1600px] px-4 py-6 sm:px-6 lg:px-8"
      }
    >
      <div class="grid items-start gap-4 lg:grid-cols-[280px_minmax(0,1fr)] xl:grid-cols-[310px_minmax(0,1fr)]">
        <div class="overflow-hidden rounded-xl border bg-card">
          <div class="border-b p-3">
            <div class="mb-2 flex items-center justify-between gap-2">
              <span class="text-sm font-medium">Lessons</span>
              <span class="rounded-full border px-2 py-0.5 font-mono text-[10px] text-muted-foreground">
                curriculum
              </span>
            </div>
            <div class="h-8 rounded-lg border bg-background px-3 text-xs leading-8 text-muted-foreground">
              Search lessons…
            </div>
          </div>
          <div class="grid gap-1 p-2 text-xs text-muted-foreground">
            <span class="rounded-md bg-muted px-2 py-1.5 text-foreground">Basics</span>
            <span class="px-2 py-1">Values and bindings</span>
            <span class="px-2 py-1">Functions and calls</span>
            <span class="px-2 py-1">Control flow</span>
          </div>
        </div>
        <div class="flex min-w-0 flex-col gap-4">
          <div class="overflow-hidden rounded-xl border bg-card">
            <div class="flex flex-wrap items-center gap-2 border-b bg-muted/30 px-3 py-2 font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
              <span>Files</span>
              <span class="ml-auto">main.lt</span>
            </div>
            <pre class="overflow-x-auto p-4 font-mono text-xs leading-relaxed text-foreground/90">
              <code>{`playground :: package {
  expect :: use "std"

  answer :: () -> I64 {
    42
  }

  answers :: test {
    expect.eq(answer(), 42)
  }

  expose { answer }
}`}</code>
            </pre>
          </div>
          <div class="overflow-hidden rounded-xl border bg-card">
            <div class="flex flex-wrap items-center gap-2 border-b bg-muted/30 px-3 py-1.5">
              <span class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                Target
              </span>
              <span class="rounded-md bg-background px-2 py-1 font-mono text-[11px] uppercase shadow-xs">
                ts
              </span>
              <span class="rounded-md px-2 py-1 font-mono text-[11px] uppercase text-muted-foreground">
                py
              </span>
              <span class="rounded-md px-2 py-1 font-mono text-[11px] uppercase text-muted-foreground">
                go
              </span>
              <span class="rounded-md px-2 py-1 font-mono text-[11px] uppercase text-muted-foreground">
                c
              </span>
              <span class="rounded-md px-2 py-1 font-mono text-[11px] uppercase text-muted-foreground">
                rs
              </span>
            </div>
            <pre class="overflow-x-auto p-4 font-mono text-xs leading-relaxed text-muted-foreground">
              <code>{`export function answer(): bigint {
  return 42n;
}`}</code>
            </pre>
          </div>
        </div>
      </div>
    </div>
  );
}

export default function PlaygroundEmbed(props: { embedded?: boolean }) {
  const [loaded, setLoaded] = createSignal<{ component: PlaygroundComponent } | null>(null);
  createEffect(
    () => typeof window !== "undefined",
    (canLoad) => {
      if (!canLoad) return;
      let active = true;
      onCleanup(() => {
        active = false;
      });
      void import("./Playground").then((module) => {
        if (active) setLoaded({ component: module.default });
      });
    },
  );
  return (
    <Show when={loaded()} fallback={<PlaygroundPreview embedded={props.embedded} />}>
      {(item) => createComponent(item().component, { embedded: props.embedded })}
    </Show>
  );
}
