# 08: Host-only values in lt call and config overlays

**What to build:** The pure interpreter and `lt call` represent and evaluate `Decimal<S, W>`, `Bytes`, and `JsonNumber` end to end, including `json.*`, `utf8.parse_decimal`, `decimal.*`, and `bytes.*`, while keeping the canonical JSON wire contract and widening pure-LT config overlay preflight in sync.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] The interpreter value model and runtime support `Decimal` (checked arithmetic, rounding, conversions, `parse_decimal`, `Display`/`Eq`/`Ord`), `Bytes` (all `bytes.*` operations including endian helpers and text conversions, `Display`/`Eq`/`Ord`), and `JsonNumber` (validation, comparison, conversion to `Decimal`, `json.parse`/`stringify`/`pretty`/`number`, `Display`/`Eq`/`Ord`).
- [ ] `lt call` accepts and returns these values through the existing canonical JSON contract for `--json` unchanged (Decimal as canonical string, Bytes as byte-integer array, JsonNumber as exact lexeme).
- [ ] Default non-`--json` `lt call` output uses the language structural Display format for host-only values, consistent with other value types.
- [ ] Function values and handles remain unsupported by `lt call` with clear errors.
- [ ] Pure-LT config overlay preflight accepts `Decimal`, `Bytes`, `JsonNumber`, `json` operations, and `utf8.parse_decimal` now that the interpreter supports them, while still rejecting unsupported constructs before evaluation with file/line diagnostics; the supported config surface is documented.
- [ ] CLI/crate tests and conformance verify interpreter behavior matches the host backends; CLI and spec/docs are updated.
