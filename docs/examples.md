# Examples

The examples gallery is generated from the repository's executable cases. Each case is one language rule, compiled to TypeScript, Python, and Go, with the generated code, a calling program for each target, and the stdout that program produced.

The gallery is built by `scripts/playground.sh`, which also runs the three conformance suites. A case is listed only after all three targets pass.

<p><a href="assets/gallery/index.html" target="_blank" rel="noopener">Open the examples gallery</a></p>

<iframe src="assets/gallery/index.html" title="Lingua Tungga examples" style="width:100%;height:900px;border:1px solid var(--table-border-color,#d8dee4);border-radius:8px"></iframe>

## What is in a case

Each case has a source file, metadata, and tests. The generated page shows:

- the `.lt` source and why the rule exists;
- the emitted module for each target;
- a runnable usage program that calls the emitted library;
- the stdout that program produced on that machine.

The gallery is static: it works from `file://` and from the documentation site.

## Related

- [Playground](playground.md) — edit and compile in the browser.
- [Tests](guide/tests.md) — write your own `test` blocks.
- [`playground/cases`](https://github.com/gntrees/lingua-tungga/tree/main/playground/cases) — the source of every case.
