type HoverCardProps = ComponentProps<typeof HoverCardPrimitive.HoverCard>
import { type ComponentProps } from "@solidjs/web"
import * as HoverCardPrimitive from "@ui-sdk/solid/hover-card"
import { omit } from "solid-js"

import { cn } from "~/lib/utils"
const HoverCard = (props: HoverCardProps) => (
  <HoverCardPrimitive.HoverCard {...props} />
)
type HoverCardTriggerProps = Omit<
  ComponentProps<typeof HoverCardPrimitive.HoverCardTrigger>,
  "class"
> & {
  class?: string
}
const HoverCardTrigger = (props: HoverCardTriggerProps) => (
  <HoverCardPrimitive.HoverCardTrigger {...props} />
)
type HoverCardContentProps = Omit<
  ComponentProps<typeof HoverCardPrimitive.HoverCardContent>,
  "class"
> & {
  class?: string
}
const HoverCardContent = (props: HoverCardContentProps) => {
  const others = omit(props, "class", "children")
  return (
    <>
      <HoverCardPrimitive.HoverCardContent
        class={cn(
          "w-64 rounded-lg bg-popover p-2.5 text-sm text-popover-foreground shadow-md ring-1 ring-foreground/10 duration-100 data-ending-style:animate-out data-ending-style:fade-out-0 data-ending-style:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 z-50 origin-(--transform-origin) outline-hidden",
          props.class
        )}
        {...others}
      >
        {props.children}
      </HoverCardPrimitive.HoverCardContent>
    </>
  )
}
export { HoverCard, HoverCardContent, HoverCardTrigger }
