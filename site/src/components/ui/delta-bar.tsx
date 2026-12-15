import { type ComponentProps } from "@solidjs/web"
import { merge, omit, Show } from "solid-js"

import { cn } from "~/lib/utils"

type DeltaBarProps = ComponentProps<"div"> & {
  value: number
  isIncreasePositive?: boolean
}

const DeltaBar = (rawProps: DeltaBarProps) => {
  const local = merge({ isIncreasePositive: true }, rawProps)
  const others = omit(rawProps, "class", "isIncreasePositive", "value")
  const value = () => Math.max(-100, Math.min(100, local.value))
  const width = () => `${Math.abs(value())}%`
  const tone = () => {
    if (value() === 0) return undefined
    return (value() > 0 && local.isIncreasePositive) ||
      (value() < 0 && !local.isIncreasePositive)
      ? "positive"
      : "negative"
  }
  const indicatorToneClass = () =>
    tone() === "positive"
      ? "bg-green-500 dark:bg-green-400"
      : "bg-red-500 dark:bg-red-400"
  return (
    <div
      class={cn("h-1 rounded-full bg-muted relative flex w-full items-center", local.class)}
      data-slot="delta-bar"
      role="meter"
      {...others}
    >
      <div class="flex h-full w-1/2 justify-end" data-slot="delta-bar-decrease">
        <Show when={value() < 0}>
          <div
            class={cn(
              "rounded-l-full h-full",
              indicatorToneClass()
            )}
            data-side="decrease"
            data-slot="delta-bar-indicator"
            data-tone={tone()}
            style={{ width: width() }}
          />
        </Show>
      </div>
      <div
        class={cn(
          "h-2 w-0.5 shrink-0 rounded-full ring-1 ring-background z-10",
          value() === 0 ? "bg-muted" : indicatorToneClass()
        )}
        data-slot="delta-bar-marker"
        data-tone={tone()}
      />
      <div
        class="flex h-full w-1/2 justify-start"
        data-slot="delta-bar-increase"
      >
        <Show when={value() > 0}>
          <div
            class={cn(
              "rounded-r-full h-full",
              indicatorToneClass()
            )}
            data-side="increase"
            data-slot="delta-bar-indicator"
            data-tone={tone()}
            style={{ width: width() }}
          />
        </Show>
      </div>
    </div>
  )
}

export { DeltaBar, type DeltaBarProps }
