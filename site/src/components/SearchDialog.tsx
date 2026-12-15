import { For, createSignal, onSettled } from "solid-js";
import { useNavigate } from "@solidjs/router";
import { Button } from "~/components/ui/button";
import { Kbd } from "~/components/ui/kbd";
import {
  Command,
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandGroupLabel,
  CommandInput,
  CommandItem,
  CommandList,
} from "~/components/ui/command";
import { search } from "../content.generated";

export default function SearchDialog() {
  const [open, setOpen] = createSignal(false);
  const navigate = useNavigate();

  onSettled(() => {
    const onKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing =
        target &&
        (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable);
      if ((event.key === "k" || event.key === "K") && (event.metaKey || event.ctrlKey)) {
        event.preventDefault();
        setOpen(true);
      } else if (event.key === "/" && !typing && !window.location.pathname.startsWith("/playground")) {
        event.preventDefault();
        setOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <>
      <Button
        variant="outline"
        size="sm"
        class="h-8 w-8 justify-center gap-2 px-0 text-muted-foreground sm:w-56 sm:justify-start sm:px-2.5"
        onClick={() => setOpen(true)}
        aria-label="Search documentation"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
          <circle cx="11" cy="11" r="7" />
          <path d="m20 20-3.5-3.5" />
        </svg>
        <span class="hidden sm:inline">Search docs…</span>
        <Kbd class="ml-auto hidden sm:inline-flex">⌘K</Kbd>
      </Button>
      <CommandDialog
        open={open()}
        onOpenChange={setOpen}
        title="Search documentation"
        description="Search pages and sections. Use the arrow keys to move and Enter to open."
        class="sm:max-w-xl"
      >
        <Command
          onAction={(value) => {
            setOpen(false);
            navigate(value);
          }}
        >
          <CommandInput
            aria-label="Search documentation"
            placeholder="Search pages and sections…"
            autofocus
          />
          <CommandEmpty>No page matches that search.</CommandEmpty>
          <CommandList>
            <CommandGroup>
              <CommandGroupLabel>Documentation</CommandGroupLabel>
              <For each={search}>
                {(entry) => (
                  <CommandItem value={entry.href}>
                    <span class="truncate">{entry.title}</span>
                    <span class="ml-auto shrink-0 text-xs text-muted-foreground">{entry.section}</span>
                  </CommandItem>
                )}
              </For>
            </CommandGroup>
          </CommandList>
        </Command>
      </CommandDialog>
    </>
  );
}
