import { Title } from "@solidjs/meta";
import { Show, createEffect, createSignal, onSettled } from "solid-js";
import { useLocation } from "@solidjs/router";
import { docs } from "./content.generated";
import { Router } from "./router";
import DocsShell from "./components/DocsShell";
import HomeShell from "./components/HomeShell";
import "./styles.css";

function initialTheme(): "light" | "dark" {
  if (typeof window === "undefined") return "light";
  try {
    const saved = localStorage.getItem("lt-theme");
    if (saved === "light" || saved === "dark") return saved;
  } catch {
    /* ignore */
  }
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function applyTheme(theme: "light" | "dark") {
  if (typeof document === "undefined") return;
  document.documentElement.classList.toggle("dark", theme === "dark");
  document.documentElement.dataset.theme = theme;
}

export default function App() {
  return (
    <Router>
      {(props) => {
        const [theme, setTheme] = createSignal<"light" | "dark">(initialTheme());
        const location = useLocation();
        const path = () => location.pathname.replace(/\.html$/, "").replace(/\/+$/, "") || "/";
        const isDocs = () =>
          path() === "/docs" ||
          path().startsWith("/docs/") ||
          docs.some((entry) => entry.href === `/docs${path()}`);
        const toggleTheme = () => setTheme(theme() === "dark" ? "light" : "dark");

        onSettled(() => applyTheme(theme()));
        createEffect(
          () => theme(),
          (value) => {
            applyTheme(value);
            try {
              localStorage.setItem("lt-theme", value);
            } catch {
              /* ignore */
            }
          },
        );

        return (
          <>
            <Title>Lingua Tungga</Title>
            <Show
              when={isDocs()}
              fallback={
                <HomeShell theme={theme()} onToggle={toggleTheme}>
                  {props.children}
                </HomeShell>
              }
            >
              <DocsShell theme={theme()} onToggle={toggleTheme}>
                {props.children}
              </DocsShell>
            </Show>
          </>
        );
      }}
    </Router>
  );
}
