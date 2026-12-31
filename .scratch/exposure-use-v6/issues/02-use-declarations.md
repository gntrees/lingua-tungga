# 02: Use declarations (`use` replaces `import`)

**What to build:** Authors can bind dependency **Package**s with `spec, spec :: use ["key"]` using the existing source-first structure: aliases, comma multi-import, item lists, trailing dependency key, same-dependency default, unused-binding errors, collision rules, and cycle rejection. `use` is an active keyword and `from` remains an ordinary identifier. The existing v3 migration path renders v6 `use` syntax. The old `import` keyword remains temporarily accepted until the final v6 contract ticket.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Same-dependency and keyed `use` declarations work with existing source-first, alias, comma, item-list, and dependency-resolution behavior.
- [ ] Item lists bind local names and reject unknown/private items, duplicates, wildcards, empty lists, and unused bindings as before.
- [ ] `use` is an active keyword; `from` remains usable as an ordinary identifier in fields, parameters, `.from`, bindings, and calls.
- [ ] `lt migrate` (existing v3 path/URL migration) emits v6 `use` syntax.
- [ ] `lt fmt` renders `use` declarations canonically and is idempotent.
- [ ] CLI end-to-end tests cover `use` behavior, unused/visibility diagnostics, `from` identifier preservation, and migration output.
