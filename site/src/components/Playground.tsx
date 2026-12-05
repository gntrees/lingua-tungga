import * as monaco from "monaco-editor/editor/editor.api";
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import "monaco-editor/languages/definitions/typescript/register";
import "monaco-editor/languages/definitions/python/register";
import "monaco-editor/languages/definitions/go/register";
import { For, Show, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Button } from "@ui-sdk/solid/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@ui-sdk/solid/select";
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

type TreeItem = {
  name: string;
  path: string;
  children: TreeItem[];
};

const TARGETS = ["ts", "py", "go"] as const;
const TARGET_LABEL: Record<string, string> = {
  ts: "TypeScript",
  py: "Python",
  go: "Go",
};

function buildTree(paths: string[]): TreeItem[] {
  const root: TreeItem = { name: "", path: "", children: [] };
  for (const path of paths) {
    const parts = path.split("/");
    let node = root;
    for (const [index, part] of parts.entries()) {
      let child = node.children.find((item) => item.name === part);
      if (!child) {
        child = {
          name: part,
          path: parts.slice(0, index + 1).join("/"),
          children: [],
        };
        node.children.push(child);
      }
      node = child;
    }
  }
  const sort = (items: TreeItem[]) => {
    items.sort((a, b) => {
      const aFolder = a.children.length > 0;
      const bFolder = b.children.length > 0;
      if (aFolder !== bFolder) return aFolder ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
    for (const item of items) sort(item.children);
    return items;
  };
  return sort(root.children);
}

function fileLanguage(path: string): string {
  if (path.endsWith(".ts")) return "typescript";
  if (path.endsWith(".py")) return "python";
  if (path.endsWith(".go")) return "go";
  return "plaintext";
}

function FileTree(props: {
  paths: string[];
  active: string;
  entry?: string;
  onPick: (path: string) => void;
  onRename?: (path: string) => void;
}) {
  const [closed, setClosed] = createSignal<Record<string, boolean>>({});
  const toggle = (path: string) => setClosed({ ...closed(), [path]: !closed()[path] });
  const render = (items: TreeItem[]): JSX.Element => (
    <For each={items}>
      {(item) =>
        item.children.length > 0 ? (
          <div class="tree-folder">
            <button
              type="button"
              class="tree-row tree-folder-row"
              aria-expanded={closed()[item.path] ? "false" : "true"}
              onClick={() => toggle(item.path)}
            >
              <span class="tree-caret">{closed()[item.path] ? "▸" : "▾"}</span>
              <span class="tree-name">{item.name}</span>
            </button>
            <Show when={!closed()[item.path]}>
              <div class="tree-children">{render(item.children)}</div>
            </Show>
          </div>
        ) : (
          <button
            type="button"
            class={"tree-row tree-file" + (props.active === item.path ? " active" : "")}
            title={item.path}
            onClick={() => props.onPick(item.path)}
            onDblClick={() => props.onRename?.(item.path)}
          >
            <span class={"tree-dot dot-" + (item.name.split(".").pop() ?? "")} />
            <span class="tree-name">{item.name}</span>
            <Show when={props.entry === item.path}>
              <span class="entry-mark">entry</span>
            </Show>
          </button>
        )
      }
    </For>
  );
  return (
    <div class="file-tree" role="tree">
      {render(buildTree(props.paths))}
    </div>
  );
}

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
  const [outputPath, setOutputPath] = createSignal<Record<string, string>>({});
  let host: HTMLDivElement | undefined;
  let outputHost: HTMLDivElement | undefined;
  let editor: monaco.editor.IStandaloneCodeEditor | undefined;
  let outputEditor: monaco.editor.IStandaloneCodeEditor | undefined;
  let worker: Worker | undefined;
  let requestId = 0;
  let compileTimer = 0;
  let saveTimer = 0;
  const models = new Map<string, monaco.editor.ITextModel>();
  const outputModels = new Map<string, monaco.editor.ITextModel>();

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
    outputEditor?.setModel(null);
    for (const model of outputModels.values()) model.dispose();
    outputModels.clear();
  }

  function outputFiles(which = target()) {
    return response()?.outputs?.[which] ?? [];
  }

  function outputRank(file: CompiledFile) {
    if (/(?:^|\/)(?:_lingua_rt|lt_runtime|runtime)\.(?:ts|py|go)$/.test(file.path)) return 2;
    if (/(?:^|\/)(?:src|gen)\//.test(file.path) && /\.(?:ts|py|go)$/.test(file.path)) {
      return /(?:^|\/)__init__\.py$/.test(file.path) || file.contents.trim() === "" ? 3 : 0;
    }
    return 1;
  }

  function preferredOutput(files: CompiledFile[]) {
    return [...files].sort((a, b) => outputRank(a) - outputRank(b) || a.path.localeCompare(b.path))[0]?.path;
  }

  function outputModelFor(which: string, file: CompiledFile) {
    const key = `${which}:${file.path}`;
    let model = outputModels.get(key);
    if (!model) {
      model = monaco.editor.createModel(
        file.contents,
        fileLanguage(file.path),
        monaco.Uri.from({ scheme: "output", path: `/${which}/${file.path}` }),
      );
      outputModels.set(key, model);
    } else if (model.getValue() !== file.contents) {
      model.setValue(file.contents);
    }
    return model;
  }

  function showOutputFiles(which: string, files: CompiledFile[], path: string | undefined) {
    if (!outputEditor) return;
    const file = files.find((item) => item.path === path);
    outputEditor.setModel(file ? outputModelFor(which, file) : null);
    requestAnimationFrame(() => outputEditor?.layout());
  }

  // `result` is passed in: a compile response arrives before the reactive
  // `response()` read is safe, so callers must not rely on the signal here.
  function syncOutput(result: CompileResponse | null, which: string) {
    const candidates = result?.outputs?.[which] ?? [];
    const map = outputPath();
    let path = map[which];
    if (!path || !candidates.some((file) => file.path === path)) {
      path = preferredOutput(candidates) ?? "";
    }
    if (path !== map[which]) setOutputPath({ ...map, [which]: path });
    showOutputFiles(which, candidates, path || undefined);
  }

  function selectOutput(which = target()) {
    syncOutput(response(), which);
  }

  function pickOutput(path: string) {
    setOutputPath({ ...outputPath(), [target()]: path });
    showOutputFiles(target(), outputFiles(target()), path);
  }

  // The signal update that records the picked output can lag the render that
  // mounts the tree; fall back to the preferred file so the selection is
  // highlighted on the first compile too.
  function activeOutputPath() {
    const files = outputFiles();
    const chosen = outputPath()[target()];
    if (chosen && files.some((file) => file.path === chosen)) return chosen;
    return preferredOutput(files) ?? "";
  }

  function switchTarget(which: string) {
    if (which === target()) return;
    setTarget(which);
    selectOutput(which);
    scheduleSave();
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
    setOutputPath({});
    setResponse(null);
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

  onSettled(() => {
    let disposed = false;
    const init = async () => {
      try {
        await registerLinguaTungga();
      } catch (error) {
        console.error("lingua-tungga highlight", error);
        setStatus(`highlight failed: ${error}`);
      }
      if (disposed || !host || !outputHost) return;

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
      outputEditor = monaco.editor.create(outputHost, {
        theme: "lingua-dark",
        automaticLayout: true,
        fontFamily: "var(--mono)",
        fontSize: 11.5,
        lineHeight: 19,
        minimap: { enabled: false },
        scrollBeyondLastLine: false,
        smoothScrolling: true,
        renderLineHighlight: "none",
        readOnly: true,
        domReadOnly: true,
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
          syncOutput(result, target());
          return;
        }
        const result = JSON.parse(event.data.json) as CompileResponse;
        setResponse(result);
        applyMarkers(result);
        syncOutput(result, target());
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
      disposeModels();
      editor?.dispose();
      outputEditor?.dispose();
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
            Python, and Go. Source files and every generated file open from their own
            tree, in an editor. Nothing is sent to a server.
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
          <div class="toolbar-file">
            <span class="toolbar-label">source</span>
            <span class="toolbar-path">{active()}</span>
            <Show when={entry() !== active()}>
              <span class="toolbar-note">entry: {entry()}</span>
            </Show>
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
            <div class="source-sidebar">
              <p class="panel-label">Files</p>
              <FileTree
                paths={Object.keys(files())}
                active={active()}
                entry={entry()}
                onPick={switchFile}
                onRename={renameFile}
              />
            </div>
            <div ref={host} class="editor-host" />
          </div>
          <div class="output-panel">
            <div class="output-toolbar">
              <div class="target-tabs" role="tablist" aria-label="Output target">
                <For each={TARGETS}>
                  {(which) => (
                    <button
                      type="button"
                      role="tab"
                      class={"target-tab" + (target() === which ? " active" : "")}
                      aria-selected={target() === which ? "true" : "false"}
                      onClick={() => switchTarget(which)}
                    >
                      {TARGET_LABEL[which]}
                    </button>
                  )}
                </For>
              </div>
              <span class="playground-status" aria-live="polite">{status()}</span>
            </div>
            <div class="output-body">
              <div class="output-sidebar">
                <p class="panel-label">Generated</p>
                <Show
                  when={outputFiles().length > 0}
                  fallback={
                    <p class="tree-empty">
                      {response() ? "No generated files for this target." : "Compile to see generated files."}
                    </p>
                  }
                >
                  <FileTree
                    paths={outputFiles().map((file) => file.path)}
                    active={activeOutputPath()}
                    onPick={pickOutput}
                  />
                </Show>
              </div>
              <div ref={outputHost} class="editor-host output-host" />
            </div>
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
