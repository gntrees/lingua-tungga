# 18: Final verification and closeout

**What to build:** Verify the whole test-reliability program against its exit criteria and record the closeout summary.

**Blocked by:** 01, 02, 03, 04, 05, 06, 07, 08, 09, 10, 11, 12, 13, 14, 15, 16, 17

**Status:** ready-for-agent

- [ ] All 14 units have current audit reports and zero open `blocker`/`should` findings (or declined with evidence).
- [ ] Every fixed finding has a named regression test at an **Approved seam**, and no audit finding repeats a previously fixed bug.
- [ ] Direct seam suites for `lt-interp` and `lt-wasm` exist, and process docs are updated.
- [ ] `./scripts/check.sh --full` and five-target **Conformance** are green; working tree is clean and the closeout summary is recorded.
