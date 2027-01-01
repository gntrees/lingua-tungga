# Development workflow

This document is the repository source of truth for agent workflow, review,
model policy, and PR rules. The user-level skill files under `~/.agents/skills/`
implement the same protocol; keep them in sync.

## After-grill pipeline

When a design session reaches shared understanding, run the `after-grill`
pipeline in order:

1. **Spec** — `to-spec` synthesizes the conversation into `.scratch/<feature-slug>/spec.md` (local tracker) or a GitHub issue for an external issue. Confirm test seams with the user before publishing.
2. **Tickets** — `to-tickets` breaks the spec into vertical tracer-bullet slices with `Blocked by` edges under `.scratch/<feature-slug>/issues/<NN>-<slug>.md`, blockers first.
3. **Auto-nudge** — immediately after tickets are published, create the recurring schedule for the current thread and its unfinished child threads. Default interval: **30 minutes**. Completion criteria: every ticket implemented, final review clean or accepted, and retro done. Do not create duplicates; the schedule is mandatory for pipeline runs. The nudge prompt must carry the lane-orchestration policy from step 4 (every ticket runs in a delegated worker lane; the control thread orchestrates only) and must not freeze unverified tool-availability claims: `delegate_task` may be deferred and discoverable via `tool_search`.
4. **Implement** — classify every ticket into worker lanes by dependency edges and write scope (files/modules touched): disjoint ready tickets become parallel lanes (one delegated worker each, `isolation: "worktree"`, concurrency ≤ 3, at most 2 heavy build writers on the 2-vCPU VPS with `-j 1`/`-j 2`); tickets sharing mutable files or forming a chain become a sequential lane executed by a single delegated worker ticket by ticket. Every ticket is implemented in a worker; the main/control thread is an orchestrator only and does not implement ticket code. The orchestrator plans lanes, dispatches `delegate_task` workers (discover deferred tools via `tool_search`), integrates worker commits in dependency order, runs `code-review` on worker commit ranges, and sends findings back to the owning worker thread. Workers follow `implement` + `tdd` before behaviour changes (`CODING_STANDARDS.md`) and do not run `code-review` or spawn children unless the brief explicitly grants it.
5. **Final review** — run the combined `code-review` skill against the fixed point from before the pipeline started, covering every commit plus untracked files. Fix findings, commit, and re-review the affected axis until clean or accepted by the user.
6. **Retro** — call `retro` once all tickets are done, review is clean or accepted, and work is committed. Report the suggestions.

Stop and report if a stage blocks or a worker returns `BLOCKED`; do not paper over failures.

## Combined code review

`code-review` is the single review skill (it absorbs the old `sol-loop` bounded
loop). It reviews changes since a fixed point along three axes:

- **Standards** — repo standards (`CODING_STANDARDS.md`, `README.md`) plus the
  Fowler smell baseline as labelled judgement calls; repo standards override.
- **Spec** — the originating spec or issue; missing/partial requirements, scope
  creep, and wrong implementations.
- **Risk** — regressions, security/privacy, performance/reliability, contracts
  and test coverage. Run only for non-trivial diffs (more than a one-line change
  or anything touching auth, data, external contracts, or shared state).

Each axis runs in a parallel read-only sub-agent with a fresh context window
(concurrency ≤ 3), started from the orchestrating thread; reviewers are one
level deep and must not spawn children. The loop is bounded to **3 rounds**, extendable to **5** only
for security, permissions, auth, data loss, or concurrency while a blocker or
should stays open with evidence, or when the user asks.

### Timing: before the PR

Review runs on the local branch **before opening or pushing the PR**:

- Fixed point: `git merge-base HEAD origin/main`; diff includes untracked files.
- Run the covering checks first; do not send code the change breaks.
- Fix agreed findings locally and commit; the loop does not push.
- On `APPROVE` (no open `blocker` or `should`, reviewer verdict approves the
  current behaviour diff, no reviewer concern left), push and open the PR, then
  record the review in the PR body.
- If the PR head changes after review, re-review the new head. If review cannot
  run, report the blocker and do not merge.
- Exception: run against an existing PR's base/head when the PR already exists
  (for example a takeover) or the user asks for review after filing.

Findings use `blocker` (intended case wrong), `should` (real bug callers will
hit inside the intent), and `nit` (everything else). Verify every finding;
disagree with evidence; decline out-of-scope nits as follow-ups. An unresolved
dispute after two replies, or the end of the round budget, needs the user.

### Reviewer model policy

Reviewer work (`code-review` and `code-audit`) is **provider-agnostic**: use the
configured reviewer provider with a cheap model. Current default
(2026-12-31): model **`router/auto`** (DeepSeek Flash Auto — fails over
opencode-go → openkodo). Record the requested model and the actual provider model
reported in each PR or audit report.

- Use the cheapest flash/fast model on the configured provider that can do the
  review. Never use `-free` models, contributor/alpha variants, or flagship
  models (Kimi K3, Grok, Gemini Argon, Claude Opus) without explicit user
  approval.
- Start reviewers with the delegation tool (`delegate_task` in T3 Code; if it is
  deferred and missing from the tool list, discover it via `tool_search` before
  reporting it unavailable), with a self-contained brief; one reviewer per axis,
  no nested sub-agents. Implementation workers do not run `code-review` unless
  their brief explicitly grants it.
- Sub-agents are read-only: they must not edit, commit, push, comment on PRs, or
  start children.
- If the configured model cannot run, report the blockage; do not move to an
  expensive model without permission.
- Skills never change the main session's model. The round cap limits cost as
  well as noise.

## PR workflow

`main` only accepts changes through pull requests.

| Step | Rule |
|---|---|
| Branch | `feat/…`, `fix/…`, `docs/…`, `chore/…` — short, single-purpose; delete after merge. |
| PR title | Commit style: `area: sentence`, e.g. `hir: reject embed widening where the lowerer cannot project`. The title becomes the squash commit message. |
| Local gate | `./scripts/check.sh` for code changes; `--full` adds C/Rust consumers and five-target conformance (read-only); `--refresh` regenerates playground evidence. **Fast path:** docs/site/rules-only changes (every path under `docs/**`, `site/**`, any `*.md`, or `.github/**`) skip the local gate and mandatory review; run `python3 scripts/docs-check.py` or `./scripts/docs-build.sh` only as a quick sanity check and say so in the PR. |
| Review (mandatory) | Every PR outside the fast path passes the combined `code-review` flow before merge, including `crates/**`, `runtimes/**`, `scripts/**`, `playground/**`, `editors/**`, and non-Markdown config. Docs/site/rules-only PRs are exempt; all required checks still apply. `crates/**` and `runtimes/**` need the `code-review:` marker checked by `pr policy`. |
| Merge | Squash merge; branch deleted automatically; `main` stays linear. Required checks always pass. Non-fast-path PRs merge only after review is complete with a recorded `APPROVE` verdict for the reviewed head and no open `blocker`/`should`. Fast-path PRs merge once required checks pass. |
| Required checks | `build lt`, `rust (ubuntu)`, `rust (windows-latest)`, `actionlint`, `conformance (ts)`, `conformance (c) + consumer`, `conformance (rs) + consumer`, `docs`, `pr policy`. Python/Go conformance and macOS run on `main` only. |
| Release | Two phases, see `engineering/release.md`: `release.sh vX.Y.Z` opens the bump PR; after merge, `release.sh vX.Y.Z --finish` tags and pushes; CI publishes. |

`ci.yml` deliberately has no `paths-ignore`: every PR must run at least one job
or required checks stay "Expected" forever.

### Fast path (no review)

A PR whose changed paths are all `docs/**`, `site/**`, any `*.md` file, or
`.github/**` is a docs/site/rules-only change:

- Before starting reviewers, check `git diff --name-only <base>...<head>`; if all paths match, stop — do not run `code-review`.
- No reviewer, no `APPROVE` verdict, no round budget, no local `./scripts/check.sh`.
- Squash merge once all required checks pass.

Everything else — `crates/**`, `runtimes/**`, `scripts/**`, `playground/**`,
`editors/**` — uses the full path.

### PR policy check

`.github/workflows/pr-policy.yml` enforces, for PRs touching `crates/**` or
`runtimes/**`:

- **Review marker** — the PR body has a line matching `code-review: clean`,
  `code-review: fixed — …`, or `code-review: skipped — …`. The
  `no-code-review` label is the escape hatch. Legacy `sol-loop:` lines and the
  `no-sol-loop` label remain accepted during transition.
- **Changelog** — the PR changes `CHANGELOG.md`; the entry goes under
  `## Unreleased`. The `no-changelog` label is the escape hatch.

`docs/**`, `site/**`, `editors/**`, and other fast-path PRs do not trigger
either check; `editors/**` still needs review.

### PR body template

```text
code-review: <clean | fixed — findings | skipped — reason>
reviewed head: <sha>
reviewer: <model>
rounds: <n>
verdict: <APPROVE | ...>
```

## Existing-code audits

`code-review` reviews changes. Existing code without a diff is audited per unit
with `code-audit` and `engineering/audit/README.md`: one unit per session, risk
order, cheap read-only reviewer, capped at 3 rounds (5 for security/data loss/
concurrency). Results go to `engineering/audit/<YYYY-MM>.md` via a docs PR. An
audit is not a substitute for the gate or conformance.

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

Update the list when a required job is renamed.

## Parallel threads

- Before committing, run `git status --short` and `git log --oneline -5`. Commit only the files you created or modified in this session.
- Working-tree changes that are not yours: do not commit, stash, or discard them; report them to their owner.
- Do not `push --force` to `main`. Rebase only your own branch with `--force-with-lease` against the head you observed.
- One PR per change. Do not stack several goals on one branch.
- If a tag or release appears that you did not create, check `git ls-remote --tags origin` and `gh release view <tag>` before publishing; a local tag may not be pushed.

## Skills

Skills live in `~/.agents/skills/` (user level), not in this repository; they do
not affect the compiler and are not needed to use Lingua Tungga. Primary skills
in this workflow: `after-grill`, `to-spec`, `to-tickets`, `implement`, `tdd`,
`code-review`, `retro`, `auto-nudge`, `swarm`, `grilling`, `grill-with-docs`,
`domain-modeling`, `code-audit`, `research`, `writing-for-agents`.

Deliberately not installed:

| Skill | Reason |
|---|---|
| `council` | Needs multiple providers; conflicts with the single-provider, provider-agnostic review policy. |
| `full-send`, `full-stop` | Give blanket permission to merge without the mandatory review rule for non-fast-path changes. |
