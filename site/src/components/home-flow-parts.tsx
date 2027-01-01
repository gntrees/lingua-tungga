import { For } from "solid-js";
import Logo from "./Logo";
import { cn } from "~/lib/utils";

export type FlowTarget = {
  id: string;
  label: string;
  file: string;
  short: string;
};

export const FLOW_TARGETS: FlowTarget[] = [
  { id: "ts", label: "TypeScript", file: "money.ts", short: "TS" },
  { id: "py", label: "Python", file: "money.py", short: "PY" },
  { id: "go", label: "Go", file: "money.go", short: "GO" },
  { id: "c", label: "C", file: "lt_api.h", short: "C" },
  { id: "rs", label: "Rust", file: "lib.rs", short: "RS" },
];

const SOURCE_SAMPLE = `money :: package {
  Price :: struct {
    amount: Decimal<2, I64>
    currency: Utf8
  }

  expose { Price }
}`;

export function SourceCard(props: { class?: string }) {
  return (
    <div
      class={cn(
        "overflow-hidden rounded-xl border bg-card text-left shadow-sm",
        props.class,
      )}
    >
      <div class="flex items-center gap-2 border-b bg-muted/50 px-3.5 py-2">
        <span class="font-mono text-[11px] font-medium">money.lt</span>
        <span class="ml-auto font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
          source
        </span>
      </div>
      <pre class="overflow-hidden p-3.5 font-mono text-[11px] leading-5 text-foreground/90">
        <code>{SOURCE_SAMPLE}</code>
      </pre>
    </div>
  );
}

export function CompilerCard(props: { class?: string }) {
  return (
    <div
      class={cn(
        "flex items-center gap-2.5 rounded-xl border bg-card px-3 py-2.5 text-left shadow-sm",
        props.class,
      )}
    >
      <span class="flex size-8 shrink-0 items-center justify-center rounded-lg bg-brand/10 text-brand">
        <Logo class="size-4" />
      </span>
      <div class="leading-tight">
        <div class="font-mono text-[13px] font-semibold tracking-tight">lt</div>
        <div class="text-[10px] text-muted-foreground">compiler</div>
      </div>
    </div>
  );
}

export function TargetCard(props: { target: FlowTarget; class?: string }) {
  return (
    <div
      class={cn(
        "flex items-center gap-2.5 rounded-xl border bg-card px-3 py-2.5 text-left shadow-sm",
        props.class,
      )}
    >
      <span class="flex size-7 shrink-0 items-center justify-center rounded-md bg-muted font-mono text-[10px] font-semibold text-muted-foreground">
        {props.target.short}
      </span>
      <div class="min-w-0 leading-tight">
        <div class="truncate text-[13px] font-medium">{props.target.label}</div>
        <div class="truncate font-mono text-[10px] text-muted-foreground">
          {props.target.file}
        </div>
      </div>
    </div>
  );
}

export function OutputsCard(props: { class?: string }) {
  return (
    <div
      class={cn(
        "overflow-hidden rounded-xl border bg-card text-left shadow-sm",
        props.class,
      )}
    >
      <div class="flex items-center justify-between gap-2 border-b bg-muted/50 px-3.5 py-2">
        <span class="text-[11px] font-medium">Generated libraries</span>
        <span class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
          5 targets
        </span>
      </div>
      <ul class="divide-y divide-border">
        <For each={FLOW_TARGETS}>
          {(target) => (
            <li class="flex items-center justify-between gap-3 px-3.5 py-2">
              <span class="text-xs font-medium">{target.label}</span>
              <code class="font-mono text-[10px] text-muted-foreground">{target.file}</code>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}
