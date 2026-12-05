import { For, createSignal } from "solid-js";
import {
  Dialog,
  DialogBackdrop,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
} from "@ui-sdk/solid/dialog";
import { nav } from "../content.generated";

export default function MobileNav() {
  const [open, setOpen] = createSignal(false);
  return (
    <Dialog open={open()} onOpenChange={setOpen}>
      <DialogTrigger class="menu-toggle" aria-label="Open navigation">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
          <path d="M4 7h16M4 12h16M4 17h16" />
        </svg>
      </DialogTrigger>
      <DialogBackdrop />
      <DialogContent class="mobile-nav-dialog">
        <DialogTitle>Documentation</DialogTitle>
        <DialogDescription class="sr-only">
          Browse the Lingua Tungga documentation.
        </DialogDescription>
        <nav class="mobile-nav">
          <For each={nav}>
            {(section) => (
              <div class="nav-section">
                <p class="nav-title">{section.title}</p>
                <ul>
                  <For each={section.items}>
                    {(item) => (
                      <li class={item.depth ? "nav-depth" : ""}>
                        <a href={item.href} onClick={() => setOpen(false)}>
                          {item.title}
                        </a>
                      </li>
                    )}
                  </For>
                </ul>
              </div>
            )}
          </For>
        </nav>
      </DialogContent>
    </Dialog>
  );
}
