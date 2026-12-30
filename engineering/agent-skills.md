# Agent skills

Agent skills used when working on this repo. The skills live in
`~/.agents/skills/` (user level), **not** in the repo: they are not built,
they do not affect the compiler, and they are not needed to use Lingua Tungga.

They are recorded here so the next person (or the next session) knows what is
available, which models are used, and what is deliberately not installed.

## Installed

| Skill | Trigger | Contents |
|---|---|---|
| `sol-loop` | "sol loop" | Reviews **changes** in a bounded loop (3 rounds, at most 5) by one cheap reviewer, with a finding ledger of `blocker`/`should`/`nit`. |
| `code-audit` | "audit kode" | Audits **existing code** (no diff), one unit per session, using the same cheap reviewer as `sol-loop`. Results are written to `engineering/audit/<YYYY-MM>.md`. |
| `file-pr` | "file a PR" | Opens a concise PR: the problem first, not an inventory of changes. |
| `babysit-pr` | "babysit" | Waits on a PR's CI and review, then fixes the real findings. |
| `leaving-pr-comments` | automatic | Formats comments an agent leaves on your behalf. |
| `takeover` | "takeover …" | Takes over another PR, branch, or agent thread without removing the original author's credit. |
| `modernize` | "modernize" | Keeps an old PR/branch relevant: rebase, check whether the idea is still needed, then `MODERNIZE` / `REWORK` / `CLOSE`. |
| `research` | research requests | Researches one topic against primary sources and saves the result as Markdown in the repo. |
| `grilling`, `grill-me` | "grill me" | Repeated interviewing to test a plan or decision before it is built. |
| `karpathy-guidelines` | writing/reviewing code | Behavioral rules so changes stay small, assumptions are explicit, and success criteria are clear. |
| `ponytail` | "ponytail", "be lazy" | Lazy senior-dev mode: the smallest change that finishes the job. |
| `agent-browser` | web automation | Drives a browser to test web apps, take screenshots, or inspect pages. |

## Model policy

Reviewer work — `sol-loop` and `code-audit` — is **provider-agnostic**: it uses
the configured reviewer provider with a cheap model. No provider subscription
is hardcoded in the repo rules.

Current default (2026-12-22): provider **`openkodo`**, model
**`openkodo/deepseek-v4.1-flash-1214`**. To switch providers, update the
configured reviewer model in the harness/PR record; do not edit this rule unless
the policy itself changes. Record the actual provider and model in each PR.

The rules:

- The reviewer runs as a **read-only** subagent; it may not edit,
  commit, push, or start another subagent.
- Use the cheapest flash/fast model on the configured provider that can do the
  review. Do not use `-free` models, contributor/alpha variants, or flagship
  models (Kimi K3, Grok, Gemini Argon, Claude Opus) unless the user explicitly
  approves a different provider/model. If the configured model cannot run,
  report the blockage — do not move up to an expensive model without permission.
- Skills never change the main session's model.
- These models are cheap but **not free**, so the round cap (3, at most 5)
  limits cost as well as time and noise.

## Workflow: every change goes through a PR

`main` only accepts changes through pull requests.

| Step | Rule |
|---|---|
| Branch | `feat/…`, `fix/…`, `docs/…`, `chore/…` — short, single-purpose. |
| PR title | Commit style: `area: sentence`, e.g. `hir: reject embed widening where the lowerer cannot project`. The title becomes the commit message on squash. |
| Local gate | `./scripts/check.sh` for code changes; `--full` adds the C/Rust consumers and the five-target conformance (read-only, compares `playground/usage.json`/`evidence.json`); `--refresh` regenerates that evidence. **Fast path:** a docs/site/rules-only change—every changed path is under `docs/**`, under `site/**`, is a `*.md` file anywhere, or under `.github/**`—skips both the local gate and the mandatory review; run `python3 scripts/docs-check.py` or `./scripts/docs-build.sh` only if it helps locally, and say so in the PR description. |
| Review (mandatory) | Every PR outside the docs/site/rules fast path must pass the review flow below before merge, including code changes (`crates/**`, `runtimes/**`, `scripts/**`, `playground/**`, `editors/**`) and non-Markdown configuration. **Docs/site/rules-only PRs are exempt from review**; all required checks still apply. For `crates/**` and `runtimes/**`, the PR body also needs the `sol-loop:` marker checked by `pr policy`. |
| Merge | Squash merge, branch deleted automatically. `main` stays linear. Required checks must always pass. PRs outside the fast path: only merge after the mandatory review is complete, an `APPROVE` verdict is recorded for the reviewed head, and every `blocker`/`should` finding is resolved. Docs/site/rules-only PRs: merge once all required checks pass; no review or `APPROVE` required. |
| Required checks | `build lt`, `rust (ubuntu)`, `rust (windows-latest)`, `actionlint`, `conformance (ts)`, `conformance (c) + consumer`, `conformance (rs) + consumer`, `docs`, `pr policy`. Python/Go conformance and macOS still run on `main` only. |
| Release | Two phases, see `engineering/release.md`: `release.sh vX.Y.Z` opens the bump PR; after merge, `release.sh vX.Y.Z --finish` tags and pushes, and CI publishes the release. `--local-upload` is the fallback. |

Because every PR runs at least one job, `ci.yml` deliberately does not use
`paths-ignore`: a documentation PR that triggers no job would hang in
"Expected" status forever.

## Review before merge

### Docs/site/rules fast path (no review)

A PR whose diff touches **only** paths matching one of these rules is a
docs/site/rules-only change and skips the mandatory review below:

- `docs/**`;
- `site/**`;
- any `*.md` file anywhere in the repository (including `README.md`,
  `AGENTS.md`, `PLAN.md`, `CHANGELOG.md`, `engineering/**`, and
  `.github/*.md`);
- `.github/**` (workflows, templates, and CI policy configuration).

Call this a docs/site/rules-only change:

- Before starting a reviewer, run `git diff --name-only <base>...<head>`; if
  every path matches the list above, stop—do not run `sol-loop`.
- No `sol-loop`, no reviewer, no `APPROVE` verdict, no round budget.
- No local `./scripts/check.sh`; run `python3 scripts/docs-check.py`,
  `./scripts/docs-build.sh`, or `actionlint` only as a quick local sanity check.
- Squash merge once all required checks pass (including `docs` and
  `actionlint`). Do not wait on review or on the long local gate.
- Every other path—including `crates/**`, `runtimes/**`, `scripts/**`,
  `playground/**`, and `editors/**`—is **not** fast-path and uses the full path
  below.

### Changes outside the fast path (mandatory)

Every PR that is not docs/site/rules-only must be reviewed before it is
merged—there is no CI-only merge:

1. Run the `sol-loop` skill (trigger: `sol loop`) on the PR diff
   (`git diff <base>...<head>`) with a cheap reviewer from the configured
   provider (Model policy above; currently `openkodo/deepseek-v4.1-flash-1214`).
   The reviewer is read-only and gets the base, intent, and check results.
2. A `blocker` or `should` finding is resolved only when it is fixed in the
   diff or the reviewer explicitly accepts the disagreement backed by concrete
   evidence. An unresolved dispute after two replies, or the end of the round
   budget, blocks merge until the user explicitly decides. Nits may be declined
   and listed as follow-up.
3. Record the review in the PR description or a PR comment before merge:
   reviewer model, rounds, verdict, and any declined findings. Merge requires a
   recorded `APPROVE` verdict for the reviewed head with no open `blocker` or
   `should` findings.
4. If the PR head changes after review, re-review the new head. If the review
   cannot run, report the blocker and do not merge.

## PR policy check

`.github/workflows/pr-policy.yml` enforces the machine-checkable rules for PRs
that touch `crates/**` or `runtimes/**`:

- **sol-loop marker** — the PR body contains a line matching `sol-loop: clean`,
  `sol-loop: fixed — …`, or `sol-loop: skipped — …`. The `no-sol-loop` label is
  the escape hatch.
- **Changelog** — the PR changes `CHANGELOG.md`; the entry goes under
  `## Unreleased`. The `no-changelog` label is the escape hatch.

PRs that touch only `docs/**`, `site/**`, or `editors/**` do not trigger either
check. Docs/site/rules-only PRs use the no-review fast path above; `editors/**`
still follows the mandatory review flow. The PR template records the marker
and the gate.

## Branch protection

Apply the required checks to `main` with:

```sh
gh api -X PUT repos/gntrees/lingua-tungga/branches/main/protection \
  -H "Accept: application/vnd.github+json" \
  --input - <<'JSON'
{
  "required_status_checks": {
    "strict": true,
    "contexts": [
      "build lt",
      "rust (ubuntu)",
      "rust (windows-latest)",
      "actionlint",
      "conformance (ts)",
      "conformance (c) + consumer",
      "conformance (rs) + consumer",
      "docs",
      "pr policy"
    ]
  },
  "enforce_admins": true,
  "required_pull_request_reviews": null,
  "restrictions": null
}
JSON
```

The names match the job names in `.github/workflows/ci.yml`, `docs.yml`, and
`pr-policy.yml`; update the list when a required job is renamed.

## Recommended usage

- **When there is no diff but you want certainty**: `audit kode` on one unit from
  `engineering/audit/README.md`; the order is already arranged by risk.
- **When work is parallel**: `takeover` when another thread has already started something
  that must be finished here.
- **When a branch/PR is behind**: `modernize` before redoing anything.

## Deliberately not installed

| Skill | Reason |
|---|---|
| `council` | Needs multiple providers; conflicts with the single-reviewer, provider-agnostic policy above. |
| `full-send`, `full-stop` | Give blanket permission to merge without the mandatory review rule for non-fast-path changes (the docs/site/rules fast path is already exempt). |

## Parallel threads

This repo has at times been worked on by several sessions/threads at once. The rules:

- Before committing, run `git status --short` and `git log --oneline -5`.
  Commit only the files **you** created or modified in this session.
- Changes in the working tree that are not yours: do not commit them, do not
  stash them, do not discard them. Report them and let their owner handle it.
- Do not `push --force` to `main`. Rebase only on your own branch, with
  `--force-with-lease` against the head you observed.
- One PR per change. Do not stack several goals on one branch.
- If a tag or release appears that you did not create, check
  `git ls-remote --tags origin` and `gh release view <tag>` before
  publishing anything — a local tag may not have been pushed yet.

## Maintenance

- Original source: <https://github.com/t3dotgg/tstack/tree/main/skills>
- The files are in `~/.agents/skills/<name>/SKILL.md`. New sessions load them automatically;
  nothing needs a restart other than starting a session.
- Adaptations made during installation: `sol-loop` and `code-audit` use the
  configured provider's cheap reviewer model (currently
  `openkodo/deepseek-v4.1-flash-1214`; not GPT Sol); `code-audit` is not in
  tstack and was written for this repo; `file-pr`/`babysit-pr` are adjusted to
  the required checks and squash workflow here.
- Installation date: 2026-12-02. `file-pr`, `babysit-pr`,
  `leaving-pr-comments`, and `code-audit` were added when the repo switched to the
  PR workflow on the same date.
