import type { ParentProps } from "solid-js";
import { Show } from "solid-js";
import { useLocation } from "@solidjs/router";
import { nav } from "../content.generated";
import AppSidebar from "./AppSidebar";
import SearchDialog from "./SearchDialog";
import ThemeToggle from "./ThemeToggle";
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbLink,
  BreadcrumbList,
  BreadcrumbPage,
  BreadcrumbSeparator,
} from "~/components/ui/breadcrumb";
import { buttonVariants } from "~/components/ui/button";
import { Separator } from "~/components/ui/separator";
import { SidebarInset, SidebarProvider, SidebarTrigger } from "~/components/ui/sidebar";

export default function DocsShell(
  props: ParentProps<{ theme: "light" | "dark"; onToggle: () => void }>,
) {
  const location = useLocation();
  const path = () => location.pathname.replace(/\.html$/, "").replace(/\/+$/, "") || "/";
  const docPath = () => (path() === "/docs" ? "/docs" : `/docs/${path().replace(/^\/docs\/?/, "")}`);
  const section = () => nav.find((item) => item.items.some((entry) => entry.href === docPath()));
  const page = () => nav.flatMap((item) => item.items).find((entry) => entry.href === docPath());

  return (
    <SidebarProvider>
      <AppSidebar />
      <SidebarInset>
        <header class="sticky top-0 z-30 flex h-14 shrink-0 items-center gap-2 border-b bg-background/90 px-3 backdrop-blur sm:px-4">
          <SidebarTrigger class="-ml-1" />
          <Separator orientation="vertical" class="mx-1 h-4" />
          <Breadcrumb class="min-w-0">
            <BreadcrumbList class="min-w-0 flex-nowrap">
              <BreadcrumbItem class="hidden sm:inline-flex">
                <BreadcrumbLink href="/docs">Docs</BreadcrumbLink>
              </BreadcrumbItem>
              <BreadcrumbSeparator class="hidden sm:block" />
              <Show when={section() && section()!.title !== "Overview"}>
                <BreadcrumbItem class="hidden md:inline-flex">
                  <span>{section()!.title}</span>
                </BreadcrumbItem>
                <BreadcrumbSeparator class="hidden md:block" />
              </Show>
              <BreadcrumbItem class="min-w-0">
                <BreadcrumbPage class="truncate">{page()?.title ?? "Not found"}</BreadcrumbPage>
              </BreadcrumbItem>
            </BreadcrumbList>
          </Breadcrumb>
          <div class="ml-auto flex items-center gap-1.5">
            <SearchDialog />
            <a
              class={buttonVariants({ variant: "ghost", size: "icon-sm" })}
              href="https://github.com/gntrees/lingua-tungga"
              target="_blank"
              rel="noopener"
              aria-label="GitHub repository"
              title="GitHub repository"
            >
              <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                <path d="M12 .5C5.65.5.5 5.65.5 12c0 5.08 3.29 9.39 7.86 10.91.58.11.79-.25.79-.56v-2.2c-3.2.7-3.88-1.36-3.88-1.36-.52-1.33-1.28-1.68-1.28-1.68-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.23-1.28-5.23-5.68 0-1.25.45-2.28 1.19-3.08-.12-.29-.52-1.46.11-3.05 0 0 .96-.31 3.15 1.18a10.9 10.9 0 0 1 5.74 0c2.19-1.49 3.15-1.18 3.15-1.18.63 1.59.23 2.76.11 3.05.74.8 1.19 1.83 1.19 3.08 0 4.41-2.69 5.39-5.25 5.67.41.36.78 1.06.78 2.14v3.17c0 .31.21.68.8.56A11.5 11.5 0 0 0 23.5 12C23.5 5.65 18.35.5 12 .5Z" />
              </svg>
            </a>
            <ThemeToggle theme={props.theme} onToggle={props.onToggle} />
          </div>
        </header>

        <div class="flex flex-1 flex-col">{props.children}</div>

        <footer class="border-t bg-background">
          <div class="mx-auto flex w-full max-w-6xl flex-wrap items-center justify-between gap-2 px-4 py-5 text-xs text-muted-foreground sm:px-6 lg:px-8">
            <span>Lingua Tungga</span>
            <nav class="flex items-center gap-4">
              <a class="transition-colors hover:text-foreground" href="/">
                Home
              </a>
              <a
                class="transition-colors hover:text-foreground"
                href="https://github.com/gntrees/lingua-tungga/blob/main/LICENSE"
                target="_blank"
                rel="noopener"
              >
                MIT
              </a>
              <a
                class="transition-colors hover:text-foreground"
                href="https://github.com/gntrees/lingua-tungga"
                target="_blank"
                rel="noopener"
              >
                Source
              </a>
            </nav>
          </div>
        </footer>
      </SidebarInset>
    </SidebarProvider>
  );
}
