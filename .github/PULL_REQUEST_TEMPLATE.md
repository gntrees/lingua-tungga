## Problem

<!-- What is wrong or missing, and how does a user see it? -->

## Change

<!-- What changed and why this shape. -->

## Behaviour change evidence (if applicable)

- Approved seam: <!-- CLI/.lt, Rust public crate API, or target contract surface -->
- Test path/name: <!-- test that fails without the production change -->

## Gate

- [ ] `./scripts/check.sh` passes (`--full` when emitters, runtimes, or conformance changed)
- [ ] Docs/site/rules-only fast path (`docs/**`, `site/**`, any `*.md`, or `.github/**`): local gate skipped; required checks still apply

## Review

- [ ] `code-review` run on the reviewed head and recorded below (required for every PR outside the fast path)
- [ ] Docs/site/rules-only fast path (`docs/**`, `site/**`, any `*.md`, or `.github/**`): review not required (required checks still apply)
- [ ] `CHANGELOG.md` updated under `## Unreleased` (required for `crates/**` and `runtimes/**`, unless labelled `no-changelog`)

```
code-review: <clean | fixed — findings | skipped — reason>
reviewed head: <sha>
reviewer: <model>
rounds: <n>
verdict: <APPROVE | ...>
```
