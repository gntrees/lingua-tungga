# Incremental audit and TDD for change, not a TDD-first rewrite

The compiler already has a large behavioural safety net (workspace tests, five-target **Conformance**, and two completed **Code audit** passes), while post-0.18.0 work left several audit units stale and a few public seams thin. We keep the existing code and tests, complete a risk-ordered audit of every compiler and runtime component, pin every accepted bug with a regression test at an **Approved seam**, and require test-first TDD only for behaviour that changes; a whole-repo TDD rewrite is rejected, and a component may be rewritten incrementally only by exception when characterization tests protect its contract.

_Considered options_: rewriting the repository TDD-first (rejected because the existing suite and conformance assets capture working behaviour, the compiler has five-target parity obligations, and no primary TDD source recommends whole-codebase rewrites); keeping only the existing gate (rejected because past audits found bugs the gate did not catch).

_Consequences_: audit reports remain read-only artefacts and fixes are ordinary reviewed changes; existing tests are grandfathered and structure-coupled tests migrate to approved seams when touched; TDD compliance is enforced in review rather than by a new CI gate.
