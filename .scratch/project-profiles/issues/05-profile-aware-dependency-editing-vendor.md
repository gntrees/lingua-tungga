# 05: Profile-aware dependency editing and vendoring

**What to build:** Dependency commands edit the intended manifest/profile layer and maintain all profile lock graphs, and `lt vendor` works for the selected profile graph or all profile graphs.

**Blocked by:** 04 (Per-profile dependency graphs and `lt.lock` v3).

**Status:** ready-for-agent

- [ ] `lt add`/`lt remove` with no profile edits base `[dependencies]`.
- [ ] `lt add`/`lt remove` with exactly one `--profile <name>` edits that profile's inline or `lt.profiles/<name>.toml` definition; a `.lt` profile produces a clear error pointing at the file; multiple profiles error unless `--base` is given.
- [ ] `--base` forces base editing even when a profile is selected.
- [ ] Manifest rewrites preserve unrelated config/profile content and comments as far as the existing writer allows.
- [ ] `lt update` updates the selected profile graph; `lt update --all` updates every graph; `lt remove` prunes unreachable keys from every graph.
- [ ] `lt vendor` vendors sources for the selected effective profile graph and supports `--all-profiles` for all graphs.
- [ ] Behaviour is covered at the CLI end-to-end seam, including real manifest/lock rewrite assertions.
