# 02: Workspace profile composition

**What to build:** Workspace root and member manifests resolve same-named **Project profiles** independently and merge into a coherent workspace effective config. Root profiles apply workspace-wide, member profiles override only their own manifest, profile files are discovered from each manifest root, and `extends` stays manifest-local.

**Blocked by:** 01 (Profile manifest model, discovery, validation, and effective merge).

**Status:** ready-for-agent

- [ ] `--profile ci` applies root and member profiles named `ci` across the workspace; root profile config applies workspace-wide and member profile config overrides that member's effective config.
- [ ] `lt.profiles/` files in member directories are discovered relative to that member manifest; root and member profile names are global by name.
- [ ] `extends` only resolves profiles in the same manifest and never crosses root/member boundaries.
- [ ] Only the workspace root may set `[profile] default`; member default settings are ignored or rejected with a clear error.
- [ ] Workspace dependency merge conflict rules still apply per effective profile (same key with different specs errors naming both manifests).
- [ ] Effective workspace config is consumed consistently by commands run from the workspace root or a member.
- [ ] Behaviour is covered at the CLI end-to-end seam with a root-plus-member workspace fixture.
