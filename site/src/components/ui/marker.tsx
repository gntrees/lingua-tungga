import { dynamic, type ComponentProps, type JSX } from "@solidjs/web"
import { cva, type VariantProps } from "class-variance-authority"
import { isStatic, omit } from "solid-js"

import { cn } from "~/lib/utils"

const markerVariants = cva(
  "min-h-4 gap-2 text-left text-sm text-muted-foreground [&_svg:not([class*='size-'])]:size-4 [a]:underline [a]:underline-offset-3 [a]:hover:text-foreground group/marker relative flex w-full items-center",
  {
    variants: {
      variant: {
        default: "",
        separator: "before:mr-1 before:h-px before:min-w-0 before:flex-1 before:bg-border after:ml-1 after:h-px after:min-w-0 after:flex-1 after:bg-border",
        border: "border-b border-border pb-2"
      }
    }
  }
)

export function Marker(
  props: Omit<ComponentProps<"div">, "class"> & {
    class?: string
    variant?: VariantProps<typeof markerVariants>["variant"]
    render?: (
      props: Record<string, unknown> & { class: string; children?: JSX.Element }
    ) => JSX.Element
  }
) {
  const Comp = dynamic(() => props.render ?? "div", {
    static: isStatic(props, "render")
  })
  const rest = omit(props, "class", "variant", "render")
  return (
    <Comp
      data-slot="marker"
      data-variant={props.variant ?? "default"}
      class={cn(
        markerVariants({ variant: props.variant ?? "default" }),
        props.class
      )}
      {...rest}
    />
  )
}

export function MarkerIcon(
  props: Omit<ComponentProps<"span">, "class"> & { class?: string }
) {
  return (
    <span
      {...props}
      data-slot="marker-icon"
      aria-hidden="true"
      class={cn("size-4 [&_svg:not([class*='size-'])]:size-4 shrink-0", props.class)}
    />
  )
}

export function MarkerContent(
  props: Omit<ComponentProps<"span">, "class"> & { class?: string }
) {
  return (
    <span
      {...props}
      data-slot="marker-content"
      class={cn("group-data-[variant=separator]/marker:flex-none group-data-[variant=separator]/marker:text-center *:[a]:underline *:[a]:underline-offset-3 *:[a]:hover:text-foreground min-w-0 wrap-break-word", props.class)}
    />
  )
}

export { markerVariants }
