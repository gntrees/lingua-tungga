import init, { compile } from "./pkg/lt_wasm.js";

let ready;
try {
  ready = init();
} catch (error) {
  ready = Promise.reject(error);
}

self.addEventListener("message", async (event) => {
  const { id, files, entry } = event.data;
  try {
    await ready;
    const json = compile(JSON.stringify(files), entry);
    self.postMessage({ id, json });
  } catch (error) {
    self.postMessage({ id, error: String(error) });
  }
});
