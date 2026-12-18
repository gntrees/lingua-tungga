# Package manager

The dependency, manifest, and lock design is in [`import-v3.md`](import-v3.md); package addressing is in [`import-v4.md`](import-v4.md). Summary:

- External dependencies are declared in `lt.toml` (`[dependencies]`), not in
  import declarations. An optional `[build] out` sets the default output root. Imports name packages, not files: a local import names the
  package directly, and an external import adds `from "<key>"` (for example
  `post { Post } :: import from "blog"`).
- v1 sources: git (`https`/`ssh`) and local paths. No registry.
- Versions: semver ranges, exact tags, or 40-hex commits. Transitive resolution
  with one version per source.
- `lt.lock` is the resolution graph: source, commit, root, sha256 per file, and
  requirement edges. Build/check are read-only; only `lt add`, `lt remove`, and
  `lt update` write the lock.
- Cache: `$XDG_CACHE_HOME/lt` or `~/.cache/lt`; `LT_CACHE_DIR` overrides it.
  `lt vendor` copies locked sources to `vendor/` for offline builds.
- Commands: `lt add`, `lt remove`, `lt update <key>|--all`, `lt vendor`.
