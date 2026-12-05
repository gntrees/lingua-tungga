import { copyFileSync } from "node:fs";
import { resolve } from "node:path";

const client = resolve(import.meta.dirname, "../dist/client");
copyFileSync(resolve(client, "index.html"), resolve(client, "404.html"));
