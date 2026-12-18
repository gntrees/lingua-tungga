# LT Jai-style declaration syntax — locked design & implementation plan

> Status: **planned / in progress** (pre-1.0 clean break).
> This plan records the decisions agreed in the design grilling. It supersedes the
> declaration, binding, import-alias, test, keyword, and naming sections of
> [`docs/spec.md`](../docs/spec.md) and [`docs/grammar.ebnf`](../docs/grammar.ebnf)
> once implemented.

## 1. Scope and non-goals

The change gives Lingua Tungga Jai-style **syntax shape** without adopting Jai's
semantics:

- `::` is an immutable definition/binding. It may contain runtime expressions
  (`p :: Price(...)` is valid). There is **no comptime evaluator**; `::` is not
  a compile-time-only constant.
- `:=` declares a mutable local variable.
- `=` is assignment only.
- `let` disappears; local bindings use `::` / `:=`.
- Named functions and lambda/procedure literals share one procedure syntax;
  the `fn` keyword disappears.
- Packages stay packages with imports, `export`, and `api` — the package/emitter
  model does not change.
- Generic parameters keep the existing `<T>` syntax and attach to the name
  (`Box<T> :: struct`, `map<T, U> :: (...)`), not Jai `$T`.
- `Title_Snake` type names (`User_Profile`) are deferred; types remain strict
  `PascalCase` for now.
- Tests keep their existing execution model: only root-project tests are emitted;
  `lt build` emits no tests.
- `import` stays package-addressed v4; `#load`/`#import`/comptime directives are
  not introduced.

## 2. Locked syntax

### 2.1 Top level

A file contains only package declarations. Multiple packages per file remain legal.
No bare declarations and no top-level imports.

```lt
money :: package {
  ...
}

user :: package {
  ...
}
```

- Package name: `lowercase_snake` (`[a-z][a-z0-9_]*`).
- Package declarations take no `export`, no `api`, and no `:=` (compile error).
- Package order is preserved by the formatter.

### 2.2 Package items

Every value-bearing package item is name-first with `::`:

```lt
export Price :: struct { ... }
export Role :: enum { Admin  Member(Int)  Guest }
export api Store :: handle
export api format_price :: (p: Price) -> Str { ... }
export MAX_AMOUNT :: 1_000_000
lookup: Map<Str, Int> :: map.empty()
formats_with_currency :: test { ... }
```

- `export` / `api` remain prefix modifiers in canonical order `export api`.
- `struct`, `enum`, `handle` stay keywords on the right of `::`.
- Typed package binding: `name: Type :: expr`.
- Named function: `name [<Generics>] :: (params) -> Ret { body }`; `-> Ret` is
  optional for `Unit`/no result.
- `api` applies to `struct`, `enum`, `handle`, `fn`; not `let`/bindings, imports,
  or tests.
- `handle` is contextual after `::`: `export api Store :: handle`.

### 2.3 Local bindings and mutation

| Form | Meaning |
|---|---|
| `x :: expr` | immutable binding, inferred |
| `x: Type :: expr` | immutable binding, typed |
| `x := expr` | mutable local variable, inferred |
| `x: Type := expr` | mutable local variable, typed |
| `x = expr` | assignment (only to mutable variables) |

Destructuring follows the same operators and alias direction `local :: source`:

```lt
Point { horizontal :: x, y } :: p        // immutable bindings
Point { horizontal :: x, y } := p        // mutable bindings (x, y mutable)
```

- `::` bindings cannot be assigned.
- `:=` is legal only for local declarations (including destructuring) and is
  rejected at package scope, on package items, on imports, and on package
  declarations.
- `=` remains assignment only.
- Unchanged: `for x in`, `while`, `if`, `match`, `return`, receiver sugar.

### 2.4 Procedures, lambdas, function types

No `fn` keyword anywhere:

```lt
format_price :: (p: Price) -> Str { ... }   // named declaration
(u) => check(u)                             // expression-bodied procedure value
(u) => { ... }                              // block-bodied procedure value
(Int) -> Str                                // function type
```

- Named/typed procedures use `->` followed by a block.
- Anonymous procedure expressions use `=>` followed by an expression or block.
- Generics stay on the name for declarations: `map<T, U> :: (xs: List<T>, f: (T) -> U) -> List<U> { ... }`.
- `=>` also remains the match-arm arrow; parser disambiguates by position.

### 2.5 Tests

```lt
formats_with_currency :: test {
  p :: Price(amount: 1250, currency: "IDR")
  expect.eq(format_price(p), "12.50 IDR")
}
```

- Test has a single identifier name; no string title.
- Name is `snake_case` and shares the package namespace / uniqueness rules with
  all package items (including casefold + underscore-insensitive collision check).
- `export` and `api` are rejected on tests; tests stay package-private.
- Target test function names derive from the identifier.
- TS `it(...)` display label humanises underscores to spaces
  (`formats with currency`); identifiers/functions keep the source identifier.
- CLI target-specific test slug collision validation can be removed because test
  names are already unique package identifiers.

### 2.6 Imports (name-first, inside package only)

Imports are declarations in the package block, before the first non-import item.
Grammar:

```text
import_decl  = binding [ "{" import_item,* "}" ] "::" "import" [ source ] [ "from" STRING ]
import_item  = Identifier [ "::" Identifier ]        // local :: source
```

- LHS `binding` is the local qualifier/binding name (`snake_case` /
  `lowercase_snake`).
- `source` is the source package name. If omitted, source defaults to `binding`.
- If LHS differs from source, source is written on the right:
  `cash { P :: Price } :: import money from "wallet"`.
- Dependency key uses `from "key"` after the optional source.
- `export` re-export keeps prefix: `export money { P :: Price } :: import from "wallet"`.
- Import item aliases use `local :: source`: `fmt :: format`, `P :: Price`.
- Import binding/alias casing follows the bound declaration kind: types aliases
  `PascalCase`, value/function aliases `snake_case`; source names are only checked
  for existence in the target package.
- `import (...)` groups are removed. One import = one declaration.
- `import` is rejected at file level; only inside a package and only before the
  first non-import item.
- `:=` on imports is a compile error.
- The formatter gathers imports at the top of the package, one per line, sorted as
  today, preserving blank-line subgroups. Item lists preserve source order.

Examples:

```lt
user :: import
user { User, fmt :: format } :: import
cash { P :: Price } :: import money from "wallet"
export money { P :: Price } :: import from "wallet"
```

Mapping to existing `ImportDecl` fields:

| New syntax | `package` | `alias` | Items | `from` | `is_export` |
|---|---|---|---|---|---|
| `user :: import` | `user` | `None` | `[]` | `None` | false |
| `user { User, fmt :: format } :: import` | `user` | `None` | `User`, `format as fmt` | `None` | false |
| `cash { P :: Price } :: import money from "wallet"` | `money` | `Some("cash")` | `Price as P` | `Some("wallet")` | false |
| `export money { P :: Price } :: import from "wallet"` | `money` | `None` | `Price as P` | `Some("wallet")` | true |

## 3. Capitalization, collision, keywords

### 3.1 Naming rules (enforced)

| Entity | Style |
|---|---|
| `struct`, `enum`, `handle`, enum variants | `PascalCase` |
| functions, fields, parameters, local variables, destructuring aliases | `snake_case` |
| package-level bindings | `UPPER_SNAKE_CASE` |
| import qualifier/package binding | `lowercase_snake` / `snake_case` |
| import item alias | by bound kind: type `PascalCase`, value/fn `snake_case` |
| type parameters | `PascalCase` |
| package names, file names | `lowercase_snake` |

- `Title_Snake` is not required or specially documented now (checker remains
  conservative).
- Collision normalization expands from case-insensitive to **casefold + remove
  underscores** for package-scope names. Two package items whose normalized forms
  match collide: `MAX_AMOUNT`, `MaxAmount`, `Max_Amount` cannot coexist.
- The same collision rule covers package items, package bindings, imports, and
  test names (test names share the package namespace).
- No new naming rule for primitive/builtin types.

### 3.2 Target mapping for renamed/uppercase names

For source `UPPER_SNAKE` package bindings:

| Target | Emitted name |
|---|---|
| TypeScript | `MAX_AMOUNT` (keep uppercase; export/private prefixes still apply) |
| Python | `MAX_AMOUNT` (preserve uppercase; do not `snake()` to `max_amount`) |
| Go | exported `MaxAmount`, private `maxAmount` (never `MAXAMOUNT`) |
| C | `MAX_AMOUNT` / prefixed `Lt_money_MAX_AMOUNT` as applicable |
| Rust | `MAX_AMOUNT` |

### 3.3 Keywords

Free all dead keywords as ordinary identifiers: `let`, `fn`, `mut`, `as`,
`class`, `pub`, `static`, `self`.

Active keyword set after cleanup:

`package`, `import`, `from`, `export`, `api`, `struct`, `enum`, `test`,
`break`, `continue`, `return`, `if`, `else`, `for`, `in`, `while`, `match`,
`true`, `false`, `None`, `_`.

- `from` and `in` remain soft-name capable in name positions as today.
- `test` and `handle` are contextual after `::`.
- No parser special-casing/diagnostic for old syntax; migration script and
  CHANGELOG carry the migration guidance.
- Audit/add emitter escaping tests for freed keywords as source names
  (`let`, `fn`, `mut`, `as`, `class`, `pub`, `static`, `self`), especially Python
  `self` and host keywords in Rust/TS/Go/C.

## 4. Implementation slices

Internal AST shape stays as close as possible to today so `lt-hir`, `lt-ir`, and
the emitters survive the syntax cut with minimal changes.

### Slice A — syntax core (`lt-syntax`, plus compile fixes)

1. **Lexer/token**
   - Add `::` (`ColonColon`) and `:=` (`ColonEq`) tokens.
   - Remove keyword tokens/entries for `let`, `fn`, `mut`, `as`, `class`, `pub`,
     `static`, `self` (freed identifiers). Keep active keywords listed in §3.3.
   - `_` stays reserved as today. Ensure `:`/`::`/`:=` longest-match lexing.
2. **AST**
   - Keep `Stmt::Let { mutable, name, ty, value, span }`; map `::` to
     `mutable: false`, `:=` to `mutable: true`.
   - Add `mutable: bool` to `Stmt::LetDestructure`; parser maps `::`/`:=`;
     HIR check/lower treat destructured bindings as mutable when `:=` (the temp
     binding remains immutable).
   - Keep `BindingDecl`, `StructDecl`, `EnumDecl`, `FnDecl`, `TestDecl` field names;
     `TestDecl` uses `name` (identifier) instead of `title` (string), or keep field
     and store identifier—update all users consistently.
   - Keep `ImportDecl` / `ImportItem` mapping per §2.6.
3. **Parser**
   - `parse_file`: only package declarations at top level; reject top-level items
     and imports.
   - `parse_package`: `name :: package { ... }`; reject `export`/`api`/`:=`.
   - `parse_package_item`: parse optional `export` / `api`, then name, optional
     `<Generics>`, `::`, then dispatch on RHS: `struct` / `enum` / `handle` /
     `import` / `test` / `(` procedure params / expression binding. Handle typed
     binding `name: Type :: expr`.
   - Procedures: parse `(params) -> Ret { block }` as named fn; parse `(params) => expr|block`
     as expression procedure; parse function type `(Types...) -> Ret` (no `fn`).
   - Locals: parse `name :: expr`, `name: Type :: expr`, `name := expr`,
     `name: Type := expr`, and destructuring `TypePath { field | alias :: field, ... } :: expr` / `:= expr`;
     distinguish from assignment `name = expr` via lookahead.
   - Tests: `name :: test { block }`; reject `export`/`api`.
   - Imports: name-first grammar from §2.6; imports only before items; reject
     groups and top-level imports; `:=` rejected.
   - `::` expression binding vs function declaration: lookahead on `(` contents
     (parameter colons/arrows) and following `->`/`{`.
4. **Formatter**
   - Canonical output for new package/item/local/test/import forms.
   - Alias direction `local :: source`; `::`/`:=` spacing.
   - Imports sorted at top of package, blank-line subgroups preserved, item lists
     in source order; groups removed.
   - Keep idempotence and comments/blank-line behavior; update formatter tests.
5. **HIR / IR / CLI adjustments**
   - Naming checks: package items snake/Pascal/UPPER rules, import binding/alias
     validation, test name rules, collision casefold+underscore normalization.
   - Mutability check for `:=` destructuring (AST `mutable` flag through check/lower).
   - Remove CLI target-specific test title slug validation now redundant.
   - Update LSP completions/snippets/quick-fixes and formatter call sites for new
     syntax; reject old syntax cleanly where touched.
   - `lt migrate` import migration keeps working with new import AST; update tests.
6. **Core tests**
   - Rewrite/expand `lt-syntax` lexer/parser/format tests for all new forms,
     lookahead cases, error cases (`:=` at package scope, export test, old syntax),
     alias direction, destructuring mutability, imports.
   - Update all inline `.lt` strings in crate tests/fixtures as needed.

### Slice B — corpus migration and codemod

1. Add one-off migration script (e.g. `scripts/migrate_syntax.py`) that rewrites:
   - package blocks `package name {` → `name :: package {`
   - `export struct Name` / `struct Name` → `export Name :: struct` / `Name :: struct`
   - `export enum` / `enum`, `api handle Name` → `Name :: handle` (with `export api`)
   - `fn name(...) -> T {}` → `name :: (...) -> T {}`
   - `let x: T = e` → `x: T :: e`; `let mut x = e` → `x := e`;
     typed mutable `let mut x: T = e` → `x: T := e`
   - destructuring `let Point { x as h, y } = p` → `Point { h :: x, y } :: p`
   - tests `test "title" {` → `title_identifier :: test {` (slugify title,
     dedupe collisions)
   - imports `import user { User, format as fmt } from "key"` →
     `user { User, fmt :: format } :: import from "key"` (and alias forms)
   - lambdas `fn(x) => e` → `(x) => e`; fn types `fn(A) -> B` → `(A) -> B`
   - remove `let`/`fn`/`mut`/`as` usages accordingly; preserve comments.
2. Rewrite all `.lt` files in repo: `examples/`, `tests/conformance/`,
   `playground/`, `bench/`, docs snippets, inline test fixtures where mechanical.
3. Ensure `./scripts/check.sh` and conformance sources pass with new parser.
4. Migration script need not be shipped in the `lt` binary; keep it in `scripts/`
   and document in CHANGELOG.

### Slice C — naming/emitter follow-up (PR 2)

1. Enforce §3.1 naming + collision rules in `lt-hir`.
2. Update emitter name mapping in `lt-emit-ts`, `lt-emit-py`, `lt-emit-go`,
   `lt-emit-c`, `lt-emit-rs` for `UPPER_SNAKE` package bindings and freed-keyword
   identifier escaping.
3. Update expected emitted output/usage/conformance tests across all targets.
4. Add conformance coverage with identifiers named after freed keywords and
   `MAX_AMOUNT`-style bindings.

### Slice D — docs, editors, site

1. Update `docs/spec.md`, `docs/grammar.ebnf`, `docs/grammar.md`, `docs/guide/*`,
   `README.md`, `CHANGELOG.md` for new syntax/naming/keywords.
2. Update Tree-sitter grammar + queries in `editors/tree-sitter-lingua-tungga`,
   then editor configs/snippets that mention old syntax.
3. Regenerate/refresh playground cases and site docs if needed; ensure
   `scripts/docs-check.py` and playground build pass.

## 5. Verification / done predicate

- `cargo fmt --check` / `cargo clippy` clean; `./scripts/check.sh` green.
- `./scripts/check.sh --full` green where runnable (five-target conformance,
  C/Rust consumers, playground, docs).
- All `.lt` corpus and docs use new syntax; no old `let`/`fn` syntax remains in
  canonical fixtures.
- New syntax tests cover every form in §2 and rejection cases; formatter is
  idempotent.
- Naming/collision/emitter tests cover `UPPER_SNAKE` bindings, freed-keyword
  identifiers, and test names.
- No changes to package/emitter module model beyond naming; no comptime.

## 6. Estimates

- Core syntax parser/formatter: ~550–850 changed lines; 5–8 dev-days including
  fixtures/docs/editors (most work is mechanical corpus/editor updates).
- Naming + emitter follow-up: ~150–350 changed lines; +1–2 dev-days.
