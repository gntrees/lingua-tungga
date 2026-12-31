# 04: Per-profile dependency graphs and `lt.lock` v3

**What to build:** Profiles can override `[dependencies]`, and `lt.lock` version 3 stores a resolved dependency graph per effective profile stack so different profiles can pin different sources or versions while one lockfile remains the source of truth.

**Blocked by:** 01 (Profile manifest model, discovery, validation, and effective merge).

**Status:** ready-for-agent

- [ ] Profile dependency overrides/additions/removals are accepted and resolved for the selected effective profile stack; the temporary rejection from ticket 01 is removed.
- [ ] `lt.lock` writes version 3 with a graph per effective profile stack; identical package nodes may be shared across graphs; "one version per source per graph" holds.
- [ ] `lt build`, `lt check`, and `lt test` resolve dependencies from the selected profile's graph.
- [ ] Lock version 2 (or any unsupported version) is rejected clearly with no migration/repair path.
- [ ] Lock writes remain exclusive to `lt add`, `lt remove`, and `lt update`; `lt update --all` rewrites all profile graphs.
- [ ] Deterministic lock output ordering and node identity are preserved across runs.
- [ ] Behaviour is covered at the CLI end-to-end seam plus `lt-pkg` public API tests for lock serialization/parsing.
