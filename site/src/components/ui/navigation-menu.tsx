// Inline SVG icons from Lucide (https://lucide.dev), ISC License, Copyright (c) Lucide Icons and Contributors.
import { type ComponentProps } from "@solidjs/web"
import * as NavigationMenuPrimitive from "@ui-sdk/solid/navigation-menu"
import { cva } from "class-variance-authority"
import { merge, omit } from "solid-js"

import { cn } from "~/lib/utils"
type NavigationMenuProps = (Omit<
  ComponentProps<typeof NavigationMenuPrimitive.NavigationMenu>,
  "class"
> & {
  class?: string
}) & {
  viewport?: boolean
}
const NavigationMenu = (props: NavigationMenuProps) => {
  const local = merge({ viewport: true }, props) as NavigationMenuProps
  const others = omit(props, "class", "children", "viewport")
  return (
    <NavigationMenuPrimitive.NavigationMenu
      data-viewport={local.viewport}
      class={cn(
        "max-w-max group/navigation-menu relative flex max-w-max flex-1 items-center justify-center",
        local.class
      )}
      {...others}
    >
      {local.children}
      {local.viewport && <NavigationMenuViewport />}
    </NavigationMenuPrimitive.NavigationMenu>
  )
}
type NavigationMenuListProps = ComponentProps<
  typeof NavigationMenuPrimitive.NavigationMenuList
>
const NavigationMenuList = (props: NavigationMenuListProps) => (
  <NavigationMenuPrimitive.NavigationMenuList
    {...props}
    class={cn(
      "gap-0 group flex flex-1 list-none items-center justify-center",
      props.class
    )}
  />
)
type NavigationMenuItemProps = ComponentProps<
  typeof NavigationMenuPrimitive.NavigationMenuItem
>
const NavigationMenuItem = (props: NavigationMenuItemProps) => (
  <NavigationMenuPrimitive.NavigationMenuItem
    {...props}
    class={cn("relative", props.class)}
  />
)
const navigationMenuTriggerStyle = cva(
  "rounded-lg px-2.5 py-1.5 text-sm font-medium transition-all hover:bg-muted focus:bg-muted focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-1 disabled:opacity-50 data-popup-open:bg-muted/50 data-popup-open:hover:bg-muted data-open:bg-muted/50 data-open:hover:bg-muted data-open:focus:bg-muted group/navigation-menu-trigger relative z-0 inline-flex h-9 w-max items-center justify-center outline-none focus-visible:z-10 disabled:pointer-events-none data-open:z-10"
)
type NavigationMenuTriggerProps = (Omit<
  ComponentProps<typeof NavigationMenuPrimitive.NavigationMenuTrigger>,
  "class"
> & {
  class?: string
}) & {
  showIcon?: boolean
}
const NavigationMenuTrigger = (props: NavigationMenuTriggerProps) => {
  const others = omit(props, "class", "children", "showIcon")
  const showIcon = () => {
    if (props.showIcon !== undefined) {
      return props.showIcon
    }
    return !("href" in (others as Record<string, unknown>))
  }
  return (
    <NavigationMenuPrimitive.NavigationMenuTrigger
      class={cn(navigationMenuTriggerStyle(), "group", props.class)}
      {...others}
    >
      {props.children}
      {showIcon() && (
        <svg
          width="24"
          height="24"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          class="relative top-px ml-1 size-3 transition duration-300 group-data-popup-open/navigation-menu-trigger:rotate-180 group-data-open/navigation-menu-trigger:rotate-180"
          aria-hidden="true"
        >
          <path d="m6 9 6 6 6-6" />
        </svg>
      )}
    </NavigationMenuPrimitive.NavigationMenuTrigger>
  )
}
type NavigationMenuContentProps = Omit<
  ComponentProps<typeof NavigationMenuPrimitive.NavigationMenuContent>,
  "class"
> & {
  class?: string
}
const NavigationMenuContent = (props: NavigationMenuContentProps) => (
  <>
    <NavigationMenuPrimitive.NavigationMenuContent
      {...props}
      class={cn(
        "p-1 ease-[cubic-bezier(0.22,1,0.36,1)] group-data-[viewport=false]/navigation-menu:rounded-lg group-data-[viewport=false]/navigation-menu:bg-popover group-data-[viewport=false]/navigation-menu:text-popover-foreground group-data-[viewport=false]/navigation-menu:shadow group-data-[viewport=false]/navigation-menu:ring-1 group-data-[viewport=false]/navigation-menu:ring-foreground/10 group-data-[viewport=false]/navigation-menu:duration-300 group-data-[viewport=false]/navigation-menu:data-ending-style:animate-out group-data-[viewport=false]/navigation-menu:data-ending-style:fade-out-0 group-data-[viewport=false]/navigation-menu:data-ending-style:zoom-out-95 data-[motion=from-end]:slide-in-from-right-52 data-[motion=from-start]:slide-in-from-left-52 data-[motion=to-end]:slide-out-to-right-52 data-[motion=to-start]:slide-out-to-left-52 data-[motion^=from-]:animate-in data-[motion^=from-]:fade-in data-[motion^=to-]:animate-out data-[motion^=to-]:fade-out group-data-[viewport=false]/navigation-menu:data-open:animate-in group-data-[viewport=false]/navigation-menu:data-open:fade-in-0 group-data-[viewport=false]/navigation-menu:data-open:zoom-in-95 top-0 left-0 w-full group-data-[viewport=false]/navigation-menu:top-full group-data-[viewport=false]/navigation-menu:mt-1.5 group-data-[viewport=false]/navigation-menu:overflow-hidden **:data-[slot=navigation-menu-link]:focus:ring-0 **:data-[slot=navigation-menu-link]:focus:outline-none md:absolute md:w-auto",
        props.class
      )}
    />
  </>
)
type NavigationMenuViewportProps = ComponentProps<
  typeof NavigationMenuPrimitive.NavigationMenuViewport
>
const NavigationMenuViewport = (props: NavigationMenuViewportProps) => (
  <NavigationMenuPrimitive.NavigationMenuViewport
    {...props}
    class={cn(
      "rounded-lg bg-popover text-popover-foreground shadow ring-1 ring-foreground/10 duration-100 data-ending-style:animate-out data-ending-style:zoom-out-90 data-open:animate-in data-open:zoom-in-90 h-(--viewport-height) w-(--viewport-width) max-w-(--available-width) origin-(--transform-origin) overflow-hidden",
      props.class
    )}
  />
)
type NavigationMenuLinkProps = Omit<
  ComponentProps<typeof NavigationMenuPrimitive.NavigationMenuLink>,
  "class"
> & {
  class?: string
}
const NavigationMenuLink = (props: NavigationMenuLinkProps) => (
  <NavigationMenuPrimitive.NavigationMenuLink
    {...props}
    class={cn("flex items-center gap-2 rounded-lg p-2 text-sm transition-all outline-none hover:bg-muted focus:bg-muted focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-1 in-data-[slot=navigation-menu-content]:rounded-md data-current:bg-muted/50 data-current:hover:bg-muted data-current:focus:bg-muted [&_svg:not([class*='size-'])]:size-4", props.class)}
  />
)
type NavigationMenuIndicatorProps = Omit<
  ComponentProps<typeof NavigationMenuPrimitive.NavigationMenuIndicator>,
  "class"
> & {
  class?: string
}
const NavigationMenuIndicator = (props: NavigationMenuIndicatorProps) => (
  <NavigationMenuPrimitive.NavigationMenuIndicator
    {...props}
    class={cn(
      "not-data-visible:animate-out not-data-visible:fade-out data-visible:animate-in data-visible:fade-in absolute top-full left-(--active-item-left) z-1 flex h-1.5 w-(--active-item-width) items-end justify-center overflow-hidden not-data-visible:hidden",
      props.class
    )}
  >
    <div class="rounded-tl-sm bg-border shadow-md relative top-[60%] h-2 w-2 rotate-45" />
  </NavigationMenuPrimitive.NavigationMenuIndicator>
)
export {
  NavigationMenu,
  NavigationMenuContent,
  NavigationMenuIndicator,
  NavigationMenuItem,
  NavigationMenuLink,
  NavigationMenuList,
  NavigationMenuTrigger,
  navigationMenuTriggerStyle,
  NavigationMenuViewport
}
