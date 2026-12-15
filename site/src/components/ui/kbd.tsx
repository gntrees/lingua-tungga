import { type ComponentProps } from "@solidjs/web"

import { cn } from "~/lib/utils"

type KbdProps = ComponentProps<"kbd">

const Kbd = (props: KbdProps) => (
  <kbd
    data-slot="kbd"
    {...props}
    class={cn(
      "h-5 w-fit min-w-5 gap-1 rounded-sm bg-muted px-1 font-sans text-xs font-medium text-muted-foreground in-data-[slot=tooltip-content]:bg-background/20 in-data-[slot=tooltip-content]:text-background in-data-[slot=tooltip-content]:dark:bg-background/10 [&_svg:not([class*='size-'])]:size-3 pointer-events-none inline-flex items-center justify-center select-none",
      props.class
    )}
  />
)

type KbdGroupProps = ComponentProps<"span">

const KbdGroup = (props: KbdGroupProps) => (
  <span
    data-slot="kbd-group"
    {...props}
    class={cn("gap-1 inline-flex items-center", props.class)}
  />
)

export { Kbd, KbdGroup, type KbdGroupProps, type KbdProps }
