# 03: Per-entry Target mapping and multi-entry profile build

**What to build:** A profile/config can map entry **Packages** to different **Targets** through `[build] packages`, and one `lt build --profile <name>` invocation can build all configured entries grouped by Target. `lt build <entry>` accepts a file path or Package identity, including direct dependency entries.

**Blocked by:** 01 (Profile manifest model, discovery, validation, and effective merge).

**Status:** ready-for-agent

- [ ] Effective `[build]` supports optional `out`, optional `target` default (fallback `ts`), and optional `packages` mapping entry Package identity (`pkg` root or `dep/pkg` direct dependency) to a Target; `std` and Native packages are rejected.
- [ ] Entry Package keys resolve to the `.lt` file declaring that Package in the owning manifest/dependency; unknown entries error clearly.
- [ ] `lt build` with no entry argument builds every entry in effective `[build] packages`, grouped by Target; each Target group is prepared/emitted together into `<out>/<target>/...` and the command stops on the first failed group.
- [ ] Root modules in a group are named relative to the common entry root; dependency entries stay under `_deps/<key>/...`; existing overwrite-only behavior (no directory cleaning) is preserved.
- [ ] `lt build <entry>` accepts a file path or Package identity; Target precedence is `-t` > configured entry Target in `[build] packages` > `[build] target` > `ts`.
- [ ] Profile `out` overrides `[build] out`; `--out` overrides both; invalid Target values error.
- [ ] Emitted output is verified for at least one managed Target and one runtime-free Target using expected literal values.
- [ ] Behaviour is covered at the CLI end-to-end seam.
