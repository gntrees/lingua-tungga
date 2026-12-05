import type { ParentProps } from "solid-js";
import { HydrationScript } from "@solidjs/web";

export default function Document(props: ParentProps) {
  return (
    <html lang="en">
      <head>
        <meta charset="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <meta name="theme-color" content="#fbfbf8" />
        <meta
          name="description"
          content="Lingua Tungga compiles one pure library to TypeScript, Python, and Go with identical behavior."
        />
        <link rel="icon" type="image/svg+xml" href="/favicon.svg" />
        <title>Lingua Tungga</title>
        <HydrationScript />
      </head>
      <body>{props.children}</body>
    </html>
  );
}
