type Request = {
  id: number;
  files: Record<string, string>;
  entry: string;
};

type Compiler = {
  default: () => Promise<unknown>;
  compile: (files: string, entry: string) => string;
};

let compiler: Promise<Compiler> | null = null;

function load(): Promise<Compiler> {
  compiler ??= import(
    /* @vite-ignore */ new URL("/assets/playground/pkg/lt_wasm.js", self.location.origin).href
  ).then(async (module: Compiler) => {
    await module.default();
    return module;
  });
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
