// Inline SVG icons from Lucide (https://lucide.dev), ISC License, Copyright (c) Lucide Icons and Contributors.
import { type ComponentProps } from "@solidjs/web"
import * as MenuPrimitive from "@ui-sdk/solid/menu"
import { createUniqueId, merge, omit } from "solid-js"

import { cn } from "~/lib/utils"
type ContextMenuProps = ComponentProps<typeof MenuPrimitive.Menu>
const ContextMenu = (props: ContextMenuProps) => (
  <MenuPrimitive.Menu {...props} />
)
type ContextMenuTriggerProps = Omit<
  ComponentProps<typeof MenuPrimitive.MenuContextTrigger>,
  "class"
> & {
  class?: string
}
const ContextMenuTrigger = (props: ContextMenuTriggerProps) => (
  <MenuPrimitive.MenuContextTrigger
    {...props}
    class={cn("select-none", props.class)}
  />
)
type ContextMenuContentProps = Omit<
  ComponentProps<typeof MenuPrimitive.MenuContent>,
  "class"
> & {
  class?: string
}
const ContextMenuContent = (props: ContextMenuContentProps) => (
  <>
    <MenuPrimitive.MenuContent
      {...props}
      class={cn(
        "min-w-36 rounded-lg bg-popover p-1 text-popover-foreground shadow-md ring-1 ring-foreground/10 duration-100 data-ending-style:animate-out data-ending-style:fade-out-0 data-ending-style:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 z-50 max-h-(--available-height) origin-(--transform-origin) overflow-x-hidden overflow-y-auto outline-none",
        props.class
      )}
    />
  </>
)
type ContextMenuGroupProps = Omit<
  ComponentProps<typeof MenuPrimitive.MenuGroup>,
  "class"
> & {
  class?: string
}
const ContextMenuGroup = (props: ContextMenuGroupProps) => (
  <MenuPrimitive.MenuGroup {...props} class={props.class} />
)
type ContextMenuLabelProps = (Omit<
  ComponentProps<typeof MenuPrimitive.MenuGroupLabel>,
  "class"
> & {
  class?: string
}) & {
  inset?: boolean
}
const ContextMenuLabel = (props: ContextMenuLabelProps) => {
  const others = omit(props, "class", "inset")
  return (
    <MenuPrimitive.MenuGroupLabel
      class={cn("px-1.5 py-1 text-xs font-medium text-muted-foreground data-inset:pl-7 data-inset:pl-8", props.class)}
      data-inset={props.inset}
      {...others}
    />
  )
}
type ContextMenuItemProps = (Omit<
  ComponentProps<typeof MenuPrimitive.MenuItem>,
  "class"
> & {
  class?: string
}) & {
  inset?: boolean
  variant?: "default" | "destructive"
}
const ContextMenuItem = (rawProps: ContextMenuItemProps) => {
  const local = merge(
    { variant: "default" } as ContextMenuItemProps,
    rawProps
  ) as ContextMenuItemProps
  const others = omit(rawProps, "class", "inset", "variant")
  return (
    <MenuPrimitive.MenuItem
      class={cn(
        "group/context-menu-item gap-1.5 rounded-md px-1.5 py-1 text-sm focus:bg-accent focus:text-accent-foreground data-inset:pl-7 data-[variant=destructive]:text-destructive data-[variant=destructive]:focus:bg-destructive/10 data-[variant=destructive]:focus:text-destructive dark:data-[variant=destructive]:focus:bg-destructive/20 [&_svg:not([class*='size-'])]:size-4 focus:*:[svg]:text-accent-foreground data-[variant=destructive]:*:[svg]:text-destructive relative flex cursor-default items-center outline-hidden select-none data-inset:pl-8 data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        local.class
      )}
      data-inset={local.inset}
      data-variant={local.variant}
      {...others}
    />
  )
}
type ContextMenuSubProps = ComponentProps<typeof MenuPrimitive.MenuSub>
const ContextMenuSub = (props: ContextMenuSubProps) => (
  <MenuPrimitive.MenuSub {...props} />
)
type ContextMenuSubTriggerProps = (Omit<
  ComponentProps<typeof MenuPrimitive.MenuSubTrigger>,
  "class"
> & {
  class?: string
}) & {
  inset?: boolean
}
const ContextMenuSubTrigger = (props: ContextMenuSubTriggerProps) => {
  const others = omit(props, "class", "children", "inset")
  return (
    <MenuPrimitive.MenuSubTrigger
      class={cn(
        "gap-1.5 rounded-md px-1.5 py-1 text-sm focus:bg-accent focus:text-accent-foreground data-inset:pl-7 data-open:bg-accent data-open:text-accent-foreground [&_svg:not([class*='size-'])]:size-4 flex cursor-default items-center outline-hidden select-none data-inset:pl-8 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        props.class
      )}
      data-inset={props.inset}
      {...others}
    >
      {props.children}
      <svg
        width="24"
        height="24"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
        stroke-linejoin="round"
        aria-hidden="true"
        class="ml-auto"
      >
        <path d="m9 18 6-6-6-6" />
      </svg>
    </MenuPrimitive.MenuSubTrigger>
  )
}
type ContextMenuSubContentProps = Omit<
  ComponentProps<typeof MenuPrimitive.MenuSubContent>,
  "class"
> & {
  class?: string
}
const ContextMenuSubContent = (props: ContextMenuSubContentProps) => (
  <>
    <MenuPrimitive.MenuSubContent
      {...props}
      class={cn(
        "min-w-36 rounded-lg bg-popover p-1 text-popover-foreground shadow-md ring-1 ring-foreground/10 duration-100 data-ending-style:animate-out data-ending-style:fade-out-0 data-ending-style:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 min-w-32 rounded-lg border bg-popover p-1 text-popover-foreground shadow-lg duration-100 data-ending-style:animate-out data-ending-style:fade-out-0 data-ending-style:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 shadow-lg z-50 max-h-(--available-height) origin-(--transform-origin) overflow-x-hidden overflow-y-auto outline-none",
        props.class
      )}
    />
  </>
)
type ContextMenuCheckboxItemProps = Omit<
  Omit<ComponentProps<typeof MenuPrimitive.MenuCheckboxItem>, "value"> & {
    value?: string
  },
  "class"
> & {
  class?: string
}
const ContextMenuCheckboxItem = (props: ContextMenuCheckboxItemProps) => {
  const others = omit(props, "class", "children", "value")
  const value = createUniqueId()
  return (
    <MenuPrimitive.MenuCheckboxItem
      value={props.value ?? value}
      class={cn(
        "gap-1.5 rounded-md py-1 pr-8 pl-1.5 text-sm focus:bg-accent focus:text-accent-foreground data-inset:pl-7 [&_svg:not([class*='size-'])]:size-4 relative flex cursor-default items-center outline-hidden select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        props.class
      )}
      {...others}
    >
      <span class="absolute right-2 pointer-events-none">
        <MenuPrimitive.MenuItemIndicator>
          <svg
            width="24"
            height="24"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <path d="M20 6 9 17l-5-5" />
          </svg>
        </MenuPrimitive.MenuItemIndicator>
      </span>
      {props.children}
    </MenuPrimitive.MenuCheckboxItem>
  )
}
type ContextMenuRadioGroupProps = Omit<
  ComponentProps<typeof MenuPrimitive.MenuRadioGroup>,
  "class"
> & {
  class?: string
}
const ContextMenuRadioGroup = (props: ContextMenuRadioGroupProps) => (
  <MenuPrimitive.MenuRadioGroup {...props} class={props.class} />
)
type ContextMenuRadioItemProps = Omit<
  ComponentProps<typeof MenuPrimitive.MenuRadioItem>,
  "class"
> & {
  class?: string
}
const ContextMenuRadioItem = (props: ContextMenuRadioItemProps) => {
  const others = omit(props, "class", "children")
  return (
    <MenuPrimitive.MenuRadioItem
      class={cn(
        "gap-1.5 rounded-md py-1 pr-8 pl-1.5 text-sm focus:bg-accent focus:text-accent-foreground data-inset:pl-7 [&_svg:not([class*='size-'])]:size-4 relative flex cursor-default items-center outline-hidden select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        props.class
      )}
      {...others}
    >
      <span class="absolute right-2 pointer-events-none">
        <MenuPrimitive.MenuItemIndicator>
          <svg
            width="24"
            height="24"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <path d="M20 6 9 17l-5-5" />
          </svg>
        </MenuPrimitive.MenuItemIndicator>
      </span>
      {props.children}
    </MenuPrimitive.MenuRadioItem>
  )
}
type ContextMenuSeparatorProps = Omit<
  ComponentProps<typeof MenuPrimitive.MenuSeparator>,
  "class"
> & {
  class?: string
}
const ContextMenuSeparator = (props: ContextMenuSeparatorProps) => (
  <MenuPrimitive.MenuSeparator
    {...props}
    class={cn("-mx-1 my-1 h-px bg-border", props.class)}
  />
)
type ContextMenuShortcutProps = ComponentProps<"span">
const ContextMenuShortcut = (props: ContextMenuShortcutProps) => (
  <span {...props} class={cn("ml-auto text-xs tracking-widest text-muted-foreground group-focus/context-menu-item:text-accent-foreground", props.class)} />
)
export {
  ContextMenu,
  ContextMenuCheckboxItem,
  ContextMenuContent,
  ContextMenuGroup,
  ContextMenuItem,
  ContextMenuLabel,
  ContextMenuRadioGroup,
  ContextMenuRadioItem,
  ContextMenuSeparator,
  ContextMenuShortcut,
  ContextMenuSub,
  ContextMenuSubContent,
  ContextMenuSubTrigger,
  ContextMenuTrigger
}
