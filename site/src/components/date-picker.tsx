import { createSignal } from "solid-js";
import { Button } from "~/components/ui/button";
import { Calendar } from "~/components/ui/calendar";
import { Popover, PopoverContent, PopoverTrigger } from "~/components/ui/popover";
import { cn } from "~/lib/utils";

const formatDate = new Intl.DateTimeFormat("en-US", {
  dateStyle: "long",
  timeZone: "UTC",
});

export function DatePicker(props: {
  value?: string | null;
  onValueChange?: (value: string | null) => void;
  placeholder?: string;
  defaultMonth?: string;
  class?: string;
}) {
  const [internal, setInternal] = createSignal<string | null>(props.value ?? null);
  const date = () => (props.value !== undefined ? props.value : internal());
  const setDate = (next: string | null) => {
    if (props.value === undefined) setInternal(next);
    props.onValueChange?.(next);
  };
  return (
    <Popover>
      <PopoverTrigger
        render={(part) => (
          <Button
            {...part}
            variant="outline"
            data-empty={date() === null ? "true" : "false"}
            class={cn(
              "w-[212px] justify-between text-start font-normal data-[empty=true]:text-muted-foreground",
              props.class,
            )}
          />
        )}
      >
        <span>{date() ? formatDate.format(new Date(date()!)) : (props.placeholder ?? "Pick a date")}</span>
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <path d="m6 9 6 6 6-6" />
        </svg>
      </PopoverTrigger>
      <PopoverContent class="w-auto p-0" align="start">
        <Calendar
          value={date()}
          defaultMonth={props.defaultMonth}
          onValueChange={(selection) => setDate(typeof selection === "string" ? selection : null)}
        />
      </PopoverContent>
    </Popover>
  );
}
