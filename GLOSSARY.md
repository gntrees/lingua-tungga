# Lingua Tungga

Lingua Tungga is a portable core language: one source for pure logic and data
models that must behave identically across host languages.

## Language

**Package**:
A nominal namespace declared with `name :: package { ... }`; its identity is `(dependency, package name)` and it becomes one host module.
_Avoid_: module, class, file namespace

**Struct**:
A nominal product type with named fields, constructed with mandatory named arguments.
_Avoid_: record, object, class

**Enum**:
A nominal sum type with variants and optional payloads, matched exhaustively.
_Avoid_: union, tagged union, algebraic type

**Handle**:
An opaque host-owned value declared with `api ... :: handle`; it cannot be inspected, compared, ordered, or displayed.
_Avoid_: opaque type, pointer, resource id

**Receiver function**:
A package-level procedure whose first parameter is a `struct` or `enum` type, callable directly or with receiver syntax `value.proc(...)`; there is no implicit `self`.
_Avoid_: method, member function

**Export**:
The per-declaration visibility marker; declarations are private to their **Package** without it.
_Avoid_: public, pub

**Api**:
The target-facing contract marker that exposes a declaration to the host; the `api` surface is target-native and `api abi` is an optional self-contained C ABI v1 refinement.
_Avoid_: FFI, interface

**Boundary mode**:
The rule for handling host values at an **Api** boundary: `convert` (default) or `trap`, overridable per procedure as `api(convert)` or `api(trap)`.
_Avoid_: coercion mode, ABI mode

**Embedding**:
One `embed` field in a **Struct** that permits one-step widening from the outer struct to the embedded struct type.
_Avoid_: inheritance, subclass, mixin

**Std package**:
An explicit standard-library **Package** imported from the built-in `std` dependency, such as `list`, `map`, `json`, or `utf8`; library types must be imported.
_Avoid_: prelude, global stdlib

**Native package**:
An interface-only **Package** declared with `name :: native { ... }` whose implementation is supplied by a **Provider** for each **Target**.
_Avoid_: foreign package, binding crate

**Provider**:
A root-configured executable plugin per **Target** that supplies implementation artifacts for a **Native package**.
_Avoid_: plugin, backend binary

**Import v5**:
The source-first import syntax where imports name packages rather than file paths, share one dependency key per declaration, and reject unused imports.
_Avoid_: file import, path import

**Lockfile**:
`lt.lock` version 2, written only by `lt add`, `lt remove`, and `lt update`, pinning sources, commits, and checksums for deterministic builds.
_Avoid_: dependency file, manifest lock

**Vendor**:
The `vendor/` directory produced by `lt vendor`, holding locked sources for offline builds.
_Avoid_: offline cache, vendored deps

**Target**:
One host output language: TypeScript, Python, Go, C, or Rust.
_Avoid_: backend, output language

**Project profile**:
A named configuration layer that overrides a project's manifest settings when selected for a run of the toolchain.
_Avoid_: build profile, config profile, target profile, profile

**Conformance**:
One `.lt` test suite run with identical expected values on every **Target**, defining the five-target parity guarantee.
_Avoid_: parity tests, golden suite

**Verification**:
The `lt verify` tiers (contracts, explicit-state models, symbolic/SMT obligations, refinements) that check properties of real `.lt` packages.
_Avoid_: proof checker, property tests

**Ghost syntax**:
Declaration-only syntax for contracts and models consumed by **Verification** and erased from emitted library code.
_Avoid_: annotations, specs

## Engineering

**Approved seam**:
One of three public boundaries for behaviour tests: the `lt` CLI with `.lt` source, Rust public crate APIs, or target contract surfaces. Tests assert observable results at an approved seam, never private helpers or internal shapes.
_Avoid_: test hook, internal boundary

**Code audit**:
A read-only review of existing code, run one component at a time to find latent bugs and recorded separately from `code-review`; it does not replace the gate or **Conformance**.
_Avoid_: static analysis, test run, code review
