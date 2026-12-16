import { For, Show } from "solid-js";
import { FLOW_TARGETS, SourceCard, CompilerCard, TargetCard, OutputsCard } from "./home-flow-parts";

function Connector(props: { vertical?: boolean }) {
  return (
    <svg
      viewBox={props.vertical ? "0 0 16 32" : "0 0 48 16"}
      class={props.vertical ? "h-8 w-4 text-brand/50" : "h-4 w-12 text-brand/50"}
      fill="none"
      stroke="currentColor"
      stroke-width="1.5"
      stroke-linecap="round"
      aria-hidden="true"
    >
      <Show
        when={props.vertical}
        fallback={
          <>
            <path d="M1 8h44" stroke-dasharray="3 5" />
            <path d="M40 4l5 4-5 4" />
          </>
        }
      >
        <path d="M8 1v28" stroke-dasharray="3 5" />
        <path d="M4 25l4 5 4-5" />
      </Show>
    </svg>
  );
}

export default function HomeFlowFallback() {
  return (
    <div class="home-flow relative" aria-hidden="true">
      <div class="home-grid pointer-events-none absolute inset-0 opacity-60" />

      <div class="relative flex h-full w-full items-center justify-center px-2">
        <div class="flex w-full max-w-[300px] flex-col items-center gap-7 min-[900px]:hidden">
          <SourceCard class="w-full" />
          <Connector vertical />
          <CompilerCard class="w-[176px]" />
          <Connector vertical />
          <OutputsCard class="w-full" />
        </div>

        <div class="hidden w-full max-w-[900px] items-center justify-between min-[900px]:flex">
          <SourceCard class="w-[280px] shrink-0" />
          <Connector />
          <CompilerCard class="w-[176px] shrink-0" />
          <Connector />
          <div class="flex shrink-0 flex-col gap-4">
            <For each={FLOW_TARGETS}>
              {(target) => <TargetCard target={target} class="w-[220px]" />}
            </For>
          </div>
        </div>
      </div>
    </div>
  );
}
