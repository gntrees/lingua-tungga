## Problem

<!-- What is wrong or missing, and how does a user see it? -->

## Change

<!-- What changed and why this shape. -->

## Gate

- [ ] `./scripts/check.sh` passes (`--full` when emitters, runtimes, or conformance changed)
- [ ] Docs/site-only change (`docs/**`, `site/**`): gate skipped, `docs` check is enough
- [ ] Markdown-only change: gate skipped, reason:

## Review

- [ ] `sol-loop` run on the reviewed head and recorded below (required for code changes: `crates/**`, `runtimes/**`, `scripts/**`, `playground/**`, `.github/**`, `editors/**`)
- [ ] Docs/site-only change (`docs/**`, `site/**`): review not required
- [ ] `CHANGELOG.md` updated under `## Unreleased` (required for `crates/**` and `runtimes/**`, unless labelled `no-changelog`)

```
sol-loop: <clean | fixed — findings | skipped — reason>
reviewed head: <sha>
reviewer: <model>
rounds: <n>
verdict: <APPROVE | ...>
```
