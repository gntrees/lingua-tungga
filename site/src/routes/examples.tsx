import { Title } from "@solidjs/meta";

export default function ExamplesPage() {
  return (
    <div class="examples-page">
      <Title>Examples - Lingua Tungga</Title>
      <p class="eyebrow">Executable cases</p>
      <h1>Every rule, on every target.</h1>
      <p class="lede">
        The gallery is generated from the repository's cases. Each one is compiled to
        TypeScript, Python, and Go; the page shows the generated code, a calling program,
        and the stdout that program produced. A case is listed only after all three
        targets pass. The full conformance suite runs the same tests on all five targets,
        including C and Rust.
      </p>
      <p>
        <a class="button ghost" href="/gallery/index.html" target="_blank" rel="noopener">
          Open the gallery in a new tab
        </a>
      </p>
      <iframe
        class="gallery-frame"
        src="/gallery/index.html"
        title="Lingua Tungga examples"
        loading="lazy"
      />
    </div>
  );
}
