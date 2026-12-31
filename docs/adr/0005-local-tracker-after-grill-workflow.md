# Local markdown tracker and after-grill workflow

Locally initiated work uses the local markdown issue tracker under `.scratch/<feature-slug>/` (spec plus one ticket file per vertical slice); issues arriving from outside live in GitHub Issues. After a design grill reaches shared understanding, work runs the `after-grill` pipeline: spec → tickets → mandatory 30-minute auto-nudge → TDD implementation → combined three-axis code review before the PR → retro.

_Consequences_: plans and tickets are versioned with the work instead of scattered in `engineering/`; reviewed heads are recorded in the PR body with the `code-review:` marker, and docs/site/rules-only PRs keep the no-review fast path.
