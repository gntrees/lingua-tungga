# 02: Config overlay preflight for unsupported helpers

**What to build:** Before evaluating a config/profile `.lt` overlay, reject use of types or helpers the pure interpreter cannot evaluate — `Decimal`, `Bytes`, `JsonNumber`, JSON/Decimal/Bytes packages and operations, and `utf8.parse_decimal` — with a clear file/line diagnostic. Any config that passes validation must be genuinely evaluable, and the supported pure-LT config surface is documented.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] `lt check`/`lt build`/config evaluation rejects config or profile `.lt` using unsupported types/helpers before running the interpreter.
- [ ] Diagnostics identify the file/line and the unsupported type/helper clearly.
- [ ] Supported `map`/`list`/`utf8` (except `parse_decimal`)/`option`/`result`-style pure config usage continues to work.
- [ ] Validation accepts only helpers that the interpreter can actually execute, not merely any `std` package name.
- [ ] Documentation of pure-LT config overlays lists the supported surface and the preflight rule.
- [ ] CLI-seam tests cover rejected and accepted config overlays.
