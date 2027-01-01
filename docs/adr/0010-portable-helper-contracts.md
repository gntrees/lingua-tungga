# Portable helper contracts favour five-target parity over host behaviour

Standard-library helpers had drifted toward host language semantics across the
five targets (for example C's ASCII-only casing/trimming versus Unicode host
behaviour, and `trim_indent` edge cases), which conflicts with the five-target
parity invariant. Helper contracts are therefore specified explicitly in the
specification: `utf8.trim` and `utf8.parse_int` trim ASCII whitespace only,
`utf8.parse_decimal` accepts no surrounding whitespace, `utf8.lower`/`upper`
perform ASCII-only case mapping for now, and `utf8.trim_indent` uses Unicode
White_Space with one canonical edge-case rule across every runtime, harness, and
the interpreter. New or changed helpers must define the same semantics across
all five targets and declare their interpreter/verification support status.

_Considered options_: inheriting each host's Unicode whitespace/casing
(rejected because the five targets diverge); introducing a shared full Unicode
case-mapping table immediately (deferred as its own feature because it needs
generated tables in every runtime); documenting target differences as allowed
(rejected because parity is a strict invariant).

_Consequences_: Unicode case conversion remains a future explicit addition, and
helper changes need conformance coverage on all five targets rather than relying
on host defaults.
