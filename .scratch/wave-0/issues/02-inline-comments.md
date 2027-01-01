# 02: Reject inline comments in the compiler front end

**What to build:** Make `lt check`, `lt build`, `lt test`, and `lt fmt` reject comments that share a line with code, using the same rule message, while comments on their own lines remain valid.

**Blocked by:** None (can start immediately)

**Status:** resolved

- [x] `lt check` rejects an inline `//` comment with a clear diagnostic and exit code 1.
- [x] `lt check` rejects an inline `/* ... */` comment that shares a line with code.
- [x] Standalone comment lines remain accepted by `lt check` and `lt fmt`.
- [x] `lt fmt` reports the permanent rule message instead of "not supported yet".
- [x] The spec wording says the compiler rejects inline comments, not only the formatter.
- [x] Tests fail before the change and pass after at the CLI seam.
