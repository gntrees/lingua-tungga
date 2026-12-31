# Domain Docs

How the engineering skills should consume this repository's domain documentation when exploring the codebase.

## Before exploring, read these

- **`GLOSSARY.md`** at the repo root.
- **`docs/adr/`**: read the ADRs that touch the area you are about to work in.

Use the glossary's vocabulary in specs, tickets, test names, and refactor proposals. Do not drift to synonyms the glossary lists under `_Avoid_`.

## File structure

Single-context repository:

```
/
├── GLOSSARY.md
├── docs/
│   ├── adr/
│   │   ├── 0001-package-struct-receiver-functions.md
│   │   └── 0002-five-target-parity-invariant.md
│   └── agents/
│       ├── issue-tracker.md
│       ├── domain.md
│       └── workflow.md
└── crates/
```

## Use the glossary's vocabulary

When output names a domain concept — an issue title, a refactor proposal, a hypothesis, or a test name — use the term defined in `GLOSSARY.md`. If the concept you need is not in the glossary, either you are inventing language the project does not use (reconsider), or there is a real gap to raise during a `domain-modeling` session.

## Flag ADR conflicts

If your output contradicts an existing ADR, surface it explicitly rather than silently overriding:

> _Contradicts ADR-0002 (five-target parity invariant), but worth reopening because…_

## Language

All repository documents are written in English; the site docs check rejects common Indonesian function words in public pages.
