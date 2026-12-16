import { For } from "solid-js";
import { useLocation } from "@solidjs/router";
import { nav } from "../content.generated";
import Logo from "./Logo";
import { Badge } from "~/components/ui/badge";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarRail,
  useSidebar,
} from "~/components/ui/sidebar";
import { cn } from "~/lib/utils";

export default function AppSidebar() {
  const location = useLocation();
  const { isMobile, setOpenMobile } = useSidebar();
  const path = () => location.pathname.replace(/\.html$/, "").replace(/\/+$/, "") || "/";
  const docPath = () => (path() === "/docs" ? "/docs" : `/docs/${path().replace(/^\/docs\/?/, "")}`);
  const closeOnNavigate = () => {
    if (isMobile()) setOpenMobile(false);
  };
  return (
    <Sidebar collapsible="offcanvas">
      <SidebarHeader class="border-b border-sidebar-border">
        <SidebarMenu>
          <SidebarMenuItem>
            <SidebarMenuButton as="a" href="/" size="lg" onClick={closeOnNavigate} class="gap-2.5">
              <span class="flex size-8 shrink-0 items-center justify-center rounded-lg bg-primary text-primary-foreground">
                <Logo class="size-5" />
              </span>
              <span class="grid min-w-0 flex-1 text-left leading-tight">
                <span class="truncate text-sm font-semibold">Lingua Tungga</span>
                <span class="truncate text-xs text-sidebar-foreground/60">Documentation</span>
              </span>
              <Badge variant="secondary" class="ml-auto font-mono text-[10px]">
                v{__LT_VERSION__}
              </Badge>
            </SidebarMenuButton>
          </SidebarMenuItem>
        </SidebarMenu>
      </SidebarHeader>
      <SidebarContent>
        <For each={nav}>
          {(section) => (
            <SidebarGroup class="pb-1">
              <SidebarGroupLabel>{section.title}</SidebarGroupLabel>
              <SidebarGroupContent>
                <SidebarMenu class="gap-0.5">
                  <For each={section.items}>
                    {(item) => (
                      <SidebarMenuItem>
                        <SidebarMenuButton
                          as="a"
                          href={item.href}
                          isActive={docPath() === item.href}
                          onClick={closeOnNavigate}
                          class={cn(
                            "h-7 text-[0.8rem]",
                            item.depth > 0 && "h-7 pl-6 text-xs text-sidebar-foreground/70",
                          )}
                        >
                          <span class="truncate">{item.title}</span>
                        </SidebarMenuButton>
                      </SidebarMenuItem>
                    )}
                  </For>
                </SidebarMenu>
              </SidebarGroupContent>
            </SidebarGroup>
          )}
        </For>
      </SidebarContent>
      <SidebarFooter class="border-t border-sidebar-border">
        <SidebarMenu>
          <SidebarMenuItem>
            <SidebarMenuButton as="a" href="/" onClick={closeOnNavigate}>
              <Logo class="size-4" />
              <span>Home</span>
              <span class="ml-auto text-xs text-sidebar-foreground/50">site</span>
            </SidebarMenuButton>
          </SidebarMenuItem>
          <SidebarMenuItem>
            <SidebarMenuButton as="a" href="https://github.com/gntrees/lingua-tungga" target="_blank" rel="noopener">
              <svg viewBox="0 0 24 24" fill="currentColor" class="size-4" aria-hidden="true">
                <path d="M12 .5C5.65.5.5 5.65.5 12c0 5.08 3.29 9.39 7.86 10.91.58.11.79-.25.79-.56v-2.2c-3.2.7-3.88-1.36-3.88-1.36-.52-1.33-1.28-1.68-1.28-1.68-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.23-1.28-5.23-5.68 0-1.25.45-2.28 1.19-3.08-.12-.29-.52-1.46.11-3.05 0 0 .96-.31 3.15 1.18a10.9 10.9 0 0 1 5.74 0c2.19-1.49 3.15-1.18 3.15-1.18.63 1.59.23 2.76.11 3.05.74.8 1.19 1.83 1.19 3.08 0 4.41-2.69 5.39-5.25 5.67.41.36.78 1.06.78 2.14v3.17c0 .31.21.68.8.56A11.5 11.5 0 0 0 23.5 12C23.5 5.65 18.35.5 12 .5Z" />
              </svg>
              <span>GitHub</span>
              <span class="ml-auto text-xs text-sidebar-foreground/50">MIT</span>
            </SidebarMenuButton>
          </SidebarMenuItem>
        </SidebarMenu>
      </SidebarFooter>
      <SidebarRail />
    </Sidebar>
  );
}
