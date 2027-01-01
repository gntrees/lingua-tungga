# 09: Verification helper and host-only value expansion

**What to build:** Verification derives helper support from one shared catalog/status source; all portable Wave 1 and Wave 2 helpers work in the shared verifier interpreter and five target harnesses; host-only values work in the shared verifier IR interpreter while target harnesses keep explicit `unknown` status.

**Blocked by:** 04, 05, 06, 07, 08

**Status:** ready-for-agent

- [ ] Hardcoded/divergent helper method-arity duplication is replaced by a shared catalog/status source; unsupported constructs remain explicit `unknown: unsupported-construct` with reasons.
- [ ] All portable Wave 1 helpers (`utf8.byte_len`, `utf8.utf16_len`, `utf8.find`, `utf8.lines`, `utf8.repeat`, `dict.empty`, `set.is_subset`, `set.is_superset`, `set.symmetric_difference`, `int.abs`, `expect.contains`) and Wave 2 portable helpers (`hex`/`base64` encode/decode, the five `option`/`result` combinators, contextual `utf8.parse`, `utf8.parse_bool`, and `expect.some`/`none`/`ok`/`err` where applicable) are supported in the shared verifier IR interpreter and the five target harness generators with semantics matching the runtimes.
- [ ] Host-only values (`Decimal`, `Bytes`, `JsonNumber`, `parse_decimal`) are supported in the shared verifier IR interpreter through the shared interpreter value model; target-generated harnesses report explicit `unknown: unsupported-construct` for host-only constructs rather than diverging.
- [ ] Solver/evaluator handling of helpers stays explicit: expressible helpers are encoded and unsupported forms report explicit `unknown` reasons.
- [ ] Verification docs/README and support status tables are updated; tests at the approved seams (`lt verify` CLI and public crate APIs) cover supported helpers and explicit unknown cases.
- [ ] Spec and guides describing verification support are updated.
