import * as monaco from "monaco-editor/editor/editor.api";
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import "monaco-editor/languages/definitions/typescript/register";
import "monaco-editor/languages/definitions/python/register";
import "monaco-editor/languages/definitions/go/register";
import { For, Show, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Button } from "@ui-sdk/solid/button";
import { registerLinguaTungga } from "../playground/textmate";
import {
  loadCorpus,
  type Corpus,
  type CorpusCase,
  type CorpusFeature,
} from "../playground/corpus";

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
  usage: Record<string, CompiledFile[]>;
  out: string;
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

function sourceLanguage(path: string): string {
  return path.endsWith(".lt") ? "lingua-tungga" : "plaintext";
}

const DEFAULT_MANIFEST = `[build]
out = "out"

[dependencies]
`;

const MANIFEST = "lt.toml";

function withManifest(files: Record<string, string>): Record<string, string> {
  return MANIFEST in files ? files : { ...files, [MANIFEST]: DEFAULT_MANIFEST };
}

function firstSource(files: Record<string, string>): string {
  return Object.keys(files).find((path) => path !== MANIFEST) ?? MANIFEST;
}

/// `deps/util/util.lt` is allowed so `[dependencies]` path entries can be
/// written in the playground; `..` and absolute paths are not.
function validSourceName(name: string): boolean {
  if (!name.endsWith(".lt") || name.startsWith("/") || name.includes("\\")) return false;
  return name.split("/").every((part) => part !== "" && part !== "." && part !== "..");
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

const defaultFiles = withManifest({ "main.lt": defaultSource });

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
          files: withManifest(state.files),
          entry: state.files[state.entry] ? state.entry : firstSource(state.files),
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
          files: withManifest(state.files),
          entry: state.files[state.entry] ? state.entry : firstSource(state.files),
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

function statusOf(item: CorpusCase | undefined, which: string) {
  if (!item) return "";
  if (item.kind === "diagnostic") return item.status.diag ?? "diagnostic";
  return item.status[which] ?? "not-run";
}

export default function Playground() {
  const initial = readInitial();
  const params = new URLSearchParams(location.search);
  const requestedTarget = params.get("target");
  const startTarget =
    requestedTarget && (TARGETS as readonly string[]).includes(requestedTarget)
      ? requestedTarget
      : (initial?.target ?? "ts");
  const [files, setFiles] = createSignal<Record<string, string>>(initial?.files ?? defaultFiles);
  const [entry, setEntry] = createSignal(initial?.entry ?? "main.lt");
  const [active, setActive] = createSignal(initial?.entry ?? "main.lt");
  const [target, setTarget] = createSignal(startTarget);
  const [corpus, setCorpus] = createSignal<Corpus | null>(null);
  const [caseId, setCaseId] = createSignal("");
  const [query, setQuery] = createSignal("");
  const [response, setResponse] = createSignal<CompileResponse | null>(null);
  // Last successful response: a broken edit must not blank the output that
  // already explained the API.
  const [lastGood, setLastGood] = createSignal<CompileResponse | null>(null);
  const [status, setStatus] = createSignal("loading compiler…");
  const [outputPath, setOutputPath] = createSignal<Record<string, string>>({});
  const [view, setView] = createSignal<"usage" | "package">("usage");
  let host: HTMLDivElement | undefined;
  let outputHost: HTMLDivElement | undefined;
  let searchHost: HTMLInputElement | undefined;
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
        sourceLanguage(path),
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

  function selectedCase() {
    return corpus()?.cases.find((item) => item.id === caseId());
  }

  function visibleFeatures() {
    const all = corpus();
    if (!all) return [];
    const needle = query().trim().toLowerCase();
    const byId = new Map(all.cases.map((item) => [item.id, item]));
    const groups: Array<CorpusFeature & { items: CorpusCase[] }> = [];
    for (const feature of all.features) {
      const items = feature.cases
        .map((id) => byId.get(id))
        .filter((item): item is CorpusCase => item !== undefined)
        .filter((item) => {
          if (!needle) return true;
          return [item.id, item.title, item.why, item.feature].some((value) =>
            value.toLowerCase().includes(needle),
          );
        });
      if (items.length) groups.push({ ...feature, items });
    }
    return groups;
  }

  function currentResult() {
    const result = response();
    return result?.ok ? result : lastGood();
  }

  function viewFiles(which = target(), kind = view()) {
    return currentResult()?.[kind === "usage" ? "usage" : "outputs"]?.[which] ?? [];
  }

  function outputFiles(which = target()) {
    return viewFiles(which);
  }

  function outputKey(which = target()) {
    return `${view()}:${which}`;
  }

  function displayPath(which: string, path: string) {
    return `${currentResult()?.out || "out"}/${which}/${path}`;
  }

  function rawPath(which: string, display: string) {
    const prefix = `${currentResult()?.out || "out"}/${which}/`;
    return display.startsWith(prefix) ? display.slice(prefix.length) : display;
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

  function outputModelFor(which: string, kind: string, file: CompiledFile) {
    const key = `${kind}:${which}:${file.path}`;
    let model = outputModels.get(key);
    if (!model) {
      model = monaco.editor.createModel(
        file.contents,
        fileLanguage(file.path),
        monaco.Uri.from({ scheme: "output", path: `/${kind}/${which}/${file.path}` }),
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
    outputEditor.setModel(file ? outputModelFor(which, view(), file) : null);
    requestAnimationFrame(() => outputEditor?.layout());
  }

  // `result` is passed in: a compile response arrives before the reactive
  // `response()` read is safe, so callers must not rely on the signal here.
  function syncOutput(result: CompileResponse | null, which: string) {
    const base = result?.ok ? result : lastGood();
    const candidates = base?.[view() === "usage" ? "usage" : "outputs"]?.[which] ?? [];
    const key = outputKey(which);
    const map = outputPath();
    let path = map[key];
    if (!path || !candidates.some((file) => file.path === path)) {
      path = preferredOutput(candidates) ?? "";
    }
    if (path !== map[key]) setOutputPath({ ...map, [key]: path });
    showOutputFiles(which, candidates, path || undefined);
  }

  function selectOutput(which = target()) {
    syncOutput(response(), which);
  }

  function pickOutput(display: string) {
    const path = rawPath(target(), display);
    setOutputPath({ ...outputPath(), [outputKey()]: path });
    showOutputFiles(target(), outputFiles(target()), path);
  }

  function switchView(kind: "usage" | "package") {
    if (kind === view()) return;
    setView(kind);
    syncOutput(response(), target());
  }

  // The signal update that records the picked output can lag the render that
  // mounts the tree; fall back to the preferred file so the selection is
  // highlighted on the first compile too.
  function activeOutputPath() {
    const files = outputFiles();
    const chosen = outputPath()[outputKey()];
    if (chosen && files.some((file) => file.path === chosen)) return chosen;
    return preferredOutput(files) ?? "";
  }

  function syncQuery(caseValue = caseId(), targetValue = target()) {
    const next = new URLSearchParams();
    if (caseValue) next.set("case", caseValue);
    if (targetValue) next.set("target", targetValue);
    const suffix = next.toString();
    window.history.replaceState(null, "", `${location.pathname}${suffix ? `?${suffix}` : ""}`);
  }

  function switchTarget(which: string) {
    if (which === target()) return;
    setTarget(which);
    selectOutput(which);
    syncQuery(caseId(), which);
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
    if (!validSourceName(name) || name in files()) {
      setStatus("file names must be new .lt paths without `..`");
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
    if (path === MANIFEST) {
      setStatus("lt.toml is the project manifest and keeps its name");
      return;
    }
    const name = window.prompt("File name", path)?.trim();
    if (!name || name === path) return;
    if (!validSourceName(name) || name in files()) {
      setStatus("file names must be new .lt paths without `..`");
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
    if (active() === MANIFEST) {
      setStatus("the manifest is always present");
      return;
    }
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

  function selectCase(id: string, source = corpus()) {
    const item = source?.cases.find((entry) => entry.id === id);
    if (!item) return;
    setCaseId(id);
    disposeModels();
    const caseFiles = withManifest(item.files);
    setFiles(caseFiles);
    setOutputPath({});
    setResponse(null);
    setLastGood(null);
    setView("usage");
    const nextEntry = caseFiles[item.entry] ? item.entry : firstSource(caseFiles);
    setEntry(nextEntry);
    setActive(nextEntry);
    for (const [path, source] of Object.entries(caseFiles)) modelFor(path, source);
    if (editor) {
      editor.setModel(modelFor(nextEntry));
      queueMicrotask(compileNow);
    }
    syncQuery(id);
  }

  function share() {
    try {
      const next = editor
        ? { ...files(), [active()]: editor.getValue() }
        : files();
      setFiles(next);
      const encoded = encodeState(next, entry(), target());
      window.history.replaceState(null, "", `${location.pathname}#${encoded}`);
      const url = `${location.origin}${location.pathname}#${encoded}`;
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

    const focusSearch = (event: KeyboardEvent) => {
      if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey) return;
      const tag = (event.target as HTMLElement | null)?.tagName ?? "";
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
      event.preventDefault();
      searchHost?.focus();
    };
    window.addEventListener("keydown", focusSearch);

    const loadCases = async () => {
      try {
        const value = await loadCorpus();
        setCorpus(value);
        const wanted = params.get("case");
        if (wanted && value.cases.some((item) => item.id === wanted)) {
          selectCase(wanted, value);
          return;
        }
        if (initial) return;
        const fallback =
          value.cases.find((item) => item.kind === "run")?.id ?? value.cases[0]?.id ?? "";
        if (fallback) selectCase(fallback, value);
      } catch (error) {
        setStatus(`cases unavailable: ${error}`);
      }
    };
    void loadCases();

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
            usage: {},
            out: "out",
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
        if (result.ok) setLastGood(result);
        setResponse(result);
        applyMarkers(result);
        syncOutput(result, target());
        const count = result.diagnostics.length;
        setStatus(result.ok ? "compiled" : `${count} error${count === 1 ? "" : "s"}`);
      });
      worker.addEventListener("error", () => setStatus("compiler failed to load"));
      compileNow();
    };
    void init();

    return () => {
      disposed = true;
      window.removeEventListener("keydown", focusSearch);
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
            The release compiler, built for the browser. Every case below comes from the
            repository's playground corpus: pick one to load its sources, compile it with
            the same WebAssembly build the site ships, and compare the generated
            TypeScript, Python, and Go with the output recorded by the nightly suite.
          </p>
        </div>
        <div class="playground-actions">
          <Button class="button primary" onClick={compileNow}>
            Compile
          </Button>
        </div>
      </div>

      <Show when={corpus()}>
        <p class="playground-meta">
          <span>
            {corpus()!.cases.filter((item) => item.kind === "run").length} cases ·{" "}
            {corpus()!.cases.filter((item) => item.kind === "diagnostic").length} diagnostics ·{" "}
            {corpus()!.features.length} features
          </span>
          <Show when={corpus()!.git?.commit}>
            <span>
              commit {corpus()!.git!.commit}
              {corpus()!.git!.dirty ? " (dirty)" : ""}
            </span>
          </Show>
          <Show when={corpus()!.generated_at}>
            <span>recorded {corpus()!.generated_at}</span>
          </Show>
          <For each={Object.entries(corpus()!.targets ?? {})}>
            {([name, evidence]) => (
              <span>
                {name.toUpperCase()} {evidence.passed ?? 0}/{evidence.cases ?? 0}
                <Show when={evidence.conformance}>
                  {" "}· {evidence.conformance_passed ?? 0}/{evidence.conformance} conformance
                </Show>
              </span>
            )}
          </For>
          <Show when={corpus()!.stale}>
            <span class="playground-stale">evidence stale — run scripts/playground.sh</span>
          </Show>
        </p>
      </Show>

      <div class="playground-shell">
        <div class="playground-grid">
          <aside class="catalog-panel" aria-label="Playground cases">
            <input
              ref={searchHost}
              class="catalog-search"
              type="search"
              placeholder="Search cases… (press /)"
              value={query()}
              onInput={(event) => setQuery(event.currentTarget.value)}
            />
            <Show
              when={corpus()}
              fallback={<p class="tree-empty">loading cases…</p>}
            >
              <For each={visibleFeatures()}>
                {(feature) => (
                  <details class="catalog-group" open>
                    <summary>
                      <span class="catalog-title">{feature.title}</span>
                      <span class="catalog-spec">{feature.spec}</span>
                    </summary>
                    <For each={feature.items}>
                      {(item) => (
                        <button
                          type="button"
                          class={"catalog-case" + (caseId() === item.id ? " active" : "")}
                          title={item.why || item.id}
                          onClick={() => selectCase(item.id)}
                        >
                          <span class="case-dots">
                            <Show
                              when={item.kind !== "diagnostic"}
                              fallback={<span class="case-dot diag" title="diagnostic" />}
                            >
                              <For each={TARGETS}>
                                {(which) => (
                                  <span
                                    class={"case-dot " + statusOf(item, which)}
                                    title={`${which}: ${statusOf(item, which)}`}
                                  />
                                )}
                              </For>
                            </Show>
                          </span>
                          <span class="case-name">{item.title}</span>
                        </button>
                      )}
                    </For>
                  </details>
                )}
              </For>
              <Show when={!visibleFeatures().length}>
                <p class="tree-empty">No case matches that search.</p>
              </Show>
            </Show>
          </aside>

          <div class="playground-main">
            <div class="playground-toolbar">
              <div class="toolbar-file">
                <span class="toolbar-label">case</span>
                <span class="toolbar-path">{selectedCase()?.title ?? active()}</span>
                <Show when={selectedCase()}>
                  <span class="toolbar-note">{selectedCase()!.id}</span>
                </Show>
                <Show when={entry() !== active()}>
                  <span class="toolbar-note">entry: {entry()}</span>
                </Show>
              </div>
              <div class="file-actions">
                <Button class="button small" onClick={addFile}>New file</Button>
                <Button
                  class="button small"
                  onClick={() => {
                    if (active() === MANIFEST) {
                      setStatus("lt.toml cannot be the entry");
                      return;
                    }
                    setEntry(active());
                    queueMicrotask(compileNow);
                  }}
                >
                  Set entry
                </Button>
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

            <Show when={selectedCase()}>
              <div class="case-note">
                <span class="case-note-id">{selectedCase()!.spec || "spec"}</span>
                <Show when={selectedCase()!.why}>
                  <span>{selectedCase()!.why}</span>
                </Show>
              </div>
            </Show>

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
                <div class="view-tabs" role="tablist" aria-label="Output view">
                  <button
                    type="button"
                    role="tab"
                    class={"view-tab" + (view() === "usage" ? " active" : "")}
                    aria-selected={view() === "usage" ? "true" : "false"}
                    title="How to call the exported functions and values from this target"
                    onClick={() => switchView("usage")}
                  >
                    Usage
                  </button>
                  <button
                    type="button"
                    role="tab"
                    class={"view-tab" + (view() === "package" ? " active" : "")}
                    aria-selected={view() === "package" ? "true" : "false"}
                    title="The generated package, including its runtime"
                    onClick={() => switchView("package")}
                  >
                    Package
                  </button>
                </div>
                <span class="playground-status" aria-live="polite">{status()}</span>
              </div>
              <div class="output-body">
                <div class="output-sidebar">
                  <p class="panel-label">
                    {view() === "usage" ? "Usage" : "Generated"}
                    <Show when={response() && !response()!.ok && lastGood()}>
                      <span class="stale-output">last successful build</span>
                    </Show>
                  </p>
                  <Show
                    when={outputFiles().length > 0}
                    fallback={
                      <p class="tree-empty">
                        {!response()
                          ? "Compile to see this view."
                          : view() === "usage"
                            ? "No usage example for this target — examples are derived from `test` blocks."
                            : "No generated files for this target."}
                      </p>
                    }
                  >
                    <FileTree
                      paths={outputFiles().map((file) => displayPath(target(), file.path))}
                      active={activeOutputPath() ? displayPath(target(), activeOutputPath()) : ""}
                      onPick={pickOutput}
                    />
                  </Show>
                </div>
                <div ref={outputHost} class="editor-host output-host" />
              </div>
              <Show when={selectedCase()}>
                <div class="recorded" aria-live="polite">
                  <div class="recorded-head">
                    <span class="panel-label">Recorded · {TARGET_LABEL[target()] ?? target()}</span>
                    <span class={"recorded-status " + statusOf(selectedCase(), target())}>
                      {statusOf(selectedCase(), target())}
                    </span>
                  </div>
                  <Show
                    when={selectedCase()!.diagnostic}
                    fallback={
                      <Show
                        when={(selectedCase()?.stdout?.[target()] ?? []).length}
                        fallback={
                          <p class="tree-empty">
                            No recorded stdout for this target; recorded output covers
                            TypeScript, Python, and Go.
                          </p>
                        }
                      >
                        <pre class="recorded-lines">
                          {(selectedCase()?.stdout?.[target()] ?? []).join("\n")}
                        </pre>
                      </Show>
                    }
                  >
                    <p class="recorded-diagnostic">{selectedCase()!.diagnostic}</p>
                  </Show>
                </div>
              </Show>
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
      </div>
      <p class="playground-hint">
        <kbd>/</kbd> search · <kbd>⌘↵</kbd> compile · <kbd>⌘S</kbd> share · <code>lt.toml</code>{" "}
        sets <code>[build] out</code>; <code>[dependencies]</code> resolves{" "}
        <code>path</code> entries from these files, not <code>git</code>.
      </p>
    </div>
  );
}
