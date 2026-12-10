type Request = {
  id: number;
  files: Record<string, string>;
  entry: string;
};

type Compiler = {
  default: (init?: { module_or_path?: string }) => Promise<unknown>;
  compile: (files: string, entry: string) => string;
};

// Package files keep their names across releases, so the version query pins a
// page to the glue and wasm of the build it was served with. Without it the
// browser can pair new glue with a cached wasm, or the reverse.
const PACKAGE = `${self.location.origin}/assets/playground/pkg`;
const VERSION = __LT_VERSION__;

let compiler: Promise<Compiler> | null = null;

function load(): Promise<Compiler> {
  if (!compiler) {
    compiler = import(/* @vite-ignore */ `${PACKAGE}/lt_wasm.js?v=${VERSION}`).then(
      async (module: Compiler) => {
        await module.default({ module_or_path: `${PACKAGE}/lt_wasm_bg.wasm?v=${VERSION}` });
        return module;
      },
    );
  }
  return compiler;
}

self.addEventListener("message", async (event: MessageEvent<Request>) => {
  const { id, files, entry } = event.data;
  try {
    const module = await load();
    self.postMessage({ id, json: module.compile(JSON.stringify(files), entry) });
  } catch (error) {
    self.postMessage({ id, error: String(error) });
  }
});
