# Five-target parity is a strict invariant

One `.lt` source compiles to ordinary libraries for TypeScript, Python, Go, C, and Rust with identical observable behaviour. A feature that cannot be mapped to one of the targets is a compile error, not a target-specific behaviour, and user code must pass the host checkers with readable output; the runtime is inlined and `api` is target-native.

_Consequences_: features that need different semantics per host are rejected, and every language change must ship with five-target conformance evidence.
