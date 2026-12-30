# Lingua Tungga — Project Plan

> **Historical, except §9.** This document records the plan before v2. The syntax
> and tables in it (including `Map.empty()` and type sharing) no longer apply; see
> [`docs/spec.md`](docs/spec.md) for the current state. The syntax examples (§3) and
> micro-decision list (§11) were aligned with v2 on 2026-12-02. The status table at
> the top of §9 is maintained; its "v1 history" subsection is the archive.

> This document is the outcome of a design session locked decision by decision. All decisions below are approved; those not yet locked are listed explicitly in the **Unlocked Micro-Decisions** section, so that no assumptions stay hidden.

- Language name: **Lingua Tungga**
- File extension: `.lt`
- Compiler: Rust, binary `lt`
- Runtime: `lingua-tungga-runtime` (inlined into the output, not an external dependency)
- License: **MIT**
- v1 targets: **TypeScript, Python, Go, C, Rust** (100% conformance, not "almost")
- Design status: **v2 (current, already in `main`)** — `class` removed, replaced by
  `package` + `struct` + receiver functions. Decision ledger & rationale:
  [`engineering/v2-decisions.md`](engineering/v2-decisions.md).

---

## 1. Positioning

Lingua Tungga is a **portable core language**: a single source for pure logic and data models that must behave identically across multiple host languages.

**Lingua Tungga is not:**

| Not | Reason |
|---|---|
| Haxe | No UI, no cross-platform apps, no GC/runtime of its own |
| Code generator/SDK generator | The output is a real library used by the host language, not a stub |
| Scripting language | No IO, no `main`, output = library |
| Dynamic language | Nominal typing, no `any`, no `Dynamic` |
| Per-target DSL | No conditional per-target code in the portable library |

**Canonical use case:** business rules, algorithms, validation, domain models that must exist identically in a Go backend, a Python service, and a TypeScript frontend — without triple maintenance and without behavioral drift.

**Differentiators that must not be violated** (every new feature must pass all five):

| Axis | Consequence |
|---|---|
| 3-target parity | A feature that cannot be mapped to one of the targets = compile error, not different behavior |
| Readable output + passes host checkers | `tsc --strict`, `mypy --strict`, `go vet`, empty `gofmt -l` |
| Nominal without typeclass/HKT | No abstraction that needs dictionary passing or witnesses |

The fourth axis, **templating as core syntax** (template literals, tagged templates, JSX),
differentiates LT from protobuf — but it must not violate the three axes above.

On the "purely functional language" axis (eager, ADT, `Option`/`Result`, no typeclass) LT
does look like Elm. What sets it apart is not expression semantics, but the three axes above.
Therefore LT will **not** add typeclasses, HKT, `impl` blocks, or IO to chase differentiation
on that axis.

---

## 2. Locked Decisions

### 2.1 Core semantics

| # | Decision |
|---|---|
| 1 | v1 scope: **pure computation + data + templating**. Zero IO, zero async, zero concurrency, zero global mutable state. |
| 2 | Output: **readable user code**, inline runtime need not be readable. |
| 3 | **Strict semantics**: a feature that cannot be mapped to a target = compile error, not a silent difference. |
| 4 | Nominal typing. **No free null** (`Option<T>`), **no exceptions as normal control flow** (`Result<T, E>`). |
| 5 | **All values immutable.** `mut` only for local variables. Struct fields are never mutable; package bindings are immutable. |
| 6 | Generics: only on `struct`, `enum`, functions, with built-in constraints (`Eq`, `Ord`, `Display`). No higher-kinded types. |
| 7 | **No user-defined interface/trait/typeclass.** Only built-in traits. |
| 8 | **No inheritance**, no `override`, no `abstract`. |
| 9 | **All code is package-level function.** No methods inside types; receiver functions are declared with the first parameter typed as a struct/enum. |

### 2.2 Arithmetic & strings

| # | Decision |
|---|---|
| 10 | `Int` = i64, **overflow wrapping** (defined, not UB). |
| 11 | `Float` = f64 IEEE-754, `NaN` follows the standard. |
| 12 | No implicit `Int` ↔ `Float` conversion. |
| 13 | `Str` = immutable, indexed per **Unicode code point**, not byte. |
| 14 | String literals only `"..."` (no `'`, no char type). |

### 2.3 Program structure

| # | Decision |
|---|---|
| 15 | The unit that can be imported is **only a package**, not a file and not a loose symbol. |
| 16 | Private by default; explicit `export` for structs, enums, functions, and bindings. |
| 17 | Namespace = `package`, written explicitly with a `{ }` block. One file may contain more than one package. The file path is not the namespace, but it determines the output location. |
| 18 | **Import cycles are forbidden** (Go does not support them, and a cycle = a design error). |
| 19 | **Named arguments are mandatory** for construction: `User(name: "a", age: 1)`. Positional is rejected. |
| 20 | Receiver function = a function whose first parameter is typed as a struct/enum, required to be in the same package as that type. No implicit `self`; `p.f()` ≡ `f(p)`. |

### 2.4 Syntax features

| # | Decision |
|---|---|
| 21 | Backtick template literal with `${expr}`, `expr` must be `Display`, result is always `Str`. `Unit` is rejected. Multiline verbatim, no auto-dedent. |
| 22 | **Tagged template**: ``tag`a ${x} b` `` → `tag(parts: List<Str>, values: List<T>)`, `T` is concrete in the static method signature, each `${x}` must be exactly `T` without coercion, invariant `parts.len() == values.len() + 1`. Mixed values go through a user enum. No built-in tags. |
| 23 | **JSX/XML = typed struct literal**, tag name = struct name (PascalCase), attributes = named arguments, children = children. Not a UI framework. |
| 24 | No built-in `Dynamic` type. Heterogeneous needs are solved with an ordinary `enum Value` in the library. |

### 2.5 Packaging & imports

| # | Decision |
|---|---|
| 25 | Direct URL import, no config: `import money { Price } "https://raw.githubusercontent.com/..."`. |
| 26 | The first resolution writes the **commit SHA + checksum** to `lt.lock`; subsequent builds are zero network. |
| 27 | `lt.lock` **must be committed**. `lt update` to refresh. |
| 28 | Dependencies inside a remote file are resolved relative to their origin URL, locked recursively. |
| 29 | No build script, no hooks, no per-target code in published packages. |
| 30 | `lt vendor` for offline/CI builds. |

### 2.6 Output & runtime

| # | Decision |
|---|---|
| 31 | **Library-first**: no `main`. Output per target = a ready-to-use package in `out/<target>/` with a manifest (`package.json`, `pyproject.toml`, `go.mod`). |
| 32 | **Inline** runtime: one file `_lingua_rt.<ext>` (Go: `rt.go` in the same package) per output package, generated once. |
| 33 | User code must pass the native checkers: `tsc --strict`, `ruff` + `mypy --strict`, `go vet` + empty `gofmt -l`. |
| 34 | `Int` in TypeScript = `bigint` + `BigInt.asIntN(64, …)`. Strict beats beauty. |
| 35 | `enum` in Go = tagged struct + type switch, not interface + reflection. |
| 36 | Generics in Go = native type parameters (Go 1.18+), no erasure/simulation. |
| 37 | `Display` is derived automatically and can be overridden via a `to_string` receiver function (also applies in interpolation). `Eq`/`Ord` are derived automatically and **cannot be overridden**. |

### 2.7 Process

| # | Decision |
|---|---|
| 38 | Two layers of testing: `.lt` conformance (run on 3 targets, native runners) + golden/IR snapshots (Rust side). |
| 39 | **A new emitter must not be merged** if that target's conformance is not 100% green. |
| 40 | Monorepo: Rust compiler + 3 runtimes + conformance suite. |
| 41 | Public since M1. |

### 2.8 Package & types (v2)

| # | Decision |
|---|---|
| 42 | `package` must wrap all declarations; no bare declarations, no nesting; 1..N packages per file. |
| 43 | Packages are nominal & file-scoped: they cannot be merged across files. Package names must be unique per build. |
| 44 | Nominal identity = `(package, name)`. One package = one host module = one internal `ModuleId`; one file with 3 packages produces 3 output modules. |
| 45 | Qualified paths have at most 3 segments: `package.{type\|function\|binding}`, `package.Type.Variant`. First-segment resolution: local binding → destructuring result name → package qualifier; ambiguous = error. |
| 46 | Names within a package are unique regardless of letter case (a requirement for valid Go output). |
| 47 | Naming rules are **enforced by the compiler**, not merely documented. |
| 48 | Built-in pseudo-classes become lowercase pseudo-packages: `math`, `map`, `set`, `json`, `expect`, `str`, `list`, `option`, `result`. |
| 49 | JSX: tag = `struct` name (PascalCase); lowercase tag = compile error. |
| 50 | Tests: `test "title" { ... }` as a package item; title unique per package. |
| 51 | `Eq`/`Ord` cannot be overridden; `Display` is overridden via a `to_string` receiver function, and `${…}` interpolation must respect that override. |

---

## 3. Syntax Example (v1 target end state)

```lt
// src/models/user.lt
package models

import common { Address } "./common.lt"

export enum Role {
  Admin
  Member(Int)          // level
  Guest
}

export struct User {
  name: Str
  age: Int
  role: Role
  address: Option<Address>
}

export fn greet(u: User) -> Str {
  `Hi ${u.name}, you are ${u.age}`
}

export fn label(u: User) -> Str {
  match u.role {
    Role.Admin     => "admin"
    Role.Member(n) => `member-${n}`
    Role.Guest     => "guest"
  }
}

export fn city(u: User) -> Str {
  match u.address {
    Some(a) => a.city
    None    => "-"
  }
}

export fn anonymous() -> User {
  User(name: "?", age: 0, role: Role.Guest, address: None)
}
```

```lt
// src/validation.lt
package validation

import models { User }

export fn check(u: User) -> Result<User, Str> {
  if u.age < 0 {
    return Err("age must be >= 0")
  }
  if u.name.len() == 0 {
    return Err("name required")
  }
  Ok(u)
}

export fn check_all(users: List<User>) -> List<Result<User, Str>> {
  users.map(fn(u) => check(u))
}
```

```lt
// src/sql.lt  (tagged template: tag = package-level function)
package sql

export enum SqlArg {
  I(Int)
  S(Str)
}

export struct Query {
  text: Str
  args: List<SqlArg>
}

export fn query(parts: List<Str>, values: List<SqlArg>) -> Query {
  // query construction is safe, per the library strategy
}

export fn find(id: Int) -> Query {
  query`SELECT * FROM users WHERE id = ${SqlArg.I(id)}`
}
```

```lt
// src/view.lt  (JSX = typed struct literal)
package view

import html { Element } "./element.lt"
import models { User } "../models/user.lt"

export fn render(u: User) -> Element {
  <Element tag="div" class_name="user">
    <Element tag="span">{u.name}</Element>
    <Element tag="span">{to_string(u.age)}</Element>
  </Element>
}
```

Note: the package names in the examples (`models`, `validation`, `sql`, `view`, `html`, `common`) must be
unique within a build (§2.8 #43). An example test declaration is in §8.

Usage:

```
$ lt build -t go
→ out/go/go.mod, out/go/rt.go, out/go/user/user.go, ...
$ cd ../my-service && go get ./...   # package ready to import
```

---

## 4. Compiler Architecture

```
.lt source
   │
   ├─ lt-syntax ──────────→ tokens + AST + span
   │
   ├─ lt-hir ─────────────→ resolve imports, desugar
   │                        (template, tagged template, JSX, `?`)
   │
   ├─ lt-typeck ──────────→ all nodes have a final type, no inference left
   │
   ├─ lt-ir ──────────────→ target-neutral IR (typed tree)
   │                        └─ stable S-expr dump (debug + golden test)
   │
   └─ lt-emit-{ts,py,go} ─→ target text, pure emitter (IR → String)
```

**IR is mandatory.** Without IR, three emitters mean three copies of the semantic logic; for a 4th target and beyond this is impossible. With IR, the logic of "what `Result` means" is written once and each emitter only translates shapes.

Emitter rules:

- Pure function `IR -> String`. Does not touch the filesystem/network, keeps no global state.
- **Deterministic** emit order (maps sorted by key, not hash order) so golden files are stable.
- Output naming is decided in the emitter (not in the parser): `calculate_total` → `calculate_total` (Py/Go), `calculateTotal` (TS).

---

## 5. LT → Target Mapping Table

| LT construct | TypeScript | Python | Go |
|---|---|---|---|
| `Int` (i64 wrap) | `bigint` + `BigInt.asIntN` | `int` + `_i64()` masking | `int64` |
| `Float` | `number` | `float` | `float64` |
| `Str` (code point) | `string` (via `Array.from` for index/len) | `str` | `string` + `[]rune` helper |
| `Bool` | `boolean` | `bool` | `bool` |
| `Option<T>` | `Opt<T>` union in `_rt` | `Opt[T]` dataclass | `Opt[T]` generic struct |
| `Result<T,E>` | `Res<T,E>` union | `Res[T,E]` dataclass | `Res[T,E]` generic struct |
| `?` (propagation) | early return `if (isErr(x)) return x` | typed early return | `if r.IsErr() { return r }` |
| `package` | one module per package (`money.ts`) | one module per package (`money.py`) | one package directory per package (`money/`) |
| `struct` + receiver function | frozen object + factory + functions (method sugar) | `@dataclass(frozen=True)` + methods | `struct` + value receiver methods |
| `enum` | discriminated union (`{tag, ...}`) | `@dataclass(frozen=True)` per variant + union type | tagged struct + type switch |
| `List<T>` | `LList<T>` (ReadonlyArray wrapper) | immutable tuple-based class | `LList[T]` slice wrapper (copy-on-write) |
| `Map<K,V>` | `LMap<K,V>` wrapper | immutable dict wrapper | `LMap[K,V]` map wrapper |
| `Set<T>` | `LSet<T>` | `frozenset` wrapper | `LSet[T]` |
| generics | native | `TypeVar` + `Generic` | native type parameters |
| `Display` | `toString()` | `__str__` | `String()` |
| `Eq` | `equals()` (deep) | `__eq__` | `Equal()` |
| `Ord` | `cmp()` | `__lt__` + `__eq__` | `Compare()` |
| template `` `a ${x}` `` | template literal / concat | f-string | `fmt.Sprintf` / concat |
| tagged template | `tag([...parts], [...vals])` with `vals` typed `T[]` | `tag([...], [...])` with `vals` typed `List[T]` | `tag(parts, vals)` with `vals` typed `lt.List[T]` |
| JSX | struct constructor | dataclass constructor | struct literal |
| URL import | not applicable in output (already flattened) | idem | idem |
| `test "title"` | `*.test.ts` file (vitest) | `test_*.py` (pytest) | `*_test.go` (`go test`) |

**Risk notes on this table:**

- `bigint` in TS makes JSON encoding manual and the output less familiar — this is a direct consequence of the i64-wrap decision.
- Python needs i64 masking on every arithmetic operation (`_i64(x)`), which slows execution. Acceptable for a logic library.
- Immutable `List`/`Map` in Go need copy-on-write; more allocation. Accept for now; optimize later without changing semantics.

---

## 6. Inline Runtime

One file per output package:

| Target | File | Contents |
|---|---|---|
| TS | `out/ts/src/_lingua_rt.ts` | `Opt`, `Res`, `LList`, `LMap`, `LSet`, `i64`, Display/Eq/Ord helpers |
| Python | `out/py/lingua_tungga/_rt.py` | `Opt`, `Res`, `LList`, `LMap`, `LSet`, `_i64`, helpers |
| Go | `out/go/rt.go` | `Opt[T]`, `Res[T,E]`, `LList[T]`, `LMap[K,V]`, `LSet[T]` |

The runtime sources live in `runtimes/{ts,py,go}/` in the repo and are embedded into the `lt` binary via `include_str!`. So `lt` is a single binary with no companion files.

**Runtime contract:** API names and shapes are semantically identical across the three runtimes. Every runtime function has its own conformance test, because a bug in the runtime = a bug in every user program.

---

## 7. Package & Import

### 7.1 Declarations

```lt
import money { Price, format } "./wallet/money.lt"
import money "./wallet/money.lt"                         // qualifier: money.Price
import money as cash { Price as P } "./wallet/money.lt"
import post "https://raw.githubusercontent.com/foo/bar/v1.2.0/src/post.lt"
```

There is no `lt.toml` required for consumers. A **publisher** package may have `lt.toml`
(name, version, license) — that is metadata, not a resolution requirement.

- Imports point to a **package**, not a file. The package name is written explicitly and verified to exist
  in the target file.
- One file containing three packages = three `import` lines.
- Destructuring (`{ … }`) is optional; when omitted, the package is bound as a qualifier.
- Aliases (`as`) are allowed in qualifiers and in destructuring result names.

### 7.2 Lockfile

```toml
# lt.lock — MUST be committed
[[package]]
url    = "https://raw.githubusercontent.com/foo/bar/v1.2.0/src/post.lt"
commit = "8f3c...e2"
sha256 = "a91b..."
```

- First build: fetch → resolve tag/branch → commit SHA → checksum → write lock.
- Subsequent builds: verify checksum, **zero network**.
- URL pointing to a branch → warning (its contents may change), but the lock protects.
- `lt update` = refresh all or one URL.

### 7.3 Cache & vendor

- Cache: `~/.cache/lt/<host>/<owner>/<repo>/<sha>/...`
- `lt vendor` → `vendor/` in the project, used automatically if present.
- Security boundary: lock + checksum prevent silent **changes**, not malicious code. This is documented in the README.

### 7.4 Limits

- Import cycle = compile error (with a message showing the cycle).
- Package names must be unique per build; two files with the same package name = compile error.
- Destructured names must exist in the target file **and** be `export`ed; a mismatched name = error.
- No re-exports.
- Qualified paths have at most 3 segments (§2.8 #45).

---

## 8. Test & Conformance Strategy

### Layer 1 — `.lt` Conformance

```lt
// tests/conformance/models/user.lt
package models

test "greet format" {
  let u = User(name: "Ana", age: 30, role: Role.Guest, address: None)
  expect.eq(greet(u), "Hi Ana, you are 30")
}

test "none city" {
  let u = anonymous()
  expect.eq(city(u), "-")
}
```

`lt test -t ts` → generate `out/ts/tests/*.test.ts` → run `vitest`.
`lt test -t py` → generate `test_*.py` → run `pytest`.
`lt test -t go` → generate `*_test.go` → run `go test`.

**One `.lt` file = three executions.** This is the proof of "100%".

### Layer 2 — Golden & IR snapshots (Rust)

- `cargo test` compares emitter output byte-for-byte against snapshots in `tests/golden/<target>/`.
- IR snapshots in `tests/golden/ir/`.
- Regressions are detected without running the 3 runtimes.

### Definition of "target done"

1. All `.lt` conformance tests pass on that target.
2. Output passes `tsc --strict` / `ruff` + `mypy --strict` / `go vet` + empty `gofmt -l`.
3. Golden files are byte-identical.
4. No feature is silently emitted as "not yet supported" — it must be a compile error.

---

## 9. Status & Work Order

Milestones M1–M9 below are the **v1 plan** and now have only historical value: v1 was
built, then replaced by the v2 design (`package` + `struct` + receiver functions) which
changed the declaration layer in all crates. What applies now is the following status table.

**Current snapshot (2026-12-30).** `0.18.0` is the current release baseline:
import v5 with explicit stdlib packages (`#243`), native packages/plugins, and
the v5 low-level types. All five targets pass conformance, and the D12
verification pilot gate is complete (`2b0092d`; `gntrees-sql-builder` PR #60;
see [`engineering/formal-verification-design.md`](engineering/formal-verification-design.md)).
The feature freeze / pilot-driven policy is still in effect (§9b); completing
D12 does not lift it. The `gntrees/sql-builder` pilot is pinned to `0.17.3`
(`#55`) and remains the active work item. Catch-up is complete: `0.18.0`, docs
sync, the portability matrix, and the target readiness gate are in place. The
opt-in `api abi` C ABI v1 refinement ships separately in the next release
(`0.19.0`) under an explicit one-off freeze exception; the freeze remains in
effect for other features. No target expansion is planned now; future target
expansion is governed by
[`engineering/target-readiness.md`](engineering/target-readiness.md).

After the 2026-12-22 audit pass, import v5, explicit stdlib packages, and native
packages changed emitters, CLI, `lt-pkg`, `lt-hir`, and `lt-ir`; relevant audit
reruns are pending (see [`engineering/audit/README.md`](engineering/audit/README.md)).
Dependency management v2 (lock v2, backtracking resolver, sparse registry with
trust hooks, workspaces) shipped in `#195`; multi-version per source remains
deferred to Phase 5.

| Layer | Condition |
|---|---|
| `lt-syntax` — lexer, AST, parser, formatter | done |
| `lt-hir` — package = module, checker, privacy, naming | done |
| `lt-ir` — struct/function/binding/test | done |
| `lt-emit-ts` / `lt-emit-py` / `lt-emit-go` / `lt-emit-c` / `lt-emit-rs` | done; emit + golden |
| `lt-cli` — output naming per package, `api` manifest | done |
| `lt-pkg` — manifest, resolution, lock v2, registry/trust, workspace, vendor | done |
| `lt-playground` / `lt-wasm` — gallery, browser compiler | done |
| `lt-verify` — Tier 1–4, native five-target harnesses, D12 pilot-validated | done |
| Corpus — conformance, examples, playground, golden | migrated to v5 |
| Local gate (`scripts/check.sh --full`) | green: fmt, clippy, workspace tests, five-target conformance, C/Rust consumers, playground + diagnostics |

### Remaining work order

1. ~~**Merge decision.**~~ **Decided 2026-11-27:** merged into `main` as v2 (breaking:
   `class` gone, `pub` → `export`, lowercase stdlib, `Ordering` rejected as a type).
2. **Pilot (in progress).** The SQL builder port in the pilot repo is the proof
   that the `package`/`struct` model is enough for a real library. It is pinned
   to `0.17.3` (`#55`). The D12 verification pilot gate is complete
   (`2b0092d`; pilot PR #60), but the feature freeze remains in effect until an
   explicit policy decision lifts it. Real pilot evidence determines whether a
   feature gap exists; until then the policy is feature freeze / pilot-driven
   work order.
3. ~~**Audit (in progress).**~~ **Complete (2026-12-22) for that tree; reruns
   pending after 0.18.0.** All 12 units were rerun post-low-level-types; every
   finding was fixed or declined with evidence
   ([`engineering/audit/README.md`](engineering/audit/README.md)). Import v5,
   explicit stdlib packages, and native packages changed emitters, CLI,
   `lt-pkg`, `lt-hir`, and `lt-ir` afterward, so the relevant unit reruns are
   pending.
4. ~~**Dependency management v2.**~~ **Shipped in `#195`** (Phases 1–4:
   resolver + lock v2, registry, trust hooks, workspace). Phase 5 multi-version
   per source remains an outline pending real demand.
5. **Feature candidates (undecided, pending pilot evidence).** Only verified
   unshipped candidates remain: manual `equals` override (`Eq`/`Ord` are locked
   as non-overridable) and external schema codegen (listed as deferred in
   [`docs/spec.md`](docs/spec.md)). The opt-in `api abi` C ABI v1 refinement
   ships in `0.19.0` under the explicit one-off exception below. Stale
   candidates removed after the 0.17.2 audit because they already ship:
   `Ordering` in the surface, qualified builtin calls (`list.map(xs, …)`),
   `enum Value` + `json`, nested `match` patterns, and `Map`/`Set` in the API
   surface.
6. **Target expansion (deferred, not scheduled).** No new target is planned
   now. Entry prerequisites, the future definition of done, and deferred work
   are in [`engineering/target-readiness.md`](engineering/target-readiness.md).

### v1 history (archive)

M1 frontend → M2 HIR/typechecker → M3 IR + TS emitter → M4 TS conformance → M5 Python →
M6 Go → M7 package manager → M8 polish/playground → M9 distribution. All were done
for v1; v2 work reuses their results (runtime, package manager, playground, distribution)
and only replaces the declaration layer and the emitters.

## 9b. Direction After M9 (decided 2026-11-27; policy refreshed 2026-12-30)

The policy is **feature freeze / pilot-driven work order** until real pilot
evidence (including DB-backed validation) shows a gap. The D12 verification
pilot gate was completed on 2026-12-30 (`2b0092d`; sql-builder PR #60), but it
is verification evidence only and does not lift the freeze. No target expansion
is planned while this policy is in effect; see
[`engineering/target-readiness.md`](engineering/target-readiness.md). Three
things are locked:

1. **The first user is the author himself.** Pilot project: SQL builder in the `gntrees-sql-builder` repo, rewritten in `.lt` on a new branch, for the TS/Python/Go targets only. `main` in that repo keeps the 15 languages generated the old way; the two are not synchronized. The pilot is pinned to `0.17.3` (`#55`).
2. **The work order is determined by pilot findings**, not by spec completeness. The backlog is written below, and every entry needs a rationale that can be pointed to.
3. **Compatibility: no promise until 1.0.** After 1.0, the meaning of released features is locked; additions go into minor versions. Before 1.0, semantic changes are allowed, but must be recorded in `CHANGELOG.md` and reflected in the playground evidence.

Explicit one-off exception (2026-12-30): the opt-in `api abi` C ABI v1 refinement may ship while the freeze remains in effect for all other features; it does not authorize target expansion. Feature candidates (order not final, pending pilot evidence): manual `equals` override and external schema codegen remain unshipped. `enum Value` + `json`, nested `match` patterns, `Map`/`Set` in the API surface, `Ordering` in the surface, and qualified builtin calls already ship in `0.17.2`.

---

## 10. Repo Structure

```
lingua-tungga/
├── Cargo.toml                  # workspace
├── crates/
│   ├── lt-syntax/              # lexer, parser, AST, diagnostics
│   ├── lt-hir/                 # import resolution, desugar, lowering
│   ├── lt-typeck/              # type checker
│   ├── lt-ir/                  # IR + S-expr dump
│   ├── lt-emit-ts/
│   ├── lt-emit-py/
│   ├── lt-emit-go/
│   ├── lt-pkg/                 # lockfile, fetch, checksum, cache, vendor
│   └── lt-cli/                 # binary `lt`
├── runtimes/
│   ├── ts/                     # embedded via include_str!
│   ├── py/
│   └── go/
├── tests/
│   ├── conformance/            # *.lt
│   └── golden/{ir,ts,py,go}/   # snapshots
├── examples/
└── docs/
```

Recommended Rust dependencies: `rowan` or a manual AST + `logos` (lexer), `ariadne`/`miette` (diagnostics), `insta` (snapshots), `clap` (CLI), `reqwest` + `sha2` (fetch/checksum), `gix` or shell-out to `git`.

---

## 11. Micro-Decisions — Locked

Decided before M1; full details in [`docs/spec.md`](docs/spec.md) and [`docs/grammar.ebnf`](docs/grammar.ebnf).

| # | Decision |
|---|---|
| 1 | `match` exists, must be exhaustive. Patterns: `_`, literals, `None`, `Variant`, `Variant(p, …)`, struct `Point { x, y }` (may be nested), or-pattern `A | B`, and guard `pat if cond`. |
| 2 | Lambda `fn(x) => expr`; block form `fn(x) => { … }`. Not `\|x\| …`. |
| 3 | JSX: tag name = struct; attributes = named args; children are valid only if the struct has a `children` field; self-closing = no children; attributes named after keywords are forbidden; lowercase tag = error. |
| 4 | `?` only crosses the same type: `Option` in an `Option` function, `Result` in a `Result` function. No mixing. |
| 5 | Escapes: `\n \t \r \\ \" \` \$ \u{…}`. Anything else = compile error. |
| 6 | Formatter: 2 spaces, 100 columns, trailing comma multiline, one blank line between package items, no `;`, idempotent. |
| 7 | Tests: `test "title" { … }` inside a package; title unique per package; not emitted by `lt build`. |
| 8 | Output: one package = one host module; module name from the package name; source directory structure preserved. |
| 9 | `export` applies to `struct`, `enum`, functions, and bindings; private by default. |
| 10 | Types/functions from a package that is not imported = compile error. No re-exports; aliases (`as`) are allowed on imports. |
| 11 | `class`, `pub`, `static`, `self` stay reserved: using them produces an error naming the replacement. |

---

## 12. Risks

| Risk | Impact | Mitigation |
|---|---|---|
| Scope creep into a "real language" | The project never finishes | Permanent list in §2.1 + no-merge rule |
| `bigint` in TS makes output odd | Lower adoption | Document it; provide a JSON helper in the runtime |
| i64 masking in Python is slow | Poor performance | Limit it to arithmetic operations; early benchmark |
| Go import cycle vs natural domain model | Design gets forced | Early detection in the typechecker; messages suggesting file merging |
| Package per file vs Go package directory | One LT file with 3 packages → 3 output directories; users can get confused | Document it; `lt build` prints the package → module map |
| Inline runtime = 3 copies of code that must stay in sync | Silent bugs | Runtime conformance tests, golden per target |
| Solo + 3 targets | Burnout | Small milestones, release after M4 |
| URL imports = supply chain | Execution of foreign code | Lock + checksum + security-boundary documentation |
| Stagnation after M6 | The project dies | Define "v1 done" = M6, the rest is bonus |

---

## 13. What to Prepare (Pre-Code Checklist)

**Knowledge**
- Rust: cargo workspace, parser/visitor, error handling with spans (`ariadne`), `insta`.
- Compiler basics: lexer, recursive-descent/Pratt, symbol resolution, nominal type checking.
- Go 1.18+ generics, `gofmt`/`go vet`, table-driven tests.
- TypeScript `--strict`, `bigint`, vitest.
- Python typing (`Protocol`, `TypeVar`, `dataclass(frozen=True)`, `mypy --strict`), pytest.
- Git plumbing for resolving tags → commit SHA.

**Local tooling**
- Rust stable + clippy, Node 20 + pnpm, Python 3.11+ + uv, Go 1.22+, git, gh.

**Repo assets**
- Public repo since M1, MIT `LICENSE`, `README.md` (positioning §1), an empty `docs/spec.md` filled in gradually per milestone.
- `tests/conformance/` created since M1 even though it only runs at M4.

**First work order (M1, weeks 1–2)**
1. `cargo new` workspace + `lt-syntax` crate.
2. Write the grammar in `docs/grammar.ebnf` before writing the parser.
3. Tokenizer + its tests.
4. Then the parser.

---

## 14. Concrete Next Steps

1. Lock the 10 micro-decisions in §11 (one session).
2. Write `docs/spec.md` from §2 + §11.
3. Start M1: EBNF grammar → tokenizer → parser → diagnostics → formatter.
