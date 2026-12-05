# Playground

The playground compiles Lingua Tungga in your browser. It is the same compiler that produces the release binary, built for WebAssembly; nothing is sent to a server.

Type a package, press **Compile**, and read the diagnostics and the generated TypeScript, Python, and Go. The editor supports several files, so imports work exactly as they do on disk.

<div id="lt-playground" class="lt-playground" data-examples="assets/playground/examples.json">
  <div class="lt-playground__toolbar">
    <div class="lt-playground__files" id="lt-files" role="tablist" aria-label="Files"></div>
    <div>
      <select id="lt-examples" aria-label="Load an example"></select>
      <button type="button" id="lt-new">New file</button>
      <button type="button" id="lt-entry">Set entry</button>
      <button type="button" id="lt-delete">Delete file</button>
      <button type="button" id="lt-share">Share</button>
      <button type="button" id="lt-compile" class="lt-playground__primary">Compile</button>
    </div>
  </div>
  <div class="lt-playground__grid">
    <div class="lt-playground__editor" id="lt-editor"></div>
    <div class="lt-playground__output">
      <div class="lt-playground__tabs" role="tablist" aria-label="Target">
        <button type="button" data-target="ts" aria-pressed="true">TypeScript</button>
        <button type="button" data-target="py" aria-pressed="false">Python</button>
        <button type="button" data-target="go" aria-pressed="false">Go</button>
        <span class="lt-playground__status" id="lt-status">loading compiler…</span>
      </div>
      <pre class="lt-playground__code" id="lt-code"></pre>
      <div class="lt-playground__diagnostics" id="lt-diagnostics"></div>
    </div>
  </div>
</div>

<p class="lt-playground__hint">Your code stays in this tab. <strong>Share</strong> copies a URL that contains the current snippet.</p>

<script type="module" src="assets/playground/playground.js?v=0.7.2"></script>

## What it shows

- **Diagnostics** from the loader, parser, type checker, and lowering pass, with `file:line:col`.
- **Generated code** for all three targets. The tabs switch target, not project.
- **Imports** between the files in the editor. External dependencies are rejected because the browser has no package manager; local imports work.

The playground compiles only. It does not execute TypeScript, Python, or Go, and it cannot show runtime output. For recorded runtime output of every language rule, use the [examples gallery](examples.md).

## Keyboard

| Key | Action |
|---|---|
| `Ctrl`/`Cmd` + `Enter` | Compile |
| `Tab` | Indent |
| `Ctrl`/`Cmd` + `S` | Share the current snippet (updates the URL) |
