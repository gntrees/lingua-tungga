import type { ParentProps } from "solid-js";
import { HydrationScript } from "@solidjs/web";

export default function Document(props: ParentProps) {
  return (
    <html lang="en">
      <head>
        <meta charset="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <meta name="theme-color" content="#fcfcfc" />
        <meta
          name="description"
          content="Lingua Tungga compiles one pure library to TypeScript, Python, Go, C, and Rust with identical behavior."
        />
        <meta property="og:title" content="Lingua Tungga" />
        <meta
          property="og:description"
          content="One source for pure logic and data models that behave identically in TypeScript, Python, Go, C, and Rust."
        />
        <meta property="og:type" content="website" />
        <link rel="icon" type="image/svg+xml" href="/favicon.svg" />
        <link rel="mask-icon" href="/akasia.svg" color="#1f6f54" />
        <title>Lingua Tungga</title>
        <HydrationScript />
      </head>
      <body>{props.children}</body>
    </html>
  );
}
