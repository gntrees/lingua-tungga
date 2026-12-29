# Stdlib import models — prior art

Status: research note for [the stdlib-import design question](../docs/design/stdlib-packages.md).
Not a decision record.

## Jai

Jai separates an implicitly loaded minimal module from explicitly imported standard modules:

- `Preload` is loaded implicitly when the compiler starts and needs no import. It holds the
  minimal definitions the compiler needs (OS enum, `Type_Info`, allocator/logger/context,
  `Array_View`, `Resizable_Array`) and low-level `#intrinsic` procedures such as `memcpy`,
  `memcmp`, `memset`.
  Source: <https://github.com/Ivo-Balbaert/The_Way_to_Jai/blob/main/book/04C_The_Preload_module.md>
- Ordinary standard-library code lives in modules under `jai/modules` and is imported with
  `#import "Basic";`, `#import "Math";`, `#import "Sort";`, `#import "String";`,
  `#import "Hash_Table";`, etc. The `Basic` module is required for `print`. Imported
  modules are compiled from source in full on every build.
  Source: <https://github.com/Ivo-Balbaert/The_Way_to_Jai/blob/main/book/08A_Modules_-_Structuring_the_code_of_a_project.md>,
  <https://github.com/Ivo-Balbaert/The_Way_to_Jai/blob/main/book/34A_Other_useful_modules.md>
- Plain `#import "Math"` makes names searchable unqualified. Named import
  `Math :: #import "Math";` turns the module into a qualifier (`Math.sqrt(...)`), and
  `using Math;` brings its names into the current scope unqualified.
  Source: <https://github.com/Ivo-Balbaert/The_Way_to_Jai/blob/main/book/08A_Modules_-_Structuring_the_code_of_a_project.md>
- `#load "file.jai"` is separate from `#import`: it is comparable to C `#include` and gives
  the loaded file access to the current global scope, while imported modules do not get
  that access.
  Source: same chapter.

Takeaway: Jai is explicit-import for its standard modules, with only a minimal compiler
preload implicit. Its import granularity is module/package level, not C header level, and
imports can be namespaced or flattened explicitly with `using`.

## Other languages

| Language | Implicit core | Standard library import | Notes |
|---|---|---|---|
| C | Language keywords/types (`int`, `char`, …) | `#include <stdio.h>` per header | Preprocessor textual include; per-declaration header granularity; needed for declarations/ABI. |
| C++ | Language keywords/types | `#include <vector>`, `std::vector` | Explicit headers; namespace `std`; stdlib linked by default. |
| Rust | Prelude auto-imports `Option`, `Result`, `Vec`, `String`, `Box`, common traits | `use std::collections::HashMap;` for the rest | Std linked automatically; items mostly need `use`; prelude is deliberately small. |
| Go | Universe block: `int`, `string`, `bool`, `true`, `nil`, `append`, `len`, `make`, … | `import "fmt"` per package | Package-qualified (`fmt.Println`); explicit import; no prelude of stdlib packages. |
| Zig | Builtin types/syntax | `const std = @import("std");` | One explicit namespace import for the std library; then `std.mem`, `std.ArrayList`, etc. |
| Odin | Builtin types/procedures/core runtime | `import "core:fmt"` | Explicit imports per package; packages can be aliased. |
| Python | Builtins (`len`, `print`, `int`, `list`, `dict`, …) | `import math`, `from math import sqrt` | Builtins implicit; stdlib modules explicit and namespaced or imported by name. |
| JavaScript/TypeScript (ECMAScript) | `Object`, `Array`, `Map`, `Set`, `Math`, `JSON`, `Promise`, `Error`, … | No import for ECMAScript builtins | Builtins are globals; host/Node APIs (`node:fs`, `node:path`, DOM) are explicit imports/globals depending on host. |
| Java | `java.lang.*` auto-imported | `import java.util.List;` | Explicit package imports for the rest. |
| C# | Depends on project/implicit usings | `using System.Collections.Generic;` | Modern SDK projects enable implicit global usings by default; otherwise explicit. |
| Swift / Kotlin / Dart | Standard library available without import | Import platform/additional modules (`import Foundation`, `dart:io`, …) | Swift/Kotlin stdlib is in scope; Dart auto-imports `dart:core` only. |

References:

- Rust prelude: <https://doc.rust-lang.org/std/prelude/index.html>
- Go import declarations and universe block: <https://go.dev/ref/spec#Import_declarations>,
  <https://go.dev/ref/spec#Predeclared_identifiers>
- Zig `@import`: <https://ziglang.org/documentation/master/#Import>
- Python modules: <https://docs.python.org/3/tutorial/modules.html>
- JavaScript global objects: <https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects>
- C `#include`: <https://en.cppreference.com/w/c/preprocessor/include>
- C++ standard headers: <https://en.cppreference.com/w/cpp/header>
- Java packages/imports: <https://docs.oracle.com/javase/tutorial/java/package/usepkgs.html>
- C# implicit usings: <https://learn.microsoft.com/en-us/dotnet/core/project-sdk/overview#implicit-using-directives>
- Dart libraries: <https://dart.dev/language/libraries>

## Relevance to LT

- LT's standard library is cross-target semantic logic (collections, text, bytes, decimal,
  JSON, display, ordering), not platform ABI headers. It does not need C's header-level
  includes; package-level import is sufficient.
- JS-style ambient globals avoid import ceremony but keep a large reserved namespace and
  hardcoded magic names (`list`, `map`, `utf8`, `json`, …) in the checker forever.
- Jai/Rust/Go/Zig point to a middle ground: keep a small implicit core (types, literals,
  operators, control flow, minimal intrinsics) and import stdlib packages explicitly at
  package granularity, with aliasing (`as`), multi-import, and optionally a wildcard import
  for convenience.
