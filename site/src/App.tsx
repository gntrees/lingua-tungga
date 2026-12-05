import { Title } from "@solidjs/meta";
import { Loading, For, Show, createEffect, createSignal, onSettled } from "solid-js";
import { useLocation } from "@solidjs/router";
import { nav } from "./content.generated";
import { Router } from "./router";
import SearchDialog from "./components/SearchDialog";
import MobileNav from "./components/MobileNav";
import "./styles.css";

function initialTheme(): "light" | "dark" {
  try {
    const saved = localStorage.getItem("lt-theme");
    if (saved === "light" || saved === "dark") return saved;
  } catch {
    /* ignore */
  }
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

export default function App() {
  return (
    <Router>
      {(props) => {
        const [theme, setTheme] = createSignal<"light" | "dark">(initialTheme());
        const location = useLocation();
        const path = () => location.pathname.replace(/\.html$/, "") || "/";

        onSettled(() => {
          document.documentElement.dataset.theme = theme();
        });
        createEffect(
          () => theme(),
          (value) => {
            document.documentElement.dataset.theme = value;
            try {
              localStorage.setItem("lt-theme", value);
            } catch {
              /* ignore */
            }
          },
        );

        return (
          <div class="app-shell">
            <Title>Lingua Tungga</Title>
            <header class="topbar">
              <a class="brand" href="/" aria-label="Lingua Tungga home">
                <span class="brand-mark" aria-hidden="true">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7">
                    <path d="M4 5.5h6.5M4 12h9M4 18.5h6.5" />
                    <path d="M15 5.5h5M15 12h5M15 18.5h5" opacity=".45" />
                    <circle cx="12" cy="12" r="9.2" opacity=".18" />
                  </svg>
                </span>
                <span class="brand-name">Lingua Tungga</span>
                <span class="version">v{__LT_VERSION__}</span>
              </a>
              <div class="topbar-actions">
                <SearchDialog />
                <a class="icon-link" href="https://github.com/gntrees/lingua-tungga" target="_blank" rel="noopener" aria-label="GitHub">
                  <svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                    <path d="M12 .5C5.65.5.5 5.65.5 12c0 5.08 3.29 9.39 7.86 10.91.58.11.79-.25.79-.56v-2.2c-3.2.7-3.88-1.36-3.88-1.36-.52-1.33-1.28-1.68-1.28-1.68-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.23-1.28-5.23-5.68 0-1.25.45-2.28 1.19-3.08-.12-.29-.52-1.46.11-3.05 0 0 .96-.31 3.15 1.18a10.9 10.9 0 0 1 5.74 0c2.19-1.49 3.15-1.18 3.15-1.18.63 1.59.23 2.76.11 3.05.74.8 1.19 1.83 1.19 3.08 0 4.41-2.69 5.39-5.25 5.67.41.36.78 1.06.78 2.14v3.17c0 .31.21.68.8.56A11.5 11.5 0 0 0 23.5 12C23.5 5.65 18.35.5 12 .5Z" />
                  </svg>
                </a>
                <button class="theme-toggle" type="button" onClick={() => setTheme(theme() === "dark" ? "light" : "dark")} aria-label="Toggle color theme">
                  <Show when={theme() === "dark"} fallback={<SunIcon />}>
                    <MoonIcon />
                  </Show>
                </button>
                <MobileNav />
              </div>
            </header>

            <div class="shell">
              <aside class="sidebar" aria-label="Documentation navigation">
                <nav>
                  <For each={nav}>
                    {(section) => (
                      <div class="nav-section">
                        <p class="nav-title">{section.title}</p>
                        <ul>
                          <For each={section.items}>
                            {(item) => (
                              <li class={item.depth ? "nav-depth" : ""}>
                                <a
                                  href={item.href}
                                  class={{ active: path() === item.href }}
                                  aria-current={path() === item.href ? "page" : undefined}
                                >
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
              </aside>

              <main class="content" id="main">
                <Loading fallback={<p class="loading">Loading…</p>}>{props.children}</Loading>
                <footer class="page-footer">
                  <span>Lingua Tungga</span>
                  <span class="dot">·</span>
                  <a href="https://github.com/gntrees/lingua-tungga/blob/main/LICENSE" target="_blank" rel="noopener">
                    MIT
                  </a>
                  <span class="dot">·</span>
                  <a href="https://github.com/gntrees/lingua-tungga" target="_blank" rel="noopener">
                    Source
                  </a>
                </footer>
              </main>
            </div>

          </div>
        );
      }}
    </Router>
  );
}

function SunIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2M12 20v2M4.93 4.93l1.42 1.42M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.42-1.42M17.66 6.34l1.41-1.41" />
    </svg>
  );
}

function MoonIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
      <path d="M21 12.8A8.5 8.5 0 1 1 11.2 3a6.6 6.6 0 0 0 9.8 9.8Z" />
    </svg>
  );
}
