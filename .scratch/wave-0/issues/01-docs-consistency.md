# 01: Wave 0 documentation and glossary consistency

**What to build:** Clarify the source-level documentation for `Unit`, generic requirements, standalone blocks, the shipped `[build] target` / `[build.packages]` behavior, and the already-fixed Rust closure capture note; add the three domain terms to the glossary.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] `Unit` is documented as an internal no-result representation, not a source type; marker examples use a normal struct name.
- [x] Generic `Eq`/`Ord`/`Display` requirements are documented as checker-enforced built-in traits with no bound syntax.
- [x] Standalone-block wording says no standalone block statement exists.
- [x] `[build] target` and `[build.packages]` are documented in the spec, CLI guide, package-manager guide, and profiles guide with validation precedence and which commands use them.
- [x] The stale Rust mutable-capture closure note reflects the existing conformance evidence.
- [x] `GLOSSARY.md` defines **Built-in trait**, **No-result**, and **Build entry**.
- [x] `python3 scripts/docs-check.py` passes.
