# Issue tracker: Local Markdown

Specs and tickets for this repository live as markdown files in `.scratch/`.
External issues (reported by someone outside the local workflow) live in the
GitHub issue tracker at `gntrees/lingua-tungga` and are read with `gh issue view`.

## Conventions

- One feature per directory: `.scratch/<feature-slug>/`
- The spec is `.scratch/<feature-slug>/spec.md`
- Implementation issues are one file per ticket at `.scratch/<feature-slug>/issues/<NN>-<slug>.md`, numbered from `01` in dependency order, never a single combined tickets file
- Ticket status is recorded in a `Status: ready-for-agent` / `claimed` / `resolved` line near the top of each issue file
- Blocking edges are a `Blocked by: NN, NN` line near the top; a ticket is unblocked when every listed blocker is resolved
- Comments and conversation history append to the bottom of the file under a `## Comments` heading

## When a skill says "publish to the issue tracker"

Create or update files under `.scratch/<feature-slug>/` (creating the directory if needed).

## When a skill says "fetch the relevant ticket"

Read the file at the referenced path. The user will normally pass the path or the ticket number directly.

## External issues

An issue that arrives from outside this workflow lives in GitHub Issues. Fetch it with `gh issue view <number> --json title,body,comments` and treat its tracker id as the spec reference for the work. Do not mirror it into `.scratch/` unless the work grows local tickets; record the GitHub reference in the feature directory when you do.

## Wayfinding operations

Used by `/wayfinder`. The **map** is a file with one **child** file per ticket.

- **Map**: `.scratch/<effort>/map.md` (the Notes / Decisions-so-far / Fog body).
- **Child ticket**: `.scratch/<effort>/issues/NN-<slug>.md`, numbered from `01`, with the question in the body. A `Type:` line records the ticket type (`research`/`prototype`/`grilling`/`task`); a `Status:` line records `claimed`/`resolved`.
- **Blocking**: a `Blocked by: NN, NN` line near the top. A ticket is unblocked when every file it lists is `resolved`.
- **Frontier**: scan `.scratch/<effort>/issues/` for files that are open, unblocked, and unclaimed; first by number wins.
- **Claim**: set `Status: claimed` and save before any work.
- **Resolve**: append the answer under an `## Answer` heading, set `Status: resolved`, then add a context pointer (gist + link) under the `## Decisions so far` heading in `map.md`.
