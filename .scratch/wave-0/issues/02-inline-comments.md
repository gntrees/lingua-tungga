# 02: Reject inline comments in the compiler front end

**What to build:** Make `lt check`, `lt build`, `lt test`, and `lt fmt` reject comments that share a line with code, using the same rule message, while comments on their own lines remain valid.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `lt check` rejects an inline `//` comment with a clear diagnostic and exit code 1.
- [ ] `lt check` rejects an inline `/* ... */` comment that shares a line with code.
- [ ] Standalone comment lines remain accepted by `lt check` and `lt fmt`.
- [ ] `lt fmt` reports the permanent rule message instead of "not supported yet".
- [ ] The spec wording says the compiler rejects inline comments, not only the formatter.
- [ ] Tests fail before the change and pass after at the CLI seam.
