// Inline SVG icons from Lucide (https://lucide.dev), ISC License, Copyright (c) Lucide Icons and Contributors.
import { type ComponentProps } from "@solidjs/web"
import * as MenuPrimitive from "@ui-sdk/solid/menu"
import * as MenubarPrimitive from "@ui-sdk/solid/menubar"
import { createUniqueId, omit } from "solid-js"

import { cn } from "~/lib/utils"
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger
} from "~/components/ui/dropdown-menu"
type MenubarProps = Omit<
  ComponentProps<typeof MenubarPrimitive.Menubar>,
  "class"
> & {
  class?: string
}
const Menubar = (props: MenubarProps) => (
  <MenubarPrimitive.Menubar
    {...props}
    class={cn("h-8 gap-0.5 rounded-lg border p-[3px] flex items-center", props.class)}
  />
)
type MenubarMenuProps = ComponentProps<typeof DropdownMenu>
const MenubarMenu = (props: MenubarMenuProps) => <DropdownMenu {...props} />
type MenubarTriggerProps = ComponentProps<typeof DropdownMenuTrigger>
const MenubarTrigger = (props: MenubarTriggerProps) => (
  <DropdownMenuTrigger
    {...props}
    class={cn(
      "rounded-sm px-1.5 py-[2px] text-sm font-medium hover:bg-muted aria-expanded:bg-muted flex items-center outline-hidden select-none",
      props.class
    )}
  />
)
type MenubarContentProps = ComponentProps<typeof DropdownMenuContent>
const MenubarContent = (props: MenubarContentProps) => (
  <DropdownMenuContent
    {...props}
    class={cn("min-w-36 rounded-lg bg-popover p-1 text-popover-foreground shadow-md ring-1 ring-foreground/10 duration-100 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95", props.class)}
  />
)
type MenubarGroupProps = ComponentProps<typeof DropdownMenuGroup>
const MenubarGroup = (props: MenubarGroupProps) => (
  <DropdownMenuGroup {...props} />
)
type MenubarItemProps = ComponentProps<typeof DropdownMenuItem>
const MenubarItem = (props: MenubarItemProps) => (
  <DropdownMenuItem
    {...props}
    class={cn("gap-1.5 rounded-md px-1.5 py-1 text-sm focus:bg-accent focus:text-accent-foreground data-inset:pl-7 data-[variant=destructive]:text-destructive data-[variant=destructive]:focus:bg-destructive/10 data-[variant=destructive]:focus:text-destructive dark:data-[variant=destructive]:focus:bg-destructive/20 data-disabled:opacity-50 not-data-[variant=destructive]:focus:[&_*]:text-accent-foreground [&_svg:not([class*='size-'])]:size-4 data-[variant=destructive]:*:[svg]:text-destructive! group/menubar-item", props.class)}
  />
)
type MenubarCheckboxItemProps = Omit<
  Omit<ComponentProps<typeof MenuPrimitive.MenuCheckboxItem>, "value"> & {
    value?: string
  },
  "class"
> & {
  class?: string
}
const MenubarCheckboxItem = (props: MenubarCheckboxItemProps) => {
  const others = omit(props, "class", "children", "value")
  const value = createUniqueId()
  return (
    <MenuPrimitive.MenuCheckboxItem
      value={props.value ?? value}
      class={cn(
        "gap-1.5 rounded-md py-1 pr-1.5 pl-7 text-sm focus:bg-accent focus:text-accent-foreground data-inset:pl-7 focus:[&_*]:text-accent-foreground relative flex cursor-default items-center outline-hidden select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        props.class
      )}
      {...others}
    >
      <span
        data-slot="menubar-checkbox-item-indicator"
        class="left-1.5 size-4 [&_svg:not([class*='size-'])]:size-4 pointer-events-none absolute flex items-center justify-center"
      >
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
type MenubarRadioGroupProps = ComponentProps<typeof DropdownMenuRadioGroup>
const MenubarRadioGroup = (props: MenubarRadioGroupProps) => (
  <DropdownMenuRadioGroup {...props} />
)
type MenubarRadioItemProps = Omit<
  ComponentProps<typeof MenuPrimitive.MenuRadioItem>,
  "class"
> & {
  class?: string
}
const MenubarRadioItem = (props: MenubarRadioItemProps) => {
  const others = omit(props, "class", "children")
  return (
    <MenuPrimitive.MenuRadioItem
      class={cn(
        "gap-1.5 rounded-md py-1 pr-1.5 pl-7 text-sm focus:bg-accent focus:text-accent-foreground data-inset:pl-7 data-disabled:opacity-50 focus:[&_*]:text-accent-foreground [&_svg:not([class*='size-'])]:size-4 relative flex cursor-default items-center outline-hidden select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
        props.class
      )}
      {...others}
    >
      <span
        data-slot="menubar-radio-item-indicator"
        class="left-1.5 size-4 [&_svg:not([class*='size-'])]:size-4 pointer-events-none absolute flex items-center justify-center"
      >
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
type MenubarLabelProps = ComponentProps<typeof DropdownMenuLabel>
const MenubarLabel = (props: MenubarLabelProps) => (
  <DropdownMenuLabel {...props} class={cn("px-1.5 py-1 text-sm font-medium data-inset:pl-7", props.class)} />
)
type MenubarSeparatorProps = ComponentProps<typeof DropdownMenuSeparator>
const MenubarSeparator = (props: MenubarSeparatorProps) => (
  <DropdownMenuSeparator
    {...props}
    class={cn("bg-border -mx-1 my-1 h-px", props.class)}
  />
)
type MenubarShortcutProps = ComponentProps<typeof DropdownMenuShortcut>
const MenubarShortcut = (props: MenubarShortcutProps) => (
  <DropdownMenuShortcut
    data-slot="menubar-shortcut"
    {...props}
    class={cn("text-xs tracking-widest text-muted-foreground group-focus/menubar-item:text-accent-foreground ml-auto", props.class)}
  />
)
type MenubarSubProps = ComponentProps<typeof DropdownMenuSub>
const MenubarSub = (props: MenubarSubProps) => <DropdownMenuSub {...props} />
type MenubarSubTriggerProps = ComponentProps<typeof DropdownMenuSubTrigger>
const MenubarSubTrigger = (props: MenubarSubTriggerProps) => (
  <DropdownMenuSubTrigger
    {...props}
    class={cn("gap-1.5 rounded-md px-1.5 py-1 text-sm focus:bg-accent focus:text-accent-foreground data-inset:pl-7 data-open:bg-accent data-open:text-accent-foreground [&_svg:not([class*='size-'])]:size-4", props.class)}
  />
)
type MenubarSubContentProps = ComponentProps<typeof DropdownMenuSubContent>
const MenubarSubContent = (props: MenubarSubContentProps) => (
  <DropdownMenuSubContent
    {...props}
    class={cn("min-w-32 rounded-lg bg-popover p-1 text-popover-foreground shadow-lg ring-1 ring-foreground/10 duration-100 data-ending-style:animate-out data-ending-style:fade-out-0 data-ending-style:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95", props.class)}
  />
)
export {
  Menubar,
  MenubarCheckboxItem,
  MenubarContent,
  MenubarGroup,
  MenubarItem,
  MenubarLabel,
  MenubarMenu,
  MenubarRadioGroup,
  MenubarRadioItem,
  MenubarSeparator,
  MenubarShortcut,
  MenubarSub,
  MenubarSubContent,
  MenubarSubTrigger,
  MenubarTrigger
}
