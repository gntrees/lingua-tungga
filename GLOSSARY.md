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

**Type alias**:
A package-level declaration that names another type as a transparent synonym, optionally parameterized by generic type arguments, without creating a new nominal type.
_Avoid_: newtype, nominal alias, branded alias

**Handle**:
An opaque host-owned value in an **Api** surface; it cannot be inspected, compared, ordered, or displayed.
_Avoid_: opaque type, pointer, resource id

**Built-in trait**:
One of `Eq`, `Ord`, or `Display`; a structural capability required by the checker and propagated through generics, never a user-declared trait or a written generic bound.
_Avoid_: typeclass, trait bound, constraint syntax

**No-result**:
A procedure or function type whose result is omitted; it produces no value. The checker's internal representation is not a source-level type.
_Avoid_: `Unit` type, void type

**Receiver function**:
A package-level procedure whose first parameter is a `struct` or `enum` type, callable directly or with receiver syntax `value.proc(...)`; there is no implicit `self`.
_Avoid_: method, member function

**Exposure**:
The package-level visibility declaration at the end of a **Package** that exposes selected items to other **Package**s; unlisted declarations stay private.
_Avoid_: export, inline export, public, pub

**Public exposure**:
An **Exposure** visible to any **Package** that imports the exposing **Package**.
_Avoid_: unqualified exposure, default exposure

**Qualified exposure**:
An **Exposure** restricted to explicitly listed audience **Package**s, identified by `(dependency, package)`.
_Avoid_: friend export, export to module, package-private

**Audience**:
The **Package**s listed by a **Qualified exposure**; only those Packages may import the exposed items.
_Avoid_: allowed modules, friends, targets

**Effective audience**:
The **Audience** of a declaration's original **Exposure**; a public exposure has every **Package** as its effective audience. A **Re-exposure** may not widen it.
_Avoid_: propagated visibility, re-export audience

**Originating package**:
The **Package** that declares an item; a **Re-exposure** does not change it or transfer ownership.
_Avoid_: owner package, source module

**Re-exposure**:
Listing an imported local binding in a **Package**'s **Exposure** so other **Package**s can import the same item; nominal identity stays with the **Originating package**.
_Avoid_: re-export, proxy, alias export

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
An explicit standard-library **Package** made available through a **Use declaration** from the built-in `std` dependency, such as `list`, `map`, `json`, or `utf8`; library types must be used explicitly.
_Avoid_: prelude, global stdlib

**Native package**:
An interface-only **Package** declared with `name :: native { ... }` whose implementation is supplied by a **Provider** for each **Target**.
_Avoid_: foreign package, binding crate

**Provider**:
A root-configured executable plugin per **Target** that supplies implementation artifacts for a **Native package**.
_Avoid_: plugin, backend binary

**Use declaration**:
The source-first package-binding declaration introduced by keyword `use`; it names packages rather than file paths, shares one dependency key per declaration, and rejects unused bindings.
_Avoid_: import, Import v5, file import, path import

**Lockfile**:
`lt.lock` version 3, written only by `lt add`, `lt remove`, and `lt update`, storing a resolved dependency graph per effective **Project profile** stack and pinning sources, commits, and checksums for deterministic builds.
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

**Build entry**:
A **Package** identity (`<package>` or `<dependency>/<package>`) selected for a build, explicitly on the command line or through `[build.packages]`, together with the **Target** chosen for it.
_Avoid_: build root, target package, input file

**Config overlay**:
A pure, `std`-only Lingua Tungga function (`lt.config.lt` project overlay or `lt.profiles/<name>.lt` profile overlay) that receives a `ConfigContext` and returns a `ConfigOverlay` merged above the static manifest layers.
_Avoid_: executable config, dynamic config, `.lt` manifest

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
