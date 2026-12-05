import { EditorState } from "@codemirror/state";
import {
  EditorView,
  keymap,
  lineNumbers,
  highlightActiveLine,
  drawSelection,
  highlightSpecialChars,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import {
  syntaxHighlighting,
  defaultHighlightStyle,
  bracketMatching,
  indentOnInput,
} from "@codemirror/language";
import { For, Show, createSignal, onSettled } from "solid-js";
import { Button } from "@ui-sdk/solid/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@ui-sdk/solid/select";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/solid/tabs";
import { ltLanguage } from "../playground/lt-language";

type Diagnostic = {
  file: string;
  line: number;
  col: number;
  end_line: number;
  end_col: number;
  message: string;
};

type CompiledFile = { path: string; contents: string };

type CompileResponse = {
  ok: boolean;
  diagnostics: Diagnostic[];
  outputs: Record<string, CompiledFile[]>;
};

type Example = {
  id: string;
  group: string;
  title: string;
  entry: string;
  files: Record<string, string>;
  kind: string;
};

const defaultSource = `package playground {
  export fn answer() -> Int {
    42
  }

  test "answers" {
    expect.eq(answer(), 42)
  }
}
`;

const defaultFiles = { "main.lt": defaultSource };

function readInitial(): { files: Record<string, string>; entry: string; target: string } | null {
  try {
    const raw = location.hash.startsWith("#") ? location.hash.slice(1) : "";
    if (raw) {
      const padded = raw.replace(/-/g, "+").replace(/_/g, "/");
      const binary = atob(padded + "=".repeat((4 - (padded.length % 4)) % 4));
      const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
      const state = JSON.parse(new TextDecoder().decode(bytes));
      if (state && typeof state.files === "object" && Object.keys(state.files).length) {
        return {
          files: state.files,
          entry: state.files[state.entry] ? state.entry : Object.keys(state.files)[0],
          target: ["ts", "py", "go"].includes(state.target) ? state.target : "ts",
        };
      }
    }
  } catch {
    /* ignore */
  }
  try {
    const raw = localStorage.getItem("lt-playground-v2");
    if (raw) {
      const state = JSON.parse(raw);
      if (state && typeof state.files === "object" && Object.keys(state.files).length) {
        return {
          files: state.files,
          entry: state.files[state.entry] ? state.entry : Object.keys(state.files)[0],
          target: ["ts", "py", "go"].includes(state.target) ? state.target : "ts",
        };
      }
    }
  } catch {
    /* ignore */
  }
  return null;
}

function encodeState(files: Record<string, string>, entry: string, target: string) {
  const bytes = new TextEncoder().encode(JSON.stringify({ files, entry, target }));
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export default function Playground() {
  const initial = readInitial();
  const [files, setFiles] = createSignal<Record<string, string>>(initial?.files ?? defaultFiles);
  const [entry, setEntry] = createSignal(initial?.entry ?? "main.lt");
  const [active, setActive] = createSignal(initial?.entry ?? "main.lt");
  const [target, setTarget] = createSignal(initial?.target ?? "ts");
  const [examples, setExamples] = createSignal<Example[]>([]);
  const [exampleId, setExampleId] = createSignal("");
  const [response, setResponse] = createSignal<CompileResponse | null>(null);
  const [status, setStatus] = createSignal("loading compiler…");
  let host: HTMLDivElement | undefined;
  let view: EditorView | undefined;
  let worker: Worker | undefined;
  let requestId = 0;
  let compileTimer = 0;
  let saveTimer = 0;

  const stateFor = (doc: string) =>
    EditorState.create({
      doc,
      extensions: [
        lineNumbers(),
        highlightActiveLine(),
        highlightSpecialChars(),
        drawSelection(),
        history(),
        indentOnInput(),
        bracketMatching(),
        syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
        ltLanguage,
        keymap.of([
          { key: "Mod-Enter", run: () => (compileNow(), true) },
          { key: "Mod-s", run: () => (share(), true) },
          indentWithTab,
          ...defaultKeymap,
          ...historyKeymap,
        ]),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged) return;
          setFiles((current) => ({ ...current, [active()]: update.state.doc.toString() }));
          scheduleCompile();
          scheduleSave();
        }),
        EditorView.theme({
          "&": { height: "100%", backgroundColor: "transparent", color: "var(--ink)" },
          ".cm-content": {
            fontFamily: "var(--mono)",
            fontSize: "13px",
            lineHeight: "1.65",
            padding: "14px 0",
          },
          ".cm-gutters": {
            backgroundColor: "transparent",
            border: "none",
            color: "var(--faint)",
          },
          ".cm-activeLine": { backgroundColor: "var(--editor-active)" },
          ".cm-activeLineGutter": { backgroundColor: "transparent" },
          "&.cm-focused": { outline: "none" },
          ".cm-scroller": { overflow: "auto" },
        }),
      ],
    });

  function scheduleCompile() {
    window.clearTimeout(compileTimer);
    compileTimer = window.setTimeout(compileNow, 350);
  }

  function scheduleSave() {
    window.clearTimeout(saveTimer);
    saveTimer = window.setTimeout(() => {
      try {
        localStorage.setItem(
          "lt-playground-v2",
          JSON.stringify({ files: files(), entry: entry(), target: target() }),
        );
      } catch {
        /* ignore */
      }
    }, 400);
  }

  function compileNow() {
    if (!worker) return;
    setStatus("compiling…");
    worker.postMessage({ id: ++requestId, files: files(), entry: entry() });
  }

  function switchFile(path: string) {
    if (!view || !(path in files())) return;
    setFiles((current) => ({ ...current, [active()]: view!.state.doc.toString() }));
    setActive(path);
    view.setState(stateFor(files()[path]));
    view.focus();
    scheduleCompile();
  }

  function addFile() {
    const name = window.prompt("New file name", "extra.lt")?.trim();
    if (!name) return;
    if (!/^[A-Za-z0-9_.-]+\.lt$/.test(name) || name in files()) {
      setStatus("file names must be new and end in .lt");
      return;
    }
    const next = { ...files(), [name]: "\n" };
    setFiles(next);
    setActive(name);
    view?.setState(stateFor(next[name]));
    queueMicrotask(compileNow);
    scheduleSave();
  }

  function renameFile(path: string) {
    const name = window.prompt("File name", path)?.trim();
    if (!name || name === path) return;
    if (!/^[A-Za-z0-9_.-]+\.lt$/.test(name) || name in files()) {
      setStatus("file names must be new and end in .lt");
      return;
    }
    const next: Record<string, string> = {};
    for (const [key, value] of Object.entries(files())) next[key === path ? name : key] = value;
    setFiles(next);
    if (entry() === path) setEntry(name);
    if (active() === path) {
      setActive(name);
      view?.setState(stateFor(next[name]));
    }
    scheduleCompile();
    scheduleSave();
  }

  function deleteFile() {
    const names = Object.keys(files());
    if (names.length === 1 || active() === entry()) {
      setStatus(names.length === 1 ? "one file is required" : "switch entry before deleting it");
      return;
    }
    if (!window.confirm(`Delete ${active()}?`)) return;
    const next = { ...files() };
    delete next[active()];
    setFiles(next);
    const first = Object.keys(next)[0];
    setActive(first);
    view?.setState(stateFor(next[first]));
    queueMicrotask(compileNow);
    scheduleSave();
  }

  function loadExample(id: string) {
    const example = examples().find((item) => item.id === id);
    if (!example) return;
    setExampleId(id);
    setFiles(example.files);
    const nextEntry = example.entry || Object.keys(example.files)[0];
    setEntry(nextEntry);
    setActive(nextEntry);
    view?.setState(stateFor(example.files[nextEntry]));
    queueMicrotask(compileNow);
  }

  function share() {
    try {
      const next = view
        ? { ...files(), [active()]: view.state.doc.toString() }
        : files();
      setFiles(next);
      const encoded = encodeState(next, entry(), target());
      window.history.replaceState(null, "", `${location.pathname}${location.search}#${encoded}`);
      const url = `${location.origin}${location.pathname}${location.search}#${encoded}`;
      navigator.clipboard?.writeText(url).catch(() => {});
      setStatus("link copied");
    } catch (error) {
      setStatus(`share failed: ${error}`);
    }
  }

  function jumpTo(diagnostic: Diagnostic) {
    if (!view) return;
    if (diagnostic.file && diagnostic.file in files() && diagnostic.file !== active()) {
      switchFile(diagnostic.file);
    }
    const doc = view.state.doc;
    const line = doc.line(Math.max(1, Math.min(diagnostic.line || 1, doc.lines)));
    const col = Math.max(1, Math.min(diagnostic.col || 1, line.length + 1));
    view.dispatch({ selection: { anchor: line.from + col - 1 }, scrollIntoView: true });
    view.focus();
  }

  const outputFor = (which: string) => {
    const result = response();
    if (!result || !result.ok || !result.outputs) return "Compilation failed. Fix the diagnostics above.";
    const rank = (file: CompiledFile) => {
      if (/(?:^|\/)(?:_lingua_rt|lt_runtime|runtime)\.(?:ts|py|go)$/.test(file.path)) return 2;
      if (/(?:^|\/)(?:src|gen)\//.test(file.path) && /\.(?:ts|py|go)$/.test(file.path)) return 0;
      return 1;
    };
    const comment = which === "py" ? "#" : "//";
    return [...(result.outputs[which] ?? [])]
      .filter((file) => file.contents.trim() !== "")
      .sort((a, b) => rank(a) - rank(b) || a.path.localeCompare(b.path))
      .map((file) => `${comment} ${file.path}\n${file.contents}`)
      .join("\n\n");
  };

  onSettled(() => {
    worker = new Worker(new URL("../playground/worker.ts", import.meta.url), { type: "module" });
    worker.addEventListener("message", (event: MessageEvent) => {
      if (event.data.id !== requestId) return;
      if (event.data.error) {
        setStatus("compiler failed to load");
        setResponse({ ok: false, diagnostics: [{ file: "", line: 1, col: 1, end_line: 1, end_col: 1, message: event.data.error }], outputs: {} });
        return;
      }
      const result = JSON.parse(event.data.json) as CompileResponse;
      setResponse(result);
      const count = result.diagnostics.length;
      setStatus(result.ok ? "compiled" : `${count} error${count === 1 ? "" : "s"}`);
    });
    worker.addEventListener("error", () => setStatus("compiler failed to load"));

    if (host) {
      view = new EditorView({ parent: host, state: stateFor(files()[active()]) });
    }
    compileNow();

    fetch("/assets/playground/examples.json")
      .then((res) => (res.ok ? res.json() : []))
      .then((list) => setExamples(Array.isArray(list) ? list : []))
      .catch(() => setStatus("examples unavailable"));

    return () => {
      worker?.terminate();
      view?.destroy();
    };
  });

  return (
    <div class="playground-page">
      <div class="playground-head">
        <div>
          <p class="eyebrow">WebAssembly playground</p>
          <h1>Compile it here.</h1>
          <p>
            The release compiler, built for the browser. Edit several files, read the
            diagnostics, and inspect the TypeScript, Python, and Go it emits. Nothing is
            sent to a server.
          </p>
        </div>
        <div class="playground-actions">
          <Select
            items={examples().map((example) => ({ value: example.id, label: example.title }))}
            value={exampleId()}
            onValueChange={(value) => {
              if (typeof value === "string") loadExample(value);
            }}
          >
            <SelectTrigger aria-label="Load an example">
              <SelectValue placeholder="Load an example" />
            </SelectTrigger>
            <SelectContent>
              <For each={examples()}>
                {(example) => <SelectItem value={example.id}>{example.title}</SelectItem>}
              </For>
            </SelectContent>
          </Select>
          <Button class="button primary" onClick={compileNow}>
            Compile
          </Button>
        </div>
      </div>

      <div class="playground-shell">
        <div class="playground-toolbar">
          <div class="file-tabs" role="tablist" aria-label="Files">
            <For each={Object.keys(files())}>
              {(file) => (
                <button
                  type="button"
                  class={"file-tab" + (active() === file ? " active" : "")}
                  aria-pressed={active() === file}
                  onClick={() => switchFile(file)}
                  onDblClick={() => renameFile(file)}
                >
                  {file}
                  {entry() === file ? <span class="entry-mark">entry</span> : null}
                </button>
              )}
            </For>
          </div>
          <div class="file-actions">
            <Button class="button small" onClick={addFile}>New file</Button>
            <Button class="button small" onClick={() => { setEntry(active()); queueMicrotask(compileNow); }}>Set entry</Button>
            <Button class="button small" onClick={deleteFile}>Delete</Button>
            <Button class="button small" onClick={share}>Share</Button>
            <a
              class="button small"
              href="https://vscode.dev/github/gntrees/lingua-tungga"
              target="_blank"
              rel="noopener"
              title="Open the repository in VS Code for the Web. Compile stays in this playground."
            >
              Open in VS Code Web
            </a>
          </div>
        </div>

        <div class="playground-grid">
          <div class="editor-panel">
            <div ref={host} class="editor-host" />
          </div>
          <div class="output-panel">
            <Tabs value={target()} onValueChange={(value) => value && setTarget(value)}>
              <TabsList aria-label="Output target">
                <TabsTab value="ts">TypeScript</TabsTab>
                <TabsTab value="py">Python</TabsTab>
                <TabsTab value="go">Go</TabsTab>
                <span class="playground-status" aria-live="polite">{status()}</span>
              </TabsList>
              <TabsPanel value="ts"><pre class="playground-code"><code>{outputFor("ts")}</code></pre></TabsPanel>
              <TabsPanel value="py"><pre class="playground-code"><code>{outputFor("py")}</code></pre></TabsPanel>
              <TabsPanel value="go"><pre class="playground-code"><code>{outputFor("go")}</code></pre></TabsPanel>
            </Tabs>
            <div class="diagnostics" aria-live="polite">
              <Show when={response()?.diagnostics?.length}>
                <For each={response()!.diagnostics}>
                  {(diagnostic) => (
                    <button type="button" class="diagnostic" onClick={() => jumpTo(diagnostic)}>
                      <span>{diagnostic.file}:{diagnostic.line}:{diagnostic.col}</span>
                      {diagnostic.message}
                    </button>
                  )}
                </For>
              </Show>
            </div>
          </div>
        </div>
      </div>
      <p class="playground-hint">
        <kbd>⌘↵</kbd> compile · <kbd>⌘S</kbd> share · imports between files work; external
        dependencies do not.
      </p>
    </div>
  );
}
