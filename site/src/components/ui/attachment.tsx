import { dynamic, type ComponentProps, type JSX } from "@solidjs/web"
import { cva, type VariantProps } from "class-variance-authority"
import { isStatic, omit } from "solid-js"

import { cn } from "~/lib/utils"
import { Button, type ButtonProps } from "~/components/ui/button"

const attachmentVariants = cva(
  "w-fit rounded-xl focus-within:ring-1 focus-within:ring-ring/50 group/attachment relative flex max-w-full min-w-0 shrink-0 flex-wrap border bg-card text-card-foreground transition-colors has-[>a,>button]:hover:bg-muted/50 data-[state=error]:border-destructive/30 data-[state=idle]:border-dashed",
  {
    variants: {
      size: {
        default: "gap-2 text-sm has-data-[slot=attachment-content]:px-2.5 has-data-[slot=attachment-content]:py-2 has-data-[slot=attachment-media]:p-2",
        sm: "gap-2.5 text-xs has-data-[slot=attachment-content]:px-2 has-data-[slot=attachment-content]:py-1.5 has-data-[slot=attachment-media]:p-1.5",
        xs: "gap-1.5 rounded-lg text-xs has-data-[slot=attachment-content]:px-1.5 has-data-[slot=attachment-content]:py-1 has-data-[slot=attachment-media]:p-1"
      },
      orientation: {
        horizontal: "min-w-40 items-center",
        vertical: "w-24 has-data-[slot=attachment-content]:w-30 flex-col"
      }
    }
  }
)

const attachmentMediaVariants = cva(
  "w-10 rounded-lg bg-muted text-foreground group-data-[orientation=vertical]/attachment:w-full group-data-[size=sm]/attachment:w-8 group-data-[size=xs]/attachment:w-7 group-data-[size=xs]/attachment:rounded-md group-data-[orientation=vertical]/attachment:*:data-[slot=spinner]:size-6! [&_svg:not([class*='size-'])]:size-4 group-data-[orientation=vertical]/attachment:[&_svg:not([class*='size-'])]:size-6 group-data-[size=xs]/attachment:[&_svg:not([class*='size-'])]:size-3.5 relative flex aspect-square shrink-0 items-center justify-center overflow-hidden group-data-[state=error]/attachment:bg-destructive/10 group-data-[state=error]/attachment:text-destructive [&_svg]:pointer-events-none",
  {
    variants: {
      variant: {
        icon: "",
        image:
          "opacity-60 group-data-[state=done]/attachment:opacity-100 group-data-[state=idle]/attachment:opacity-100 *:[img]:aspect-square *:[img]:w-full *:[img]:object-cover"
      }
    },
    defaultVariants: {
      variant: "icon"
    }
  }
)

export function Attachment(
  props: Omit<ComponentProps<"div">, "class"> & {
    class?: string
    state?: "idle" | "uploading" | "processing" | "error" | "done"
    size?: "default" | "sm" | "xs"
    orientation?: "horizontal" | "vertical"
  }
) {
  const rest = omit(props, "class", "state", "size", "orientation")
  return (
    <div
      {...rest}
      data-slot="attachment"
      data-state={props.state ?? "done"}
      data-size={props.size ?? "default"}
      data-orientation={props.orientation ?? "horizontal"}
      class={cn(
        attachmentVariants({
          size: props.size ?? "default",
          orientation: props.orientation ?? "horizontal"
        }),
        props.class
      )}
    />
  )
}

export function AttachmentMedia(
  props: Omit<ComponentProps<"div">, "class"> & {
    class?: string
    variant?: VariantProps<typeof attachmentMediaVariants>["variant"]
  }
) {
  const rest = omit(props, "class", "variant")
  return (
    <div
      {...rest}
      data-slot="attachment-media"
      data-variant={props.variant ?? "icon"}
      class={cn(
        attachmentMediaVariants({ variant: props.variant ?? "icon" }),
        props.class
      )}
    />
  )
}

export function AttachmentContent(
  props: Omit<ComponentProps<"div">, "class"> & { class?: string }
) {
  return (
    <div
      {...props}
      data-slot="attachment-content"
      class={cn("leading-tight group-data-[orientation=vertical]/attachment:px-1 max-w-full min-w-0 flex-1", props.class)}
    />
  )
}

export function AttachmentTitle(
  props: Omit<ComponentProps<"span">, "class"> & { class?: string }
) {
  return (
    <span
      {...props}
      data-slot="attachment-title"
      class={cn(
        "font-medium block max-w-full min-w-0 truncate group-data-[state=processing]/attachment:shimmer group-data-[state=uploading]/attachment:shimmer",
        props.class
      )}
    />
  )
}

export function AttachmentDescription(
  props: Omit<ComponentProps<"span">, "class"> & { class?: string }
) {
  return (
    <span
      {...props}
      data-slot="attachment-description"
      class={cn(
        "mt-0.5 text-xs block max-w-full min-w-0 truncate text-muted-foreground group-data-[state=error]/attachment:text-destructive/80",
        props.class
      )}
    />
  )
}

export function AttachmentActions(
  props: Omit<ComponentProps<"div">, "class"> & { class?: string }
) {
  return (
    <div
      {...props}
      data-slot="attachment-actions"
      class={cn(
        "relative z-20 group-data-[orientation=vertical]/attachment:absolute group-data-[orientation=vertical]/attachment:top-3 group-data-[orientation=vertical]/attachment:right-3 group-data-[orientation=vertical]/attachment:gap-1 flex shrink-0 items-center",
        props.class
      )}
    />
  )
}

export function AttachmentAction(props: ButtonProps) {
  return (
    <Button
      variant="ghost"
      size="icon-xs"
      {...props}
      data-slot="attachment-action"
      class={cn("", props.class)}
    />
  )
}

export function AttachmentTrigger(
  props: Omit<ComponentProps<"button">, "class"> & {
    class?: string
    render?: (
      props: Record<string, unknown> & { class: string; children?: JSX.Element }
    ) => JSX.Element
  }
) {
  const Comp = dynamic(() => props.render ?? "button", {
    static: isStatic(props, "render")
  })
  const rest = omit(props, "class", "render", "type")
  return (
    <Comp
      data-slot="attachment-trigger"
      type={props.render ? undefined : (props.type ?? "button")}
      class={cn("absolute inset-0 z-10 outline-none", props.class)}
      {...rest}
    />
  )
}

export function AttachmentGroup(
  props: Omit<ComponentProps<"div">, "class"> & { class?: string }
) {
  return (
    <div
      {...props}
      data-slot="attachment-group"
      class={cn(
        "scroll-px-1 gap-3 py-1 flex min-w-0 snap-x snap-mandatory scrollbar-none overflow-x-auto overscroll-x-contain scroll-fade-x *:data-[slot=attachment]:flex-none *:data-[slot=attachment]:snap-start",
        props.class
      )}
    />
  )
}
