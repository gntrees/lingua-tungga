import { cn } from "~/lib/utils";

export default function Logo(props: { class?: string; label?: string }) {
  return (
    <span
      class={cn("lt-mark", props.class)}
      role={props.label ? "img" : undefined}
      aria-label={props.label}
      aria-hidden={props.label ? undefined : "true"}
    />
  );
}
