import * as monaco from "monaco-editor/editor/editor.api";
import EditorWorker from "monaco-editor/editor/editor.worker?worker";
import "monaco-editor/languages/definitions/typescript/register";
import "monaco-editor/languages/definitions/python/register";
import "monaco-editor/languages/definitions/go/register";
import "monaco-editor/languages/definitions/cpp/register";
import "monaco-editor/languages/definitions/rust/register";
import "monaco-editor/languages/definitions/ini/register";
import "monaco-editor/languages/features/json/register";
import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { TreeItemData } from "@ui-sdk/solid/tree";
import { Alert, AlertAction, AlertDescription, AlertTitle } from "~/components/ui/alert";
import { Badge } from "~/components/ui/badge";
import { Button } from "~/components/ui/button";
import { Card, CardTitle } from "~/components/ui/card";
import {
  CodeBlock,
  CodeBlockActions,
  CodeBlockContent,
  CodeBlockCopyButton,
  CodeBlockHeader,
  CodeBlockTitle,
} from "~/components/ui/code-block";
import { InputGroup, InputGroupAddon, InputGroupInput } from "~/components/ui/input-group";
import { Kbd } from "~/components/ui/kbd";
import { Spinner } from "~/components/ui/spinner";
import { ToggleGroup, ToggleGroupItem } from "~/components/ui/toggle-group";
import {
  Tree,
  TreeGroup,
  TreeItem,
  TreeItemIndicator,
  TreeItemLabel,
} from "~/components/ui/tree";
import { cn } from "~/lib/utils";
import { FileTree } from "./file-tree";
import { registerLinguaTungga } from "../playground/textmate";
import {
  loadCorpus,
  type Corpus,
  type CorpusCase,
  type CorpusChapter,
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

const TARGETS = ["ts", "py", "go", "c", "rs"] as const;
const TARGET_LABEL: Record<string, string> = {
  ts: "TypeScript",
  py: "Python",
  go: "Go",
  c: "C",
  rs: "Rust",
};

function fileLanguage(path: string): string {
  const name = path.split("/").pop() ?? "";
  if (name === "Makefile") return "plaintext";
  if (path.endsWith(".ts")) return "typescript";
  if (path.endsWith(".py")) return "python";
  if (path.endsWith(".go")) return "go";
  if (path.endsWith(".c") || path.endsWith(".h")) return "c";
  if (path.endsWith(".rs")) return "rust";
  if (path.endsWith(".json")) return "json";
  if (path.endsWith(".toml")) return "ini";
  return "plaintext";
}

function sourceLanguage(path: string): string {
  if (path.endsWith(".lt")) return "lingua-tungga";
  return fileLanguage(path);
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

function branchValues(items: TreeItemData[]): string[] {
  const values: string[] = [];
  for (const item of items) {
    if (item.children !== undefined) {
      values.push(item.value);
      values.push(...branchValues(item.children));
    }
  }
  return values;
}

type Lesson = { number: number; item: CorpusCase };

type TutorialChapter = { id: string; title: string; intro: string; lessons: Lesson[] };

function orderedChapters(corpus: Corpus): CorpusChapter[] {
  if (corpus.curriculum?.length) return corpus.curriculum;
  // A corpus from before curriculum.toml existed: group features by section.
  const chapters: CorpusChapter[] = [];
  const byGroup = new Map<string, CorpusChapter>();
  for (const feature of corpus.features) {
    let chapter = byGroup.get(feature.group);
    if (!chapter) {
      const title =
        feature.group === "basic"
          ? "Basic"
          : feature.group === "advanced"
            ? "Advanced"
            : "Debugging";
      chapter = { id: feature.group, title, intro: "", cases: [] };
      byGroup.set(feature.group, chapter);
      chapters.push(chapter);
    }
    for (const id of feature.cases) {
      if (!chapter.cases.includes(id)) chapter.cases.push(id);
    }
  }
  return chapters;
}

function tutorialChapters(corpus: Corpus): TutorialChapter[] {
  const byId = new Map(corpus.cases.map((item) => [item.id, item]));
  let number = 0;
  const chapters: TutorialChapter[] = [];
  for (const chapter of orderedChapters(corpus)) {
    const lessons: Lesson[] = [];
    for (const id of chapter.cases) {
      const item = byId.get(id);
      if (!item) continue;
      number += 1;
      lessons.push({ number, item });
    }
    if (lessons.length) {
      chapters.push({
        id: chapter.id,
        title: chapter.title,
        intro: chapter.intro ?? "",
        lessons,
      });
    }
  }
  return chapters;
}

function caseTreeData(chapters: TutorialChapter[]): TreeItemData[] {
  return chapters.map((chapter) => ({
    value: `chapter:${chapter.id}`,
    label: chapter.title,
    children: chapter.lessons.map((lesson) => ({
      value: lesson.item.id,
      label: `${lesson.number}. ${lesson.item.title}`,
    })),
  }));
}

function CaseItems(props: {
  chapters: TutorialChapter[];
  visited: Set<string>;
}) {
  return (
    <For each={props.chapters}>
      {(chapter) => (
        <TreeItem value={`chapter:${chapter.id}`} branch>
          <TreeItemLabel
            title={chapter.intro || chapter.title}
            class="pe-1 ps-[calc(var(--tree-level)*0.62rem+0.1rem)] text-xs font-semibold"
          >
            <TreeItemIndicator />
            <span class="truncate">{chapter.title}</span>
            <span class="ml-auto font-mono text-[10px] text-muted-foreground/70">
              {chapter.lessons.length}
            </span>
          </TreeItemLabel>
          <TreeGroup>
            <For each={chapter.lessons}>
              {(lesson) => (
                <TreeItem value={lesson.item.id}>
                  <TreeItemLabel
                    title={lesson.item.why || lesson.item.id}
                    class="pe-1 ps-[calc(var(--tree-level)*0.62rem+0.1rem)] text-xs"
                  >
                    <TreeItemIndicator />
                    <span class="w-5 shrink-0 font-mono text-[10px] text-muted-foreground">
                      {String(lesson.number).padStart(2, "0")}
                    </span>
                    <span
                      class={cn(
                        "truncate",
                        props.visited.has(lesson.item.id) && "text-muted-foreground",
                      )}
                    >
                      {lesson.item.title}
                    </span>
                    <Show when={props.visited.has(lesson.item.id)}>
                      <svg
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2.5"
                        aria-label="visited"
                        class="ms-auto size-3 shrink-0 text-emerald-500"
                      >
                        <path d="m5 13 4 4L19 7" />
                      </svg>
                    </Show>
                  </TreeItemLabel>
                </TreeItem>
              )}
            </For>
          </TreeGroup>
        </TreeItem>
      )}
    </For>
  );
}

function CaseTree(props: {
  chapters: TutorialChapter[];
  active: string;
  visited: Set<string>;
  onPick: (id: string) => void;
}) {
  const data = createMemo(() => caseTreeData(props.chapters));
  const caseIds = createMemo(
    () => new Set(props.chapters.flatMap((chapter) => chapter.lessons.map((lesson) => lesson.item.id))),
  );
  const [expanded, setExpanded] = createSignal<string[]>([]);
  createEffect(() => data(), (value) => { setExpanded(branchValues(value)); });
  return (
    <Tree
      aria-label="Playground lessons"
      items={data()}
      value={props.active || null}
      onValueChange={(value) => {
        if (typeof value === "string" && caseIds().has(value)) props.onPick(value);
      }}
      expanded={expanded()}
      onExpandedChange={(next) => setExpanded(next)}
      class="w-full min-w-0 px-1 py-1"
    >
      <CaseItems chapters={props.chapters} visited={props.visited} />
    </Tree>
  );
}

const defaultSource = `playground :: package {
  export answer :: () -> Int {
    42
  }

  answers :: test {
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
          target: (TARGETS as readonly string[]).includes(state.target) ? state.target : "ts",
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
          target: (TARGETS as readonly string[]).includes(state.target) ? state.target : "ts",
        };
      }
    }
  } catch {
    /* ignore */
  }
  return null;
}

function readVisited(): string[] {
  try {
    const raw = localStorage.getItem("lt-playground-visited-v1");
    if (raw) {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        return parsed.filter((value): value is string => typeof value === "string");
      }
    }
  } catch {
    /* ignore */
  }
  return [];
}

function statusOf(item: CorpusCase | undefined, which: string) {
  if (!item) return "";
  if (item.kind === "diagnostic") return item.status.diag ?? "diagnostic";
  return item.status[which] ?? "not-run";
}

export default function Playground(props: { embedded?: boolean } = {}) {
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
  const [visited, setVisited] = createSignal<Set<string>>(new Set(readVisited()));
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

  function recordedStdout() {
    return (selectedCase()?.stdout?.[target()] ?? []).join("\n");
  }

  const chapters = createMemo(() => {
    const all = corpus();
    return all ? tutorialChapters(all) : [];
  });

  const totalLessons = createMemo(() =>
    chapters().reduce((sum, chapter) => sum + chapter.lessons.length, 0),
  );

  const visitedCount = createMemo(() =>
    chapters().reduce(
      (sum, chapter) =>
        sum + chapter.lessons.filter((lesson) => visited().has(lesson.item.id)).length,
      0,
    ),
  );

  function flatLessons() {
    return chapters().flatMap((chapter) => chapter.lessons);
  }

  function visibleChapters(): TutorialChapter[] {
    const needle = query().trim().toLowerCase();
    const all = chapters();
    if (!needle) return all;
    return all
      .map((chapter) => ({
        ...chapter,
        lessons: chapter.lessons.filter(({ item }) =>
          [item.id, item.title, item.why, item.try ?? "", item.feature].some((value) =>
            value.toLowerCase().includes(needle),
          ),
        ),
      }))
      .filter((chapter) => chapter.lessons.length > 0);
  }

  function currentLesson() {
    const id = caseId();
    return flatLessons().find((lesson) => lesson.item.id === id);
  }

  function currentChapter() {
    const id = caseId();
    return chapters().find((chapter) =>
      chapter.lessons.some((lesson) => lesson.item.id === id),
    );
  }

  function neighbourLesson(offset: number) {
    const lessons = flatLessons();
    const index = lessons.findIndex((lesson) => lesson.item.id === caseId());
    if (index < 0) return undefined;
    return lessons[index + offset];
  }

  function markVisited(id: string) {
    setVisited((current) => {
      if (current.has(id)) return current;
      const next = new Set(current);
      next.add(id);
      try {
        localStorage.setItem("lt-playground-visited-v1", JSON.stringify([...next]));
      } catch {
        /* ignore */
      }
      return next;
    });
  }

  function resetCase() {
    const id = caseId();
    if (id) selectCase(id);
  }

  function currentResult() {
    const result = response();
    return result?.ok ? result : lastGood();
  }

  function outputFiles(which = target()) {
    const base = currentResult();
    return [...(base?.usage?.[which] ?? []), ...(base?.outputs?.[which] ?? [])];
  }

  // Usage programs are examples, not build output: show them under their own
  // root so `[build] out` never claims them.
  function displayRoot(which: string, path: string) {
    return isUsage(path)
      ? `usage/${which}`
      : `${currentResult()?.out || "out"}/${which}`;
  }

  function displayPath(which: string, path: string) {
    return `${displayRoot(which, path)}/${path}`;
  }

  function rawPath(which: string, display: string) {
    const prefixes = [`usage/${which}/`, `${currentResult()?.out || "out"}/${which}/`];
    const prefix = prefixes.find((candidate) => display.startsWith(candidate));
    return prefix ? display.slice(prefix.length) : display;
  }

  function isUsage(path: string) {
    return /\.usage\.(?:ts|c|rs)$/.test(path) || /(?:^|\/)(?:usage|examples)\//.test(path);
  }

  function outputRank(file: CompiledFile) {
    if (isUsage(file.path)) return 0;
    if (
      /(?:^|\/)(?:_lingua_rt|lt_runtime|lt)\//.test(file.path) ||
      /(?:^|\/)(?:lt_runtime\.c|lt_[a-z]+\.(?:h|c)|runtime\.(?:ts|py|go))$/.test(file.path)
    ) {
      return 3;
    }
    if (/(?:^|\/)(?:src|gen)\//.test(file.path) && /\.(?:ts|py|go|c|h|rs)$/.test(file.path)) {
      return /(?:^|\/)__init__\.py$/.test(file.path) || file.contents.trim() === "" ? 4 : 1;
    }
    return 2;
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
    const base = result?.ok ? result : lastGood();
    const candidates = [
      ...(base?.usage?.[which] ?? []),
      ...(base?.outputs?.[which] ?? []),
    ];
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

  function pickOutput(display: string) {
    const path = rawPath(target(), display);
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

  function selectCase(id: string, source = corpus()) {
    const item = source?.cases.find((entry) => entry.id === id);
    if (!item) return;
    setCaseId(id);
    markVisited(id);
    disposeModels();
    const caseFiles = withManifest(item.files);
    setFiles(caseFiles);
    setOutputPath({});
    setResponse(null);
    setLastGood(null);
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
        const firstLesson = tutorialChapters(value).flatMap((chapter) => chapter.lessons)[0]?.item.id;
        const fallback =
          firstLesson ?? value.cases.find((item) => item.kind === "run")?.id ?? value.cases[0]?.id ?? "";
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
    <div
      class={cn(
        "mx-auto w-full max-w-[1600px] px-4 py-6 sm:px-6 lg:px-8",
        props.embedded && "pb-12 pt-4",
      )}
    >
      <div class="mb-4 flex flex-wrap items-end justify-between gap-4">
        <Show when={!props.embedded}>
          <div>
            <Badge variant="outline" class="mb-3 font-mono text-[10px]">
              Monaco + TextMate + WebAssembly
            </Badge>
            <h1 class="text-3xl font-semibold tracking-tight sm:text-4xl">Compile it here.</h1>
            <p class="mt-2 max-w-3xl text-sm leading-relaxed text-muted-foreground">
              The release compiler, built for the browser. Follow the lessons in order: each
              one loads its sources from the repository's playground corpus, compiles with the
              same WebAssembly build the site ships, and shows the generated call example next
              to the full package for TypeScript, Python, Go, C, or Rust.
            </p>
          </div>
        </Show>
        <Show when={props.embedded}>
          <p class="text-xs text-muted-foreground">
            Edits compile automatically. Press <Kbd>⌘↵</Kbd> to run now.
          </p>
        </Show>
        <div class="flex shrink-0 items-center gap-2">
          <Button onClick={compileNow}>
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
              <path d="m6 4 14 8-14 8Z" />
            </svg>
            Compile
          </Button>
        </div>
      </div>

      <Show when={corpus()}>
        <div class="mb-4 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
          <Badge variant="secondary">
            {corpus()!.cases.filter((item) => item.kind === "run").length} cases
          </Badge>
          <Badge variant="secondary">
            {corpus()!.cases.filter((item) => item.kind === "diagnostic").length} diagnostics
          </Badge>
          <Badge variant="secondary">{corpus()!.features.length} features</Badge>
          <Show when={corpus()!.git?.commit}>
            <Badge variant="outline" class="font-mono">
              commit {corpus()!.git!.commit}
              {corpus()!.git!.dirty ? " (dirty)" : ""}
            </Badge>
          </Show>
          <Show when={corpus()!.generated_at}>
            <Badge variant="outline" class="font-mono">
              recorded {corpus()!.generated_at}
            </Badge>
          </Show>
          <For each={Object.entries(corpus()!.targets ?? {})}>
            {([name, evidence]) => (
              <Badge variant="outline" class="font-mono">
                {name.toUpperCase()} {evidence.passed ?? 0}/{evidence.cases ?? 0}
                <Show when={evidence.conformance}>
                  {" "}· {evidence.conformance_passed ?? 0}/{evidence.conformance} conformance
                </Show>
              </Badge>
            )}
          </For>
          <Show when={corpus()!.stale}>
            <Badge variant="destructive">evidence stale — run ./scripts/playground.sh --refresh</Badge>
          </Show>
        </div>
      </Show>

      <div class="grid items-start gap-4 lg:grid-cols-[280px_minmax(0,1fr)] xl:grid-cols-[310px_minmax(0,1fr)]">
        <Card class="gap-0 overflow-hidden p-0! max-h-[420px] lg:sticky lg:top-20 lg:max-h-none lg:h-[calc(100svh-7rem)]">
          <div class="border-b p-3">
            <div class="mb-2 flex items-center justify-between gap-2">
              <CardTitle class="text-sm">Tutorial</CardTitle>
              <Badge variant="secondary" class="font-mono text-[10px]">
                {visitedCount()}/{totalLessons()} visited
              </Badge>
            </div>
            <InputGroup>
              <InputGroupAddon>
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                  <circle cx="11" cy="11" r="7" />
                  <path d="m20 20-3.5-3.5" />
                </svg>
              </InputGroupAddon>
              <InputGroupInput
                ref={(element) => {
                  searchHost = element;
                }}
                type="search"
                aria-label="Search lessons"
                placeholder="Search lessons…"
                value={query()}
                onInput={(event) => setQuery(event.currentTarget.value)}
              />
              <InputGroupAddon align="inline-end">
                <Kbd>/</Kbd>
              </InputGroupAddon>
            </InputGroup>
          </div>
          <div class="min-h-0 flex-1 overflow-y-auto p-2">
            <Show
              when={corpus()}
              fallback={
                <div class="flex items-center gap-2 p-2 text-xs text-muted-foreground">
                  <Spinner class="size-3" />
                  loading lessons…
                </div>
              }
            >
              <CaseTree
                chapters={visibleChapters()}
                active={caseId()}
                visited={visited()}
                onPick={selectCase}
              />
              <Show when={!visibleChapters().length}>
                <p class="p-2 text-xs text-muted-foreground">No lesson matches that search.</p>
              </Show>
            </Show>
          </div>
        </Card>

        <div class="flex min-w-0 flex-col gap-4">
          <div class="flex flex-wrap items-center gap-2 rounded-xl border bg-card px-3 py-2 text-xs">
            <Badge variant="outline" class="font-mono text-[10px] uppercase">
              {currentLesson() ? `lesson ${currentLesson()!.number}/${totalLessons()}` : "case"}
            </Badge>
            <span class="truncate font-mono text-xs font-medium">{selectedCase()?.title ?? active()}</span>
            <Show when={selectedCase()}>
              <span class="font-mono text-[10px] text-muted-foreground">{selectedCase()!.id}</span>
            </Show>
            <Show when={entry() !== active()}>
              <span class="text-[10px] text-muted-foreground">entry: {entry()}</span>
            </Show>
            <div class="ml-auto flex shrink-0 items-center gap-1">
              <Button
                variant="ghost"
                size="xs"
                class="h-6 px-2 text-xs"
                disabled={!neighbourLesson(-1)}
                onClick={() => {
                  const previous = neighbourLesson(-1);
                  if (previous) selectCase(previous.item.id);
                }}
              >
                ← Previous
              </Button>
              <Button
                variant="ghost"
                size="xs"
                class="h-6 px-2 text-xs"
                disabled={!neighbourLesson(1)}
                onClick={() => {
                  const next = neighbourLesson(1);
                  if (next) selectCase(next.item.id);
                }}
              >
                Next →
              </Button>
            </div>
          </div>

          <Show when={selectedCase()}>
            <Card class="gap-0 overflow-hidden p-0!">
              <div class="flex flex-wrap items-start justify-between gap-2 px-3 py-2.5">
                <div class="min-w-0">
                  <p class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                    {currentLesson()
                      ? `Lesson ${currentLesson()!.number} of ${totalLessons()}`
                      : "case"}
                    <Show when={currentChapter()}> · {currentChapter()!.title}</Show>
                  </p>
                  <h2 class="mt-0.5 text-sm font-semibold">{selectedCase()!.title}</h2>
                </div>
                <div class="flex items-center gap-2">
                  <Show when={selectedCase()!.spec}>
                    <Badge variant="outline" class="font-mono text-[10px]">
                      {selectedCase()!.spec}
                    </Badge>
                  </Show>
                  <Button
                    variant="ghost"
                    size="xs"
                    class="h-6 px-2 text-xs"
                    title="Restore the original source for this lesson"
                    onClick={resetCase}
                  >
                    Reset code
                  </Button>
                </div>
              </div>
              <div class="grid gap-2 border-t px-3 py-2.5 text-xs">
                <Show when={selectedCase()!.why}>
                  <p class="leading-relaxed text-muted-foreground">{selectedCase()!.why}</p>
                </Show>
                <Show when={selectedCase()!.try}>
                  <div class="rounded-lg border bg-muted/40 p-2.5">
                    <p class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                      Try it
                    </p>
                    <p class="mt-1 leading-relaxed">{selectedCase()!.try}</p>
                  </div>
                </Show>
                <Show when={selectedCase()!.docs}>
                  <a
                    class="w-fit text-xs underline underline-offset-4 hover:text-foreground"
                    href={selectedCase()!.docs}
                  >
                    Read the docs →
                  </a>
                </Show>
              </div>
            </Card>
          </Show>

          <Card class="gap-0 overflow-hidden p-0!">
            <div class="grid min-h-[360px] grid-cols-[160px_minmax(0,1fr)] sm:grid-cols-[200px_minmax(0,1fr)]">
              <div class="flex min-w-0 flex-col border-r bg-muted/30">
                <p class="px-3 py-2 font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                  Files
                </p>
                <div class="min-h-0 flex-1 overflow-auto pb-2">
                  <FileTree
                    paths={Object.keys(files())}
                    selected={active()}
                    entry={entry()}
                    onSelect={switchFile}
                  />
                </div>
              </div>
              <div ref={host} class="h-[360px] w-full min-w-0" />
            </div>
          </Card>

          <Card class="gap-0 overflow-hidden p-0!">
            <div class="flex flex-wrap items-center justify-between gap-2 border-b bg-muted/30 px-3 py-2">
              <div class="flex flex-wrap items-center gap-2">
                <span class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                  target
                </span>
                <ToggleGroup
                  variant="outline"
                  size="sm"
                  value={[target()]}
                  deselectable={false}
                  onValueChange={(values) => {
                    const next = values[0];
                    if (next && next !== target()) switchTarget(next);
                  }}
                  aria-label="Output target"
                >
                  <For each={TARGETS}>
                    {(which) => (
                      <ToggleGroupItem
                        value={which}
                        aria-label={TARGET_LABEL[which]}
                        title={TARGET_LABEL[which]}
                        class="px-2 font-mono text-[11px] uppercase"
                      >
                        {which}
                      </ToggleGroupItem>
                    )}
                  </For>
                </ToggleGroup>
              </div>
              <span class="ml-auto flex items-center gap-1.5 font-mono text-[11px] text-muted-foreground" aria-live="polite">
                <Show when={status().startsWith("compiling") || status().startsWith("loading")}>
                  <Spinner class="size-3" />
                </Show>
                {status()}
              </span>
            </div>

            <div class="grid grid-cols-[160px_minmax(0,1fr)] sm:grid-cols-[210px_minmax(0,1fr)]">
              <div class="flex min-w-0 flex-col border-r bg-muted/30">
                <div class="flex items-center justify-between gap-1 px-3 py-2">
                  <span class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                    Output
                  </span>
                  <Show when={response() && !response()!.ok && lastGood()}>
                    <Badge variant="secondary" class="h-4 px-1 text-[9px]">
                      last successful build
                    </Badge>
                  </Show>
                </div>
                <div class="min-h-0 flex-1 overflow-auto pb-2">
                  <Show
                    when={outputFiles().length > 0}
                    fallback={
                      <p class="px-3 py-2 text-xs text-muted-foreground">
                        {!response()
                          ? "Compile to see the generated files."
                          : "No output for this target."}
                      </p>
                    }
                  >
                    <FileTree
                      paths={outputFiles().map((file) => displayPath(target(), file.path))}
                      selected={activeOutputPath() ? displayPath(target(), activeOutputPath()) : ""}
                      onSelect={pickOutput}
                    />
                  </Show>
                </div>
              </div>
              <div ref={outputHost} class="h-[360px] w-full min-w-0" />
            </div>

            <Show when={selectedCase()}>
              <div class="border-t px-3 py-3">
                <div class="flex items-center justify-between gap-2">
                  <span class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                    Recorded · {TARGET_LABEL[target()] ?? target()}
                  </span>
                  <Badge
                    variant={
                      statusOf(selectedCase(), target()) === "fail"
                        ? "destructive"
                        : statusOf(selectedCase(), target()) === "pass"
                          ? "secondary"
                          : "outline"
                    }
                  >
                    {statusOf(selectedCase(), target())}
                  </Badge>
                </div>
                <Show
                  when={selectedCase()!.diagnostic}
                  fallback={
                    <Show
                      when={recordedStdout().length > 0}
                      fallback={
                        <p class="mt-2 text-xs text-muted-foreground">
                          No recorded stdout for this target. Run ./scripts/playground.sh --refresh
                          to record all five targets.
                        </p>
                      }
                    >
                      <CodeBlock size="sm" class="mt-2 bg-muted/40">
                        <CodeBlockHeader>
                          <CodeBlockTitle class="font-mono text-[10px] uppercase tracking-wider text-muted-foreground">
                            stdout
                          </CodeBlockTitle>
                          <CodeBlockActions>
                            <CodeBlockCopyButton value={recordedStdout()} />
                          </CodeBlockActions>
                        </CodeBlockHeader>
                        <CodeBlockContent wrap class="font-mono text-xs leading-relaxed">
                          {recordedStdout()}
                        </CodeBlockContent>
                      </CodeBlock>
                    </Show>
                  }
                >
                  <p class="mt-2 rounded-lg border border-destructive/30 bg-destructive/5 p-3 font-mono text-xs text-destructive whitespace-pre-wrap">
                    {selectedCase()!.diagnostic}
                  </p>
                </Show>
              </div>
            </Show>

            <Show when={response()?.diagnostics?.length}>
              <div class="grid gap-2 border-t p-3">
                <For each={response()!.diagnostics}>
                  {(diagnostic) => (
                    <Alert variant="destructive">
                      <AlertTitle class="font-mono text-xs">
                        {diagnostic.file}:{diagnostic.line}:{diagnostic.col}
                      </AlertTitle>
                      <AlertDescription class="text-xs">{diagnostic.message}</AlertDescription>
                      <AlertAction>
                        <Button
                          variant="ghost"
                          size="xs"
                          class="h-6 px-2 text-xs text-destructive"
                          onClick={() => jumpTo(diagnostic)}
                        >
                          Jump
                        </Button>
                      </AlertAction>
                    </Alert>
                  )}
                </For>
              </div>
            </Show>
          </Card>
        </div>
      </div>

      <p class="mt-4 flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
        <Kbd>/</Kbd> search
        <span>·</span>
        <Kbd>⌘↵</Kbd> compile
        <span>·</span>
        <code class="rounded border bg-muted px-1 py-0.5 font-mono text-[11px]">lt.toml</code>
        sets <code class="rounded border bg-muted px-1 py-0.5 font-mono text-[11px]">[build] out</code>;
        <code class="rounded border bg-muted px-1 py-0.5 font-mono text-[11px]">[dependencies]</code>
        resolves <code class="rounded border bg-muted px-1 py-0.5 font-mono text-[11px]">path</code>
        entries from these files, not <code class="rounded border bg-muted px-1 py-0.5 font-mono text-[11px]">git</code>.
      </p>
    </div>
  );
}
