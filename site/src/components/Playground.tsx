import * as monaco from "monaco-editor/editor/editor.api";
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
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
import { registerLinguaTungga } from "../playground/textmate";

(self as unknown as { MonacoEnvironment: monaco.Environment }).MonacoEnvironment = {
  getWorker: () => new EditorWorker(),
};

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
  let editor: monaco.editor.IStandaloneCodeEditor | undefined;
  let worker: Worker | undefined;
  let requestId = 0;
  let compileTimer = 0;
  let saveTimer = 0;
  const models = new Map<string, monaco.editor.ITextModel>();

  function modelFor(path: string, source?: string) {
    let model = models.get(path);
    if (!model) {
      model = monaco.editor.createModel(
        source ?? files()[path] ?? "",
        "lingua-tungga",
        monaco.Uri.from({ scheme: "inmemory", path: `/${path}` }),
      );
      models.set(path, model);
    }
    return model;
  }

  function disposeModels() {
    for (const model of models.values()) model.dispose();
    models.clear();
  }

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
    const next = { ...files() };
    if (editor && active() in next) next[active()] = editor.getValue();
    setFiles(next);
    setStatus("compiling…");
    worker.postMessage({ id: ++requestId, files: next, entry: entry() });
  }

  function switchFile(path: string) {
    if (!editor || !(path in files())) return;
    setFiles((current) => ({ ...current, [active()]: editor!.getValue() }));
    setActive(path);
    editor.setModel(modelFor(path));
    editor.focus();
    scheduleCompile();
  }

  function addFile() {
    if (!editor) return;
    const name = window.prompt("New file name", "extra.lt")?.trim();
    if (!name) return;
    if (!/^[A-Za-z0-9_.-]+\.lt$/.test(name) || name in files()) {
      setStatus("file names must be new and end in .lt");
      return;
    }
    const next = { ...files(), [active()]: editor.getValue(), [name]: "\n" };
    setFiles(next);
    modelFor(name, next[name]);
    setActive(name);
    editor.setModel(modelFor(name));
    queueMicrotask(compileNow);
    scheduleSave();
  }

  function renameFile(path: string) {
    if (!editor) return;
    const name = window.prompt("File name", path)?.trim();
    if (!name || name === path) return;
    if (!/^[A-Za-z0-9_.-]+\.lt$/.test(name) || name in files()) {
      setStatus("file names must be new and end in .lt");
      return;
    }
    const source = path === active() ? editor.getValue() : files()[path];
    const next: Record<string, string> = {};
    for (const [key, value] of Object.entries(files())) next[key === path ? name : key] = value;
    next[name] = source;
    models.get(path)?.dispose();
    models.delete(path);
    setFiles(next);
    if (entry() === path) setEntry(name);
    if (active() === path) {
      setActive(name);
      const model = modelFor(name, source);
      editor.setModel(model);
    }
    scheduleCompile();
    scheduleSave();
  }

  function deleteFile() {
    if (!editor) return;
    const names = Object.keys(files());
    if (names.length === 1 || active() === entry()) {
      setStatus(names.length === 1 ? "one file is required" : "switch entry before deleting it");
      return;
    }
    if (!window.confirm(`Delete ${active()}?`)) return;
    const next = { ...files() };
    delete next[active()];
    models.get(active())?.dispose();
    models.delete(active());
    setFiles(next);
    const first = Object.keys(next)[0];
    setActive(first);
    editor.setModel(modelFor(first, next[first]));
    queueMicrotask(compileNow);
    scheduleSave();
  }

  function loadExample(id: string) {
    if (!editor) return;
    const example = examples().find((item) => item.id === id);
    if (!example) return;
    setExampleId(id);
    disposeModels();
    setFiles(example.files);
    const nextEntry = example.entry || Object.keys(example.files)[0];
    setEntry(nextEntry);
    setActive(nextEntry);
    for (const [path, source] of Object.entries(example.files)) modelFor(path, source);
    editor.setModel(modelFor(nextEntry));
    queueMicrotask(compileNow);
  }

  function share() {
    try {
      const next = editor
        ? { ...files(), [active()]: editor.getValue() }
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

  function applyMarkers(result: CompileResponse) {
    for (const model of models.values()) monaco.editor.setModelMarkers(model, "lingua-tungga", []);
    for (const diagnostic of result.diagnostics) {
      const model = models.get(diagnostic.file);
      if (!model) continue;
      const line = Math.max(1, Math.min(diagnostic.line || 1, model.getLineCount()));
      const column = Math.max(1, Math.min(diagnostic.col || 1, model.getLineMaxColumn(line)));
      const endLine = Math.max(line, Math.min(diagnostic.end_line || line, model.getLineCount()));
      const endColumn = Math.max(
        column,
        Math.min(diagnostic.end_col || column, model.getLineMaxColumn(endLine)),
      );
      monaco.editor.setModelMarkers(model, "lingua-tungga", [
        {
          startLineNumber: line,
          startColumn: column,
          endLineNumber: endLine,
          endColumn,
          message: diagnostic.message,
          severity: monaco.MarkerSeverity.Error,
        },
      ]);
    }
  }

  function jumpTo(diagnostic: Diagnostic) {
    if (!editor) return;
    if (diagnostic.file && diagnostic.file in files() && diagnostic.file !== active()) {
      switchFile(diagnostic.file);
    }
    const model = editor.getModel();
    if (!model) return;
    const line = Math.max(1, Math.min(diagnostic.line || 1, model.getLineCount()));
    const column = Math.max(1, Math.min(diagnostic.col || 1, model.getLineMaxColumn(line)));
    editor.revealPositionInCenter({ lineNumber: line, column });
    editor.setPosition({ lineNumber: line, column });
    editor.focus();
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
    let disposed = false;
    const init = async () => {
      try {
        await registerLinguaTungga();
      } catch (error) {
        console.error("lingua-tungga highlight", error);
        setStatus(`highlight failed: ${error}`);
      }
      if (disposed || !host) return;

      editor = monaco.editor.create(host, {
        theme: "lingua-dark",
        automaticLayout: true,
        fontFamily: "var(--mono)",
        fontSize: 13,
        lineHeight: 21,
        minimap: { enabled: false },
        scrollBeyondLastLine: false,
        smoothScrolling: true,
        renderLineHighlight: "all",
        tabSize: 2,
        insertSpaces: true,
        padding: { top: 12, bottom: 12 },
        fixedOverflowWidgets: true,
      });
      for (const [path, source] of Object.entries(files())) modelFor(path, source);
      editor.setModel(modelFor(active()));
      editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter, compileNow);
      editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, share);
      editor.onDidChangeModelContent(() => {
        if (!editor) return;
        setFiles((current) => ({ ...current, [active()]: editor!.getValue() }));
        scheduleCompile();
        scheduleSave();
      });

      worker = new Worker(new URL("../playground/worker.ts", import.meta.url), { type: "module" });
      worker.addEventListener("message", (event: MessageEvent) => {
        if (event.data.id !== requestId) return;
        if (event.data.error) {
          setStatus("compiler failed to load");
          const result: CompileResponse = {
            ok: false,
            diagnostics: [
              {
                file: "",
                line: 1,
                col: 1,
                end_line: 1,
                end_col: 1,
                message: event.data.error,
              },
            ],
            outputs: {},
          };
          setResponse(result);
          applyMarkers(result);
          return;
        }
        const result = JSON.parse(event.data.json) as CompileResponse;
        setResponse(result);
        applyMarkers(result);
        const count = result.diagnostics.length;
        setStatus(result.ok ? "compiled" : `${count} error${count === 1 ? "" : "s"}`);
      });
      worker.addEventListener("error", () => setStatus("compiler failed to load"));
      compileNow();

      fetch("/assets/playground/examples.json")
        .then((res) => (res.ok ? res.json() : []))
        .then((list) => setExamples(Array.isArray(list) ? list : []))
        .catch(() => setStatus("examples unavailable"));
    };
    void init();

    return () => {
      disposed = true;
      worker?.terminate();
      editor?.dispose();
      disposeModels();
    };
  });

  return (
    <div class="playground-page">
      <div class="playground-head">
        <div>
          <p class="eyebrow">Monaco + TextMate + WebAssembly</p>
          <h1>Compile it here.</h1>
          <p>
            The release compiler, built for the browser. The editor uses the same
            TextMate grammar as the VS Code extension; the compiler emits TypeScript,
            Python, and Go. Nothing is sent to a server.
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
