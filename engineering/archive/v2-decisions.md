# LT v2 — Decision Ledger: `class` → `package`

> **Historical.** This ledger records the v2 decisions as they were made. The syntax snippets in it
> (e.g. `import … from "…"`) are deliberately left as they were and are **not** the current
> specification; see [`docs/spec.md`](../docs/spec.md). The v2 import decision is superseded by
> [`import-v3.md`](../docs/import-v3.md).

Status: **historical**, merged into `main` as v2 and later superseded by the Jai-style
syntax cut, import v5, explicit stdlib packages, and the v5 type redesign; see
[`docs/spec.md`](../docs/spec.md).
This document was the source of truth during the exploration; `PLAN.md`, `docs/spec.md`, and
`docs/grammar.ebnf` have not yet been adjusted (see §12).

The change in one sentence: `class` is removed; the single container becomes `package`, and the
contents of a package are `struct`, `enum`, `fn`, and immutable bindings; methods become explicit
receiver functions.

---

## 1. Positioning & boundaries

| # | Decision | Reason |
|---|---|---|
| 1.1 | Stay a 3-target transpiler (TS/Py/Go) with behavioral parity as a hard invariant. | The entire value of the repo (3 emitters, cross-target conformance, the rule "unmappable = compile error") rests on this premise. |
| 1.2 | Official differentiation: 3-target parity + readable output & passes host checkers + templating as core syntax + nominal without typeclass/HKT. | These are the three axes that distinguish it from Elm/PureScript/Haskell *and* from protobuf. On the "purely functional language" axis LT does lose. |
| 1.3 | 20 targets are treated as a hypothesis, not scope. A "20-Target Feasibility Test" is added (5 questions per new feature). | Keeps the source narrow without promising emitter work that does not exist. |
| 1.4 | LT = **portable pure core**; host = effectful shell. Zero IO, zero async, forever. | Effects are the only thing that cannot be mapped uniformly to many hosts. Once LT has effects, it stops being portable and becomes Haxe. |
| 1.5 | Schema codegen (protobuf/SQL → LT `struct`) is **not** an LT feature now; recorded as a direction. | It changes LT from a language into a codegen platform; a positioning decision, not a detail. |

### 20-Target Feasibility Test (must be answered for every new feature)

1. What host runtime is needed, and how many lines per target?
2. How are its `Eq`/`Ord`/`Display` defined?
3. What is its behavior on a target without generics (C)?
4. Are its arithmetic/ordering/formatting fully defined (not inherited from the host)?
5. Is the mapping nominal 1:1?

---

## 2. Program structure

| # | Decision | Reason |
|---|---|---|
| 2.1 | `class` is removed. Single container: `package name { ... }`. | `class` carried 5 roles at once (record type, function container, static namespace, JSX tag, tagged-template tag); separating them gives each role its proper home. |
| 2.2 | `package` must wrap all declarations. No bare declarations at the file top level. No package nesting. | Avoids two visibility systems and invented package names for bare declarations. |
| 2.3 | One file contains 1..N `package` blocks. | Initial requirement; also separates "file" (editor unit) from "package" (semantic unit). |
| 2.4 | Packages are **nominal & file-scoped**: two files both declaring `package money` are two different packages → error because names must be unique. No cross-file merging. | Go-style merge-alias directly contradicts multi-package-per-file. |
| 2.5 | Package names are **unique per build**, pattern `[a-z][a-z0-9_]*`, no dots. | Makes the nominal identity `(package, name)` unambiguous. |
| 2.6 | One package = one host module: `out/ts/<dir>/money.ts`, `out/py/<dir>/money.py`, `out/go/<dir>/money/`. One `.lt` file with 3 packages → 3 output modules. | The only shape that can be mapped to Go (one package per directory). |
| 2.7 | Internally, **one `ModuleId` per package**, not per file. The loader mints a module per package; key = `(path, package)`. `ast_index` becomes the item range inside the package. | Keeps `TypeName { module, name }` (`types.rs:10-16`) and `TypeTable` (`types.rs:118-140`) valid without changes. |
| 2.8 | Output path = source file directory + package name. | Preserves the user's project structure; name uniqueness is already guaranteed by 2.5. |

---

## 3. Visibility & naming

| # | Decision | Reason |
|---|---|---|
| 3.1 | Visibility is **per-declaration** with the `export` keyword; private by default. Applies to `struct`, `enum`, `fn`, and package-level bindings. | Maps 1:1 to all three targets at once: TS `export`, Go capitalization, Python `_` prefix. Without this, the Go emitter would have to mangle the names of all snake_case functions and still need anti-collision rules. |
| 3.2 | The `pub` keyword is replaced by `export` across the entire surface: token/lexer, AST (`is_pub` → `is_export`), `IrClass.is_pub`/`IrMethod.is_pub`, formatter, and `PLAN.md` #16. | A single keyword; no `public` synonym. |
| 3.3 | Names within a package must be unique **regardless of letter case**. | Go maps `fn format` → `Format`, which would collide with `struct Format`. Without this rule the Go output may not compile. |
| 3.4 | Naming rules are **actually enforced** (not merely documented): types `PascalCase`; `fn`/field/binding/parameter/local `snake_case`; file names `snake_case.lt`. | `docs/spec.md:44-52` claims the compiler rejects violations, but there is not a single naming check in `crates/*/src/*.rs`. v2 depends on these rules (especially JSX), so they must be implemented. |
| 3.5 | No per-field and per-parameter visibility. | Fields have never been private since v1; adding it adds a concept without a need. |

---

## 4. Types & functions

| # | Decision | Reason |
|---|---|---|
| 4.1 | `struct` is a data type: a list of immutable fields, no methods in the body. Generics attach to the struct (`struct Box<T> { items: List<T> }`). | Nominal 1:1 to `struct`/`record`/dataclass in all targets. |
| 4.2 | Construction stays a **named-only** literal, all fields required, no constructor: `Point(x: 1, y: 2)`. | v1 behavior (`check.rs:1582-1648`) is preserved; avoids a constructor as an extra concept. |
| 4.3 | Methods become **explicit receiver functions**: `fn len(p: Point) -> Int`. Sugar `p.len()` ≡ `len(p)`. | Exactly "package contents = functions + types", without a fourth concept (`impl`), and maps 1:1 to Go methods. No implicit `self`, no dynamic dispatch. |
| 4.4 | Receiver sugar applies implicitly to **all** package-level fns whose first parameter is a struct/enum. Overloading is legal only when receiver types differ; overloading by name stays forbidden. | The search space is a singleton because of 4.5, so resolution is deterministic. |
| 4.5 | Receiver functions **must be in the same package** as their receiver type (coherence). | Go requires methods to be in the same package directory as the type. |
| 4.6 | `enum` is kept; variants are accessed as `Enum.Variant`. | The ADT mechanism already working on 3 targets. |
| 4.7 | `Eq`/`Ord`/`Display` are derived automatically for all structs/enums. `Eq` and `Ord` **cannot be overridden**; `Display` is overridden via `fn to_string(p: Point) -> Str` in the same package. | `Ord` is used by `Map`/`Set`/`sort` with three different implementation paths (`sort.Slice`, `__lt__`, comparator); allowing overrides would break parity. |
| 4.8 | `${expr}` interpolation **must** respect the `Display` override. | v1 bug: `docs/spec.md:266-268` promises the override wins, but `${}` always calls `lt.disp`/`lt.Disp` directly (`ts.rs:1054-1075`, `py.rs:1022-1043`, `go.rs:1140-1159`). Fixed in v2 with a single derivation path. |
| 4.9 | Built-in pseudo-classes become lowercase pseudo-packages: `math`, `map`, `set`, `json`, `expect` (e.g. `map.empty()`, `math.max(a, b)`, `expect.eq(a, b)`). | Consistent with 2.5 and 3.4; `Math`/`Map`/`Set`/`Json`/`Expect` as PascalCase identifiers are classes, not packages. **Open item**: can be reversed if the old names are kept. |

---

## 5. Imports & paths

| # | Decision | Reason |
|---|---|---|
| 5.1 | **Only packages** can be imported, not files or loose symbols. Main form: `import money { Price, format } from "./wallet/money.lt"`. | The rule "imports can only be packages"; destructuring is just sugar. |
| 5.2 | The path stays **required**. The checker verifies the file at the path actually contains `package money`. | Keeps resolution deterministic and compatible with URL imports/lockfile. |
| 5.3 | Qualifier form: `import money from "./wallet/money.lt"` → `money.Price`, `money.format(...)`. | An alternative to destructuring; useful for large packages. |
| 5.4 | Aliases are allowed: `import money as cash from "…"` and `Price as P` inside destructuring. | With globally unique package names, aliases are the only cure for import name collisions. Revokes the v1 "no aliases" rule (`PLAN.md` §7.4). |
| 5.5 | Shadowing = **error**, not "the local wins" as in v1 (`check.rs:717-779`). | Consistent with the strict principle (#3). |
| 5.6 | Paths have at most 3 segments: `package.{Type\|fn\|binding}` (2), `package.Type.Variant` (3). No 4 segments; `package.Type.field` is impossible because there are no static fields. | Closes the ambiguity without opening a general path system. |
| 5.7 | First-segment resolution order: local binding → destructuring result name → package qualifier. Ambiguous = error. | Makes `p.len()` vs `pkg.len()` explicit. |
| 5.8 | Path prefixes in patterns must not be silently ignored. | v1 bug: `bind_pattern` uses `path.last()` (`check.rs:1316-1317`), so `pkg.Type.Variant` in a pattern wrongly "succeeds". |

---

## 6. Statements & expressions (v1 kept)

| # | Decision | Reason |
|---|---|---|
| 6.1 | `let mut`, assignment, `while`, `for`, `break`, `continue` are **kept as is**. | Removing mutability demands changes in 5 layers, `range` in 3 runtimes, recursion-depth guards in every emitted function, a corpus rewrite, losing `break`, and slowing Python output — without serving the goal of removing `class`. |
| 6.2 | Value blocks only in `fn`/`if`/`match` bodies; standalone blocks stay statement-only. | Status quo; `let x = { … }` stays illegal. |
| 6.3 | `return` is kept for guard clauses, and so that `?` stays meaningful. | Removing it forces one giant nested expression. |
| 6.4 | `range` is not a language need; only a cosmetic proposal. | Without removing loops, there is no numeric iteration problem to solve. |

---

## 7. Tests

| # | Decision | Reason |
|---|---|---|
| 7.1 | `test "title" { ... }` as an item **inside a package**, without parameters. Not emitted into production output. | `test fn` without parameters is just a wrapper and the free function name becomes a collision source; the title maps directly to `test(...)`, `def test_…()`, `func Test…`. |
| 7.2 | Test titles are unique per package; the emitter must detect mangling collisions. | v1 drops the class name in Py (`py.rs:126`) and Go (`go.rs:181`), and has no duplicate check — test name collisions may happen today. |
| 7.3 | `Expect` → `expect.eq`, `expect.not_equal`, `expect.true`, `expect.false`. | The four names actually implemented (`check.rs:2125-2157`); the pseudo-class becomes a pseudo-package (4.9). |
| 7.4 | `test class` and `TestClassDecl`/`TestFn` are removed. | There are no classes. |

---

## 8. Templates & JSX

| # | Decision | Reason |
|---|---|---|
| 8.1 | Tagged templates are kept: the tag is a **package-level function**, signature `(List<Str>, List<T>) -> R`, each `${expr}` must be exactly `T`, invariant `parts.len() == values.len() + 1`. | An existing mechanism already in use (e.g. the `SqlArg` enum) needs no change apart from the tag owner. |
| 8.2 | **JSX = typed struct literal (option A).** Tag name = the name of a `struct` visible in scope (local, destructuring result, or package qualifier). | Preserves full type-safety: tags and attributes are checked by the compiler. The "tag = function" option is rejected because it collides with Go's export model; the "single untyped `Element` type" option is rejected because it discards nominal values in the most common position. |
| 8.3 | Attributes = named arguments; values are string literals or `{expr}`; all fields must be filled. Language keywords as attribute names are forbidden. | Consistent with 4.2. |
| 8.4 | Children are collected into the `children` argument **only if** the struct has a `children` field; if there is no such field but there are children = compile error. | v1 rule (`spec.md:302-317`) preserved. |
| 8.5 | Plain text = one `Str` child; valid only if `children` is typed `List<Str>` (or `List<T>` with `T = Str`). `<X />` = no children. Opening/closing tags must match. | v1 rule preserved. |
| 8.6 | Lowercase tag = compile error. | Type names must be `PascalCase` (3.4) and Go only exports capitalized identifiers. `<data>` cannot refer to a type. |

---

## 9. Rejected decisions (and why)

Recorded so they are not proposed again without new context.

| Rejected | Reason |
|---|---|
| Remove `mut`/`while`/`for`/`break` (initial Q4/Q8) | Cost across 5 layers + demands recursion guards + removes early-exit patterns + slows Python output; does not serve the goal of removing `class`. |
| Ban non-structural recursion (Q12) | Needs call graph + SCC + variable provenance + subterm relations that do not exist; still incomplete for recursion via lambda; a syntactic version rejects valid `gcd` and binary search. |
| Runtime depth guard (Q12 alternative) | Not needed while `while` is kept. |
| `for` as `fold` sugar (Q13) | Not needed. |
| "All package contents public" with no keyword (initial Q21) | The Go emitter would have to mangle all names and still need anti-collision rules; loses the only way to hide helpers. Replaced by `export` (3.1). |
| `pub` as the keyword name | Replaced by `export` (3.2) — a taste choice, not technical. |
| JSX tag = function (option B) | `export fn card` → `Card` in Go collides with `struct Card`; needs name mangling on every public function. |
| Single untyped `Element` type for lowercase tags (option C) | Discards type-safety of tags and attributes; collides with nominal differentiation (1.2). |
| Rust-style `impl` blocks | A fourth concept; receiver-in-signature is enough and maps 1:1 to Go. |

---

## 10. Impact on the repo

### Language surface
- `lt-syntax`: tokens `package`, `export`, `test`, `struct`; remove `class`, `pub`, `test class`. New AST: `Package`, `StructDecl`, `FnDecl`, `Binding`, `TestDecl`. New formatter.
- `lt-hir`: package as `ModuleId` (2.7); qualification path resolution (5.6/5.7); cross-package `export` visibility (3.1); naming enforcement (3.4); `Display` derivation that respects interpolation overrides (4.8).
- `lt-ir`: `IrPackage`, `IrStruct`, `IrFn` (free + receiver), remove `IrClass`.
- `lt-emit-{ts,py,go}`: module per package; receiver functions → Go method / TS class method / Py dataclass method; `export` → `export` / capitalization / `_`; per-struct derivation of `Eq`/`Ord`/`Display`.
- `lt-cli`: output naming from the package, not `module.path` (`main.rs:245-277`).

### Corpus that must be rewritten
- `tests/conformance/*.lt` (13 files), including `loops.lt` (still valid, just `class` → `package`).
- `playground/cases/**` (43 cases) and `playground/diagnostics/**` (9 cases; `immutable_assign.toml` still applies).
- `examples/library/*.lt`, `examples/user.lt`, `examples/validator.lt`.
- Golden snapshots in all three `crates/lt-emit-*/tests/golden/`.

### Documents that must be rewritten
- `PLAN.md` §2.1 (#9, #15–#17), §2.3, §2.5, §7, §11.
- `docs/spec.md` §4–§13.
- `docs/grammar.ebnf` (all of the program/items/imports parts).
- `docs/backends/*.md`, `README.md`.

---

## 11. Open items

1. ~~**Pseudo-package names**~~ — **decided**: lowercase (`math`, `map`, `set`, `json`, `expect`, `str`, `list`, `option`, `result`).
2. ~~**`Ordering`**~~ — **decided (tentative)**: rejected as a type until there are constants in the three runtimes. The runtime still uses it internally. A test locks this behavior.
3. ~~**`lt fmt` multi-package**~~ — **decided**: one blank line between `package` blocks, order preserved as in the source; there is a formatter test.
4. ~~**Duplicate package / bad import diagnostics**~~ — **decided**: a duplicate package name is reported at the declaration (with the other file's path), a missing import is reported as `` package `p` has no `X` ``, a non-`export`ed import is reported as `` `X` is private to package `p`; add `export` ``.

---

## 12b. Implementation status

| Layer | Status |
|---|---|
| `lt-syntax` (lexer, AST, parser, formatter) | ✅ 75 tests |
| `lt-hir` (package = module, v2 checker) | ✅ 36 tests |
| `lt-ir` (struct/fn/binding/test) | ✅ |
| `lt-emit-ts` / `lt-emit-py` / `lt-emit-go` | ✅ (emit + golden) |
| `lt-cli` (naming per package) | ✅ 19 tests |
| Corpus: conformance, examples, playground, golden | ✅ migrated |
| Receiver sugar privacy | ✅ `p.f()` across packages rejects non-`export` functions (checker + lowering) |
| Runtime verification | Go `go test` 13/13 packages; Python `pytest` 45 tests; TypeScript `vitest` 45 tests + clean `tsc --noEmit`; playground 43 cases + 9 diagnostics. |

## 12. Work order

1. Docs: `PLAN.md`, `docs/spec.md`, `docs/grammar.ebnf` adjusted to this ledger.
2. `lt-syntax`: lexer + AST + parser + formatter, with its own parser tests.
3. `lt-hir`: package as module, path resolution, visibility, naming.
4. `lt-ir` + TypeScript emitter first (the target that gives feedback fastest), then Python, then Go.
5. Corpus: conformance + playground + golden, updated alongside each emitter.
6. `scripts/check.sh --full` green before the branch is considered done.
