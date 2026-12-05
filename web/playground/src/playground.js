import { EditorState } from "@codemirror/state";
import {
  EditorView,
  keymap,
  lineNumbers,
  highlightActiveLine,
  drawSelection,
  highlightSpecialChars,
} from "@codemirror/view";
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from "@codemirror/commands";
import {
  syntaxHighlighting,
  defaultHighlightStyle,
  bracketMatching,
  indentOnInput,
} from "@codemirror/language";
import { ltLanguage } from "./lt-language.js";

const root = document.getElementById("lt-playground");
if (root) start(root);

function start(root) {
  const filesEl = document.getElementById("lt-files");
  const examplesEl = document.getElementById("lt-examples");
  const editorEl = document.getElementById("lt-editor");
  const codeEl = document.getElementById("lt-code");
  const diagnosticsEl = document.getElementById("lt-diagnostics");
  const statusEl = document.getElementById("lt-status");
  const targetButtons = [...root.querySelectorAll("[data-target]")];
  const newButton = document.getElementById("lt-new");
  const entryButton = document.getElementById("lt-entry");
  const deleteButton = document.getElementById("lt-delete");
  const shareButton = document.getElementById("lt-share");
  const compileButton = document.getElementById("lt-compile");

  const storageKey = "lt-playground-v1";
  const defaultSource = `package main {
  export fn answer() -> Int { 42 }

  test "answers" {
    expect.eq(answer(), 42)
  }
}
`;

  let files = { "main.lt": defaultSource };
  let entry = "main.lt";
  let active = "main.lt";
  let target = "ts";
  let examples = [];
  let lastResponse = null;
  let requestId = 0;
  let compileTimer = 0;
  let storageTimer = 0;

  const worker = new Worker(new URL("./worker.js", import.meta.url), {
    type: "module",
  });

  const view = new EditorView({
    parent: editorEl,
    state: stateFor(files[active]),
  });

  function stateFor(doc) {
    return EditorState.create({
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
          { key: "Mod-s", run: () => (share(false), true) },
          indentWithTab,
          ...defaultKeymap,
          ...historyKeymap,
        ]),
        EditorView.updateListener.of((update) => {
          if (!update.docChanged) return;
          files[active] = update.state.doc.toString();
          scheduleCompile();
          scheduleSave();
        }),
        EditorView.theme({
          "&": { height: "100%" },
          ".cm-scroller": { fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace" },
        }),
      ],
    });
  }

  function setActive(path) {
    if (!(path in files)) return;
    if (active in files) files[active] = view.state.doc.toString();
    active = path;
    view.setState(stateFor(files[path]));
    view.focus();
    renderTabs();
  }

  function renderTabs() {
    filesEl.textContent = "";
    for (const path of Object.keys(files)) {
      const tab = document.createElement("button");
      tab.type = "button";
      tab.textContent = path + (path === entry ? " *" : "");
      tab.setAttribute("aria-pressed", String(path === active));
      tab.title = path === entry ? "Entry file" : "Double-click to rename";
      tab.addEventListener("click", () => setActive(path));
      tab.addEventListener("dblclick", () => renameFile(path));
      filesEl.append(tab);
    }
  }

  function renameFile(path) {
    const next = window.prompt("File name", path);
    if (!next || next === path) return;
    const clean = next.trim();
    if (!/^[A-Za-z0-9_.-]+\.lt$/.test(clean)) {
      statusEl.textContent = "file names must end in .lt";
      return;
    }
    if (clean in files) {
      statusEl.textContent = "that file already exists";
      return;
    }
    if (path === active) files[path] = view.state.doc.toString();
    const renamed = {};
    for (const [name, source] of Object.entries(files)) {
      renamed[name === path ? clean : name] = source;
    }
    files = renamed;
    if (entry === path) entry = clean;
    if (active === path) active = clean;
    view.setState(stateFor(files[active]));
    renderTabs();
    scheduleCompile();
    scheduleSave();
  }

  function addFile() {
    let name = window.prompt("New file name", "extra.lt");
    if (!name) return;
    name = name.trim();
    if (!/^[A-Za-z0-9_.-]+\.lt$/.test(name)) {
      statusEl.textContent = "file names must end in .lt";
      return;
    }
    if (name in files) {
      statusEl.textContent = "that file already exists";
      return;
    }
    files[name] = "\n";
    if (!entry || !(entry in files)) entry = name;
    setActive(name);
    scheduleCompile();
    scheduleSave();
  }

  function deleteFile() {
    const names = Object.keys(files);
    if (names.length === 1) {
      statusEl.textContent = "the playground needs at least one file";
      return;
    }
    if (!window.confirm(`Delete ${active}?`)) return;
    if (active === entry) {
      statusEl.textContent = "choose another entry file before deleting this one";
      return;
    }
    delete files[active];
    active = Object.keys(files)[0];
    view.setState(stateFor(files[active]));
    renderTabs();
    scheduleCompile();
    scheduleSave();
  }

  function setEntry() {
    entry = active;
    renderTabs();
    scheduleCompile();
    scheduleSave();
  }

  function scheduleCompile() {
    window.clearTimeout(compileTimer);
    compileTimer = window.setTimeout(compileNow, 350);
  }

  function compileNow() {
    if (active in files) files[active] = view.state.doc.toString();
    const id = ++requestId;
    statusEl.textContent = "compiling…";
    worker.postMessage({ id, files, entry });
  }

  function scheduleSave() {
    window.clearTimeout(storageTimer);
    storageTimer = window.setTimeout(saveLocal, 400);
  }

  function saveLocal() {
    try {
      localStorage.setItem(storageKey, JSON.stringify({ files, entry, target }));
    } catch (_) {
      /* private mode */
    }
  }

  worker.addEventListener("message", (event) => {
    if (event.data.id !== requestId) return;
    if (event.data.error) {
      statusEl.textContent = "compiler failed to load";
      renderError(event.data.error);
      return;
    }
    let response;
    try {
      response = JSON.parse(event.data.json);
    } catch (error) {
      statusEl.textContent = "invalid compiler response";
      renderError(String(error));
      return;
    }
    lastResponse = response;
    renderResponse(response);
  });

  worker.addEventListener("error", (event) => {
    statusEl.textContent = "compiler failed to load";
    renderError(event.message || "worker error");
  });

  function renderResponse(response) {
    const count = response.diagnostics ? response.diagnostics.length : 0;
    statusEl.textContent = response.ok
      ? "compiled"
      : count === 0
        ? "compilation failed"
        : `${count} error${count === 1 ? "" : "s"}`;
    renderDiagnostics(response.diagnostics || []);
    renderOutput(response);
  }

  function renderError(message) {
    diagnosticsEl.textContent = "";
    const line = document.createElement("div");
    line.className = "error";
    line.textContent = message;
    diagnosticsEl.append(line);
    codeEl.textContent = "";
  }

  function renderDiagnostics(diagnostics) {
    diagnosticsEl.textContent = "";
    for (const diagnostic of diagnostics) {
      const line = document.createElement("div");
      line.className = "error";
      const location = diagnostic.file
        ? `${diagnostic.file}:${diagnostic.line}:${diagnostic.col}`
        : "compiler";
      line.textContent = `${location}: ${diagnostic.message}`;
      line.addEventListener("click", () => jumpTo(diagnostic));
      line.style.cursor = "pointer";
      diagnosticsEl.append(line);
    }
  }

  function jumpTo(diagnostic) {
    if (diagnostic.file && diagnostic.file in files && diagnostic.file !== active) {
      setActive(diagnostic.file);
    }
    const total = view.state.doc.lines;
    const lineNo = Math.max(1, Math.min(diagnostic.line || 1, total));
    const line = view.state.doc.line(lineNo);
    const col = Math.max(1, Math.min(diagnostic.col || 1, line.length + 1));
    view.dispatch({
      selection: { anchor: line.from + col - 1 },
      scrollIntoView: true,
    });
    view.focus();
  }

  function renderOutput(response) {
    if (!response.ok || !response.outputs) {
      codeEl.textContent = "Compilation failed. Fix the diagnostics above.";
      return;
    }
    const rank = (file) => {
      if (/(?:^|\/)(?:_lingua_rt|lt_runtime|runtime)\.(?:ts|py|go)$/.test(file.path)) return 2;
      if (/(?:^|\/)(?:src|gen)\//.test(file.path) && /\.(?:ts|py|go)$/.test(file.path)) return 0;
      return 1;
    };
    const list = [...(response.outputs[target] || [])]
      .filter((file) => file.contents.trim() !== "")
      .sort((a, b) => rank(a) - rank(b) || a.path.localeCompare(b.path));
    const comment = target === "py" ? "#" : "//";
    codeEl.textContent = list
      .map((file) => `${comment} ${file.path}\n${file.contents}`)
      .join("\n\n");
  }

  function setTarget(next) {
    target = next;
    for (const button of targetButtons) {
      button.setAttribute("aria-pressed", String(button.dataset.target === next));
    }
    if (lastResponse) renderOutput(lastResponse);
  }

  function loadExample(example) {
    files = { ...example.files };
    entry = example.entry || Object.keys(files)[0];
    active = entry;
    view.setState(stateFor(files[active]));
    renderTabs();
    compileNow();
    saveLocal();
  }

  function populateExamples() {
    examplesEl.textContent = "";
    const groups = new Map();
    for (const example of examples) {
      const group = example.group || "examples";
      if (!groups.has(group)) {
        const optgroup = document.createElement("optgroup");
        optgroup.label = group;
        groups.set(group, optgroup);
        examplesEl.append(optgroup);
      }
      const option = document.createElement("option");
      option.value = example.id;
      option.textContent = example.title || example.id;
      groups.get(group).append(option);
    }
  }

  function encodeState(state) {
    const bytes = new TextEncoder().encode(JSON.stringify(state));
    let binary = "";
    for (const byte of bytes) binary += String.fromCharCode(byte);
    return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
  }

  function decodeState(value) {
    const padded = value.replace(/-/g, "+").replace(/_/g, "/");
    const binary = atob(padded + "=".repeat((4 - (padded.length % 4)) % 4));
    const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
    return JSON.parse(new TextDecoder().decode(bytes));
  }

  function applyHash() {
    if (!location.hash || location.hash.length < 2) return false;
    try {
      const state = decodeState(location.hash.slice(1));
      if (!state || typeof state.files !== "object") return false;
      files = Object.fromEntries(
        Object.entries(state.files).filter(([, source]) => typeof source === "string"),
      );
      if (Object.keys(files).length === 0) return false;
      entry = files[state.entry] ? state.entry : Object.keys(files)[0];
      active = entry;
      if (["ts", "py", "go"].includes(state.target)) target = state.target;
      view.setState(stateFor(files[active]));
      renderTabs();
      compileNow();
      return true;
    } catch (_) {
      return false;
    }
  }

  function share(announce = true) {
    try {
      files[active] = view.state.doc.toString();
      const encoded = encodeState({ files, entry, target });
      const url = `${location.origin}${location.pathname}${location.search}#${encoded}`;
      window.history.replaceState(null, "", `#${encoded}`);
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(url).catch(() => {});
      }
      if (announce) statusEl.textContent = "link copied";
    } catch (error) {
      statusEl.textContent = `share failed: ${error}`;
    }
  }

  function restoreLocal() {
    try {
      const raw = localStorage.getItem(storageKey);
      if (!raw) return false;
      const state = JSON.parse(raw);
      if (!state || typeof state.files !== "object") return false;
      if (Object.keys(state.files).length === 0) return false;
      files = state.files;
      entry = files[state.entry] ? state.entry : Object.keys(files)[0];
      active = entry;
      if (["ts", "py", "go"].includes(state.target)) target = state.target;
      view.setState(stateFor(files[active]));
      renderTabs();
      return true;
    } catch (_) {
      return false;
    }
  }

  newButton.addEventListener("click", addFile);
  entryButton.addEventListener("click", setEntry);
  deleteButton.addEventListener("click", deleteFile);
  shareButton.addEventListener("click", () => share(true));
  compileButton.addEventListener("click", compileNow);
  for (const button of targetButtons) {
    button.addEventListener("click", () => setTarget(button.dataset.target));
  }
  examplesEl.addEventListener("change", () => {
    const example = examples.find((item) => item.id === examplesEl.value);
    if (!example) return;
    window.history.replaceState(null, "", location.pathname + location.search);
    loadExample(example);
  });

  setTarget(target);
  renderTabs();

  const restored = applyHash() || restoreLocal();
  if (!restored) {
    const fallback = {
      id: "main",
      title: "Starting example",
      entry: "main.lt",
      files: { "main.lt": defaultSource },
      group: "starter",
    };
    files = fallback.files;
    entry = fallback.entry;
    active = entry;
    view.setState(stateFor(files[active]));
    renderTabs();
    compileNow();
  }

  fetch(root.dataset.examples || "assets/playground/examples.json")
    .then((response) => {
      if (!response.ok) throw new Error(String(response.status));
      return response.json();
    })
    .then((list) => {
      examples = Array.isArray(list) ? list : [];
      populateExamples();
    })
    .catch(() => {
      statusEl.textContent = "examples unavailable";
    });
}
