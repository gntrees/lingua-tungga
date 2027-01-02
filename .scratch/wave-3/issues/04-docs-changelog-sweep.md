# 04: Wave 3 documentation and changelog sweep

**What to build:** The language specification, standard-library reference, CLI
reference, per-package target research note, and changelog accurately describe
the seven new `list` helpers and the cross-import per-package target conflict
validation after tickets 01–03 are integrated.

**Blocked by:** 01, 02, 03

**Write scope:** `docs/spec.md`, `docs/stdlib.md`, `docs/cli.md`,
`CHANGELOG.md`, `engineering/per-package-target-research.md`.

**Status:** resolved

- [x] `docs/stdlib.md` documents `list.slice`, `list.take`, `list.drop`, `list.flat_map`, `list.unique`, `list.min`, and `list.max` with signatures, `Eq`/`Ord` requirements, clamping, empty-input, ordering, and tie-breaking semantics.
- [x] `docs/spec.md` documents the seven helpers in the stdlib surface and the cross-import target-conflict rule, including the explicit `-t` override and which commands ignore `[build.packages]`.
- [x] `docs/cli.md` documents `lt build` closure conflict validation alongside per-entry target selection.
- [x] `engineering/per-package-target-research.md` records that cross-import closure validation is implemented, without contradicting its historical research sections.
- [x] `CHANGELOG.md` has an Unreleased entry covering the new helpers and target conflict validation.
- [x] No ADR or glossary changes are made; documentation check passes for the changed docs.

## Comments

Completed in the Wave 3 documentation sweep; `python3 scripts/docs-check.py`
passes and no ADR or glossary changes were made.
