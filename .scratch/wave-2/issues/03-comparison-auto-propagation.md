# 03: Comparison auto-propagation for Result<T, NumError>

**What to build:** The existing numeric `Result<T, NumError>` auto-propagation rule extends to `==`, `!=`, `<`, `<=`, `>`, and `>=`: mixed operands evaluate left to right, return the first `Err` directly, or unwrap and compare, yielding `Result<Bool, NumError>`; plain operands still yield `Bool`.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Any comparison with a `Result<T, NumError>` operand returns `Result<Bool, NumError>`, evaluates operands left to right, and returns the first `Err` directly.
- [ ] Comparisons with only plain operands keep returning `Bool` with unchanged semantics.
- [ ] `&&`, `||`, `!`, and `if` conditions remain `Bool`; callers consume the propagated comparison with `?` or `match`.
- [ ] Auto-propagation applies only to the existing `NumError` rule, not arbitrary `Result<T, E>` or user functions.
- [ ] Behavior is identical across all five Targets, the interpreter, and verifier evaluation; spec and conformance/crate tests cover it at the approved seams.
