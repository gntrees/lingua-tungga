import { Show, createEffect, createSignal, createComponent, onCleanup } from "solid-js";
import type { Component } from "solid-js";
import HomeFlowFallback from "./HomeFlowFallback";

export default function HomeFlow() {
  const [loaded, setLoaded] = createSignal<{ component: Component } | null>(null);
  createEffect(
    () => typeof window !== "undefined",
    (canLoad) => {
      if (!canLoad) return;
      let active = true;
      onCleanup(() => {
        active = false;
      });
      void import("./HomeFlowDiagram").then((module) => {
        if (active) setLoaded({ component: module.default });
      });
    },
  );

  return (
    <>
      <p class="sr-only">
        A money.lt source file passes through the lt compiler and produces five ordinary
        libraries: TypeScript, Python, Go, C, and Rust.
      </p>
      <Show when={loaded()} fallback={<HomeFlowFallback />}>
        {(item) => createComponent(item().component, {})}
      </Show>
    </>
  );
}
