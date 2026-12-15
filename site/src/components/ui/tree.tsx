// Inline SVG icons from Lucide (https://lucide.dev), ISC License, Copyright (c) Lucide Icons and Contributors.
import type { ComponentProps, JSX } from "@solidjs/web"
import * as TreePrimitive from "@ui-sdk/solid/tree"
import { omit } from "solid-js"

import { cn } from "~/lib/utils"
const Tree = TreePrimitive.Tree
type TreeItemProps = Omit<
  ComponentProps<typeof TreePrimitive.TreeItem>,
  "class"
> & {
  class?: string
}
const TreeItem = (props: TreeItemProps) => (
  <TreePrimitive.TreeItem {...props} class={cn("outline-none", props.class)} />
)
type TreeItemLabelProps = Omit<
  ComponentProps<typeof TreePrimitive.TreeItemLabel>,
  "class" | "children"
> & {
  class?: string
  children?: JSX.Element
}
const TreeItemLabel = (props: TreeItemLabelProps) => (
  <TreePrimitive.TreeItemLabel
    {...props}
    class={cn(
      "gap-2 rounded-md py-1 ps-[calc(var(--tree-level)*1.5rem-1.125rem)] pe-1.5 text-sm [&_svg:not([class*='size-'])]:size-4 group/tree-label flex w-full min-w-0 cursor-default items-center outline-none select-none hover:bg-accent/60 hover:text-accent-foreground data-current:bg-accent data-current:font-medium data-current:text-accent-foreground data-selected:bg-accent data-selected:text-accent-foreground data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0 [:focus-visible>&]:ring-2 [:focus-visible>&]:ring-ring/50 [:focus-visible>&]:ring-inset",
      props.class
    )}
  />
)
type TreeItemIndicatorProps = Omit<
  ComponentProps<typeof TreePrimitive.TreeItemIndicator>,
  "class" | "children"
> & {
  class?: string
  children?: JSX.Element
}
const TreeItemIndicator = (props: TreeItemIndicatorProps) => {
  const rest = omit(props, "class", "children")
  return (
    <TreePrimitive.TreeItemIndicator
      {...rest}
      class={cn(
        "group/tree-indicator flex shrink-0 items-center justify-center text-muted-foreground not-data-branch:invisible",
        props.class
      )}
    >
      {props.children ?? (
        <>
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
            class="transition-transform group-data-expanded/tree-indicator:rotate-90 group-data-loading/tree-indicator:hidden rtl:-scale-x-100 rtl:group-data-expanded/tree-indicator:-rotate-90"
          >
            <path d="m9 18 6-6-6-6" />
          </svg>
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
            class="hidden animate-spin group-data-loading/tree-indicator:block"
          >
            <path d="M21 12a9 9 0 1 1-6.219-8.56" />
          </svg>
        </>
      )}
    </TreePrimitive.TreeItemIndicator>
  )
}
type TreeItemCheckboxProps = Omit<
  ComponentProps<typeof TreePrimitive.TreeItemCheckbox>,
  "class" | "children"
> & {
  class?: string
}
const TreeItemCheckbox = (props: TreeItemCheckboxProps) => (
  <TreePrimitive.TreeItemCheckbox
    {...props}
    class={cn(
      "flex size-4 items-center justify-center rounded-[4px] border border-input transition-colors group-has-disabled/field:opacity-50 group-has-[:focus-visible]/field-label:ring-0 group-has-[:focus-visible]/field-label:not-data-checked:border-input focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 aria-invalid:aria-checked:border-primary dark:bg-input/30 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40 data-checked:border-primary data-checked:bg-primary data-checked:text-primary-foreground group-has-[:focus-visible]/field-label:data-checked:border-primary dark:data-checked:bg-primary group/tree-checkbox relative shrink-0 data-indeterminate:border-primary data-indeterminate:bg-primary data-indeterminate:text-primary-foreground",
      props.class
    )}
  >
    <span class="[&>svg]:size-3.5">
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
        class="hidden group-data-checked/tree-checkbox:block"
      >
        <path d="M20 6 9 17l-5-5" />
      </svg>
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
        class="hidden group-data-indeterminate/tree-checkbox:block"
      >
        <path d="M5 12h14" />
      </svg>
    </span>
  </TreePrimitive.TreeItemCheckbox>
)
type TreeGroupProps = Omit<
  ComponentProps<typeof TreePrimitive.TreeGroup>,
  "class"
> & {
  class?: string
}
const TreeGroup = (props: TreeGroupProps) => (
  <TreePrimitive.TreeGroup
    {...props}
    class={cn(
      "h-(--tree-group-height) overflow-hidden transition-[height] duration-200 ease-out data-ending-style:h-0 data-starting-style:h-0",
      props.class
    )}
  />
)
export {
  Tree,
  TreeGroup,
  TreeItem,
  TreeItemCheckbox,
  TreeItemIndicator,
  TreeItemLabel,
  type TreeGroupProps,
  type TreeItemCheckboxProps,
  type TreeItemIndicatorProps,
  type TreeItemLabelProps,
  type TreeItemProps
}
