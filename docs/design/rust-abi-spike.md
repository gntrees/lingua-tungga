# Rust ABI spike

Status: historical spike result, 2026-12-06. This experiment predates the
shipped Rust backend (0.11.0) and was not adopted as its design: current Rust
output uses idiomatic native Rust for both `api` and non-`api`
([backends/rust.md](../backends/rust.md)), not the C-ABI plan below. The spike
uses pre-0.17 `Str`/`Int` names (current types are `Utf8` and fixed-width
integers). A C-compatible FFI profile remains deferred; the unmerged
`feat/api-abi-contract` branch's C ABI v1 (`api abi`) proposal parses and
type-checks on all five targets, while only C emits `lt_abi.*` artifacts; it is
not part of current main or 0.18.0. Companion to the
[portability matrix](portability-matrix.md) and the C contract in
[c.md](../backends/c.md).

## Question

Can Rust host the runtime-free `api` profile — plain records, fixed arrays,
tag-plus-payload enums, `Option`/`Result`, and `Str` — with a real C caller and
no Rust runtime initialization? The matrix ranked Rust `M` and put it first;
this spike tests the expensive assumptions before an emitter exists.

## Setup

`spikes/rust-abi/` is a standalone Cargo package (detached workspace):

- `#[repr(C)]` structs for records and array wrappers.
- **Explicit tag + union** for enums, `Option`, and `Result`; not Rust `enum`.
  `repr(C)` enums are avoided on purpose so the C layout is fully under the
  emitter's control.
- `Str` is `{ *const u8, usize }`.
- `staticlib` + `cdylib`; the consumer links the staticlib with `cc`.
- Arithmetic uses `wrapping_add`/`wrapping_mul`; string length counts Unicode
  scalar values.
- Layout probes return Rust `size_of`/`offset_of`; the C caller compares them
  with `sizeof`/`offsetof`.

Reproduce:

```sh
bash spikes/rust-abi/build.sh
```

## Result

All checks pass, including:

- a record (`Book`) with `Str` + `i64` passed and returned by value;
- a fixed array wrapper (`[i64; 2]`) in a record passed and returned by value;
- enum/`Option`/`Result` tags and payloads read from C and written by Rust;
- `Book`, `Grid`, `Genre`, `OptBook`, and `Result` sizes and payload offsets
  identical between Rust and C;
- `INT64_MAX + 1 == INT64_MIN` and `(1 << 62) * 4 == 0` through wrapping;
- `"héllo"` has length 5, not 6;
- no Rust runtime initialization, no exported Rust metadata needed by the C
  caller.

The spike does not cover Windows/macOS ABI, large-aggregate `sret` beyond these
sizes, panic paths, or the lifetime of a returned `Str`.

## Decisions for a Rust backend (historical; not adopted by the shipped emitter)

1. **`api` uses the C shape, non-`api` is idiomatic Rust.** An `api` struct is
   `#[repr(C)]`; an `api` enum/Option/Result is an explicit tag + union. Private
   and non-`api` declarations use ordinary Rust types and enums, per Q2.
2. **Zero external crates.** The runtime is generated and uses only `std`:
   code-point string helpers, insertion-ordered `Dict`, sorted `Map`/`Set`,
   wrapping integers, and a hand-written JSON layer, matching the other
   backends (Q3).
3. **Wrapping is explicit.** Generated `Int` arithmetic calls `wrapping_*`;
   debug builds must not panic. A conformance case already exists for the
   language-level rule.
4. **`Str` ownership needs a runtime arena.** Parameters are borrowed
   `{ptr,len}`; returned strings cannot be raw borrows. The Rust runtime will
   use a thread-local arena (same contract as C: valid until
   `lt_arena_reset()`), or a caller-owned buffer for `api` returns. This is the
   first implementation decision after the spike.
5. **No panic across FFI.** `api` functions either contain no panicking paths
   or wrap the body in `catch_unwind` and abort; a Rust panic must not unwind
   into C.
6. **Crate layout.** One generated crate with a module per package, plus
   `staticlib`/`cdylib` output and a generated `lt_api.h`; tests run with
   `cargo test`.

## Go / no-go

Go. The runtime-free contract survives Rust with no language limitations. The
remaining work is emitter/runtime plumbing, not a different data model. The
first full-backend milestone should be a Rust `api` C consumer equivalent to
`spikes/rust-abi/`, then the 98-test conformance suite, then `0.11.0`.
