import { For, createSignal, onSettled } from "solid-js";
import { useNavigate } from "@solidjs/router";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandGroupLabel,
  CommandInput,
  CommandItem,
  CommandList,
} from "@ui-sdk/solid/command";
import {
  Dialog,
  DialogBackdrop,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "@ui-sdk/solid/dialog";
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
      } else if (event.key === "/" && !typing) {
        event.preventDefault();
        setOpen(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  return (
    <Dialog open={open()} onOpenChange={setOpen}>
      <DialogTrigger class="search-trigger">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
          <circle cx="11" cy="11" r="7" />
          <path d="m20 20-3.5-3.5" />
        </svg>
        <span>Search docs</span>
        <kbd>⌘K</kbd>
      </DialogTrigger>
      <DialogBackdrop />
      <DialogContent class="search-dialog">
        <DialogTitle class="sr-only">Search documentation</DialogTitle>
        <DialogDescription class="sr-only">
          Search pages and sections. Use the arrow keys to move and Enter to open.
        </DialogDescription>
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
                    <span class="search-item-title">{entry.title}</span>
                    <span class="search-item-section">{entry.section}</span>
                  </CommandItem>
                )}
              </For>
            </CommandGroup>
          </CommandList>
        </Command>
      </DialogContent>
    </Dialog>
  );
}
