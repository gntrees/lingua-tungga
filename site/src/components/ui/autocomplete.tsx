// Inline SVG icons from Lucide (https://lucide.dev), ISC License, Copyright (c) Lucide Icons and Contributors.
import type { ComponentProps, JSX } from "@solidjs/web"
import * as AutocompletePrimitive from "@ui-sdk/solid/autocomplete"
import { omit, Show } from "solid-js"

import { cn } from "~/lib/utils"
import {
  InputGroup,
  InputGroupAddon,
  InputGroupButton
} from "~/components/ui/input-group"

type WithClass<T> = Omit<T, "class"> & { class?: string }

const Autocomplete = AutocompletePrimitive.Autocomplete

type AutocompleteInputProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteInput>
> & {
  /** Addons for the input group around the field. */
  children?: JSX.Element
  showTrigger?: boolean
  showClear?: boolean
}

const AutocompleteInput = (props: AutocompleteInputProps) => {
  const others = omit(props, "class", "children", "showTrigger", "showClear")
  return (
    <InputGroup class={cn("w-auto", props.class)}>
      <AutocompletePrimitive.AutocompleteInput
        {...others}
        data-ui="input-group-control"
        class="h-8 rounded-lg border border-input bg-transparent px-2.5 py-1 text-base transition-colors file:h-6 file:text-sm file:font-medium focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:bg-input/50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 md:text-sm dark:bg-input/30 dark:disabled:bg-input/80 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40 rounded-none border-0 bg-transparent shadow-none ring-0 focus-visible:ring-0 disabled:bg-transparent aria-invalid:ring-0 dark:bg-transparent dark:disabled:bg-transparent w-full min-w-0 flex-1 outline-none placeholder:text-muted-foreground disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-50"
      />
      <Show when={props.showTrigger || props.showClear}>
        <InputGroupAddon align="inline-end">
          <Show when={props.showClear}>
            <AutocompleteClear />
          </Show>
          <Show when={props.showTrigger}>
            <AutocompleteTrigger />
          </Show>
        </InputGroupAddon>
      </Show>
      {props.children}
    </InputGroup>
  )
}

type AutocompleteTriggerProps = WithClass<
  Omit<
    ComponentProps<typeof AutocompletePrimitive.AutocompleteTrigger>,
    "render"
  >
>

const AutocompleteTrigger = (props: AutocompleteTriggerProps) => (
  <AutocompletePrimitive.AutocompleteTrigger
    aria-label="Show suggestions"
    {...props}
    render={(part) => (
      <InputGroupButton {...part} size="icon-xs" variant="ghost" />
    )}
    class={cn("[&_svg:not([class*='size-'])]:size-4", props.class)}
  >
    {props.children ?? (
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
        class="size-4 text-muted-foreground pointer-events-none"
      >
        <path d="m6 9 6 6 6-6" />
      </svg>
    )}
  </AutocompletePrimitive.AutocompleteTrigger>
)

type AutocompleteClearProps = WithClass<
  Omit<ComponentProps<typeof AutocompletePrimitive.AutocompleteClear>, "render">
>

const AutocompleteClear = (props: AutocompleteClearProps) => (
  <AutocompletePrimitive.AutocompleteClear
    aria-label="Clear"
    {...props}
    render={(part) => (
      <InputGroupButton {...part} size="icon-xs" variant="ghost" />
    )}
    class={cn("[&_svg:not([class*='size-'])]:size-4", props.class)}
  >
    {props.children ?? (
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
        class="size-4 text-muted-foreground pointer-events-none"
      >
        <path d="M18 6 6 18" />
        <path d="m6 6 12 12" />
      </svg>
    )}
  </AutocompletePrimitive.AutocompleteClear>
)

type AutocompleteContentProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteContent>
>

const AutocompleteContent = (props: AutocompleteContentProps) => (
  <AutocompletePrimitive.AutocompleteContent
    sideOffset={6}
    align="start"
    {...props}
    class={cn(
      "max-h-72 min-w-36 overflow-hidden rounded-lg bg-popover text-popover-foreground shadow-md ring-1 ring-foreground/10 duration-100 data-ending-style:animate-out data-ending-style:fade-out-0 data-ending-style:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 *:data-[slot=input-group]:m-1 *:data-[slot=input-group]:mb-0 *:data-[slot=input-group]:h-8 *:data-[slot=input-group]:border-input/30 *:data-[slot=input-group]:bg-input/30 *:data-[slot=input-group]:shadow-none data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 group/autocomplete-content relative z-50 max-h-(--available-height) w-(--anchor-width) max-w-(--available-width) origin-(--transform-origin)",
      props.class
    )}
  />
)

type AutocompleteListProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteList>
>

const AutocompleteList = (props: AutocompleteListProps) => (
  <AutocompletePrimitive.AutocompleteList
    {...props}
    class={cn(
      "no-scrollbar max-h-[min(calc(--spacing(72)---spacing(9)),calc(var(--available-height)---spacing(9)))] scroll-py-1 overflow-y-auto p-1 group-has-[[data-slot=autocomplete-empty][data-empty]]/autocomplete-content:p-0 overflow-y-auto overscroll-contain",
      props.class
    )}
  />
)

type AutocompleteItemProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteItem>
>

const AutocompleteItem = (props: AutocompleteItemProps) => (
  <AutocompletePrimitive.AutocompleteItem
    {...props}
    class={cn(
      "gap-2 rounded-md px-1.5 py-1 text-sm data-highlighted:bg-accent data-highlighted:text-accent-foreground not-data-[variant=destructive]:data-highlighted:[&_*]:text-accent-foreground [&_svg:not([class*='size-'])]:size-4 relative flex w-full cursor-default items-center outline-hidden select-none data-disabled:pointer-events-none data-disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0",
      props.class
    )}
  />
)

type AutocompleteItemTextProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteItemText>
>

const AutocompleteItemText = (props: AutocompleteItemTextProps) => (
  <AutocompletePrimitive.AutocompleteItemText
    {...props}
    class={cn(
      "min-w-0 truncate **:[mark]:bg-transparent **:[mark]:font-semibold **:[mark]:text-current",
      props.class
    )}
  />
)

type AutocompleteGroupProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteGroup>
>

const AutocompleteGroup = (props: AutocompleteGroupProps) => (
  <AutocompletePrimitive.AutocompleteGroup
    {...props}
    class={cn("", props.class)}
  />
)

type AutocompleteLabelProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteGroupLabel>
>

const AutocompleteLabel = (props: AutocompleteLabelProps) => (
  <AutocompletePrimitive.AutocompleteGroupLabel
    {...props}
    class={cn("px-2 py-1.5 text-xs text-muted-foreground", props.class)}
  />
)

type AutocompleteSeparatorProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteSeparator>
>

const AutocompleteSeparator = (props: AutocompleteSeparatorProps) => (
  <AutocompletePrimitive.AutocompleteSeparator
    {...props}
    class={cn("-mx-1 my-1 h-px bg-border", props.class)}
  />
)

type AutocompleteEmptyProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteEmpty>
>

const AutocompleteEmpty = (props: AutocompleteEmptyProps) => (
  <AutocompletePrimitive.AutocompleteEmpty
    {...props}
    class={cn("hidden w-full justify-center py-2 text-center text-sm text-muted-foreground data-empty:flex", props.class)}
  />
)

type AutocompleteStatusProps = WithClass<
  ComponentProps<typeof AutocompletePrimitive.AutocompleteStatus>
>

const AutocompleteStatus = (props: AutocompleteStatusProps) => (
  <AutocompletePrimitive.AutocompleteStatus
    {...props}
    class={cn("", props.class)}
  />
)

export { useAsyncOptions } from "@ui-sdk/solid/async-options"
export { createAutocompleteController } from "@ui-sdk/solid/autocomplete"
export {
  Autocomplete,
  AutocompleteClear,
  AutocompleteContent,
  AutocompleteEmpty,
  AutocompleteGroup,
  AutocompleteInput,
  AutocompleteItem,
  AutocompleteItemText,
  AutocompleteLabel,
  AutocompleteList,
  AutocompleteSeparator,
  AutocompleteStatus,
  AutocompleteTrigger,
  type AutocompleteClearProps,
  type AutocompleteContentProps,
  type AutocompleteEmptyProps,
  type AutocompleteGroupProps,
  type AutocompleteInputProps,
  type AutocompleteItemProps,
  type AutocompleteItemTextProps,
  type AutocompleteLabelProps,
  type AutocompleteListProps,
  type AutocompleteSeparatorProps,
  type AutocompleteStatusProps,
  type AutocompleteTriggerProps
}
