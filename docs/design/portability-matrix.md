# Portability matrix: LT backends beyond the current five

Status: research note, updated 2027-01-01 from the 2026-12-30 note. The five
shipped targets are TypeScript, Python, Go, C, and Rust
([backends](../backends/index.md)). This note scores the remaining 15 plus
those five against current v6 language and contract semantics (v6 Exposure/Use
syntax and RHS contract modifiers; see [spec.md](../spec.md)). The 0.20.0
Project profiles, pure-LT config overlays, and lock v3 baseline does not change
the target semantics scored here. Companion to the
`api` contract in [api-surface.md](api-surface.md), the target-native `api`
mapping in [native-types.md](native-types.md), the low-level types in
[low-level-types.md](low-level-types.md), and the type semantics in
[types.md](../guide/types.md).

**Target expansion is deferred.** No new target is planned, selected, or
scheduled. Entry prerequisites and the future definition of done live in
[engineering/target-readiness.md](../../engineering/target-readiness.md). This
matrix is analysis input for a later decision, not a commitment.

## Current semantics checked in this revision

The 2026-12-06 version of this note used pre-v5 assumptions (`Int` = wrapping
i64, `Str` as the text type, and a C-ABI-shaped `ApiTy` contract). Current
semantics are:

- Fixed-width integers `I8`..`I128` and `U8`..`U128`. `+ - * / %` and unary `-`
  are checked and return `Result<T, NumError>`; overflow is `Err(Overflow)`, not
  wrapping. Bitwise and shift operations are total within their operand types,
  and literal range is checked at compile time.
- Text types are `Ascii`, `Utf8`, `Utf16`, `Utf32`, and `Bytes`; `Str` no
  longer exists. `Decimal<S, W>` is fixed-scale with a checked coefficient;
  `JsonNumber` stores an exact JSON number lexeme; `Handle` (`api ... :: handle`)
  is an opaque host-owned value; and `(A, B) -> R` in an `api` position is a thin
  environment-free function pointer (`FnPtr`).
- The standard library is imported explicitly from the built-in `std` package
  (`list`, `utf8`, `json`, `decimal`, ...); library type names such as `List`,
  `Value`, and `JsonNumber` are not ambient prelude names.
- The default `api` contract is **target-native**, not a C ABI. C-ABI and
  runtime-free output is the opt-in `api abi` refinement, shipped in `0.19.0` as
  C ABI v1 for C; all five targets parse/type-check it and record
  `abi`/`abi_version` in the manifest, while only C emits `lt_abi.h`,
  `liblt_abi.*`, and `lt_abi_layout.json`. For target readiness, parse/type-check
  support and manifest metadata are required for every target; full C ABI
  artifacts are required only for targets claiming runtime-free/ABI support.

## Method and definitions

The contract surface is the current `api` surface: fixed-width integers,
`Bool`, `Decimal<S, W>`, `Ascii`/`Utf8`/`Utf16`/`Utf32`/`Bytes`, no-result procedures (internal `Unit`),
`Option`, `Result`, `T[N]`, thin `(A, B) -> R` function pointers, `api`-marked `struct`,
`enum`, `handle`, and `api` types that satisfy the target-native closure
rule ([api-surface.md](api-surface.md), [native-types.md](native-types.md)).
Collections such as `List`, `Map`, `Dict`, `Set`, and `JsonNumber` are normal
`api`-named types with target-native or documented fallback representations.

The `Runtime-free` column and the C-ABI discussion below measure the stricter
opt-in FFI profile, not default `api` output. **Runtime-free** here means all
three of the following, not merely "the compiler links a helper library":

1. the contract value is a host-native aggregate (or scalar) in the target's
   own type system — no LT wrapper type appears in the signature;
2. it crosses the call boundary by value in the host calling convention, not
   as a pointer to an LT/VM heap object;
3. a C consumer needs no LT runtime call to receive or pass the value (helper
   symbols for `Utf8` operations, checked arithmetic, or allocation may still be
   linked, exactly as the C target links runtime helpers).

Legend: **✓** satisfies the column; **△** possible only with a generated/manual
wrapper or a material caveat noted below; **✗** requires a runtime object, VM,
or lacks the feature. `Record` and `Sum` cells assume primitive-only fields:
`Utf8` is the common spoiler and is called out per language. "Checked
arithmetic" in the integer column means checked emitter/runtime helpers return
`Result<T, NumError>`; the native behavior listed is only the host starting
point, never the promised LT semantics.

Cost is the port of emitter + runtime + conformance, in the unit of the
existing targets (~1.5k lines of runtime plus emitter; see
[backends](../backends/index.md)): **S** ≈ shipped-equivalent, **M** ≈ one new
emitter and a thin runtime, **L** ≈ new object model or marshalling layer.

## Matrix

| Language | Plain record (by value) | Fixed `T[N]` (by value) | Sum type (native, unboxed) | Fixed-width / checked arithmetic | `Utf8` representation | C ABI (opt-in) | Runtime | Cost | Hardest blocker |
|---|---|---|---|---|---|---|---|---|---|
| **TypeScript** | ✗ class instance is a heap object ([classes](https://tc39.es/ecma262/#sec-class-definitions)) | ✗ JS `Array` is an exotic heap object ([Array](https://tc39.es/ecma262/#sec-array-exotic-objects)) | ✗ discriminated union of objects ([TS unions](https://www.typescriptlang.org/docs/handbook/2/narrowing.html#discriminated-unions)) | `number` for ≤32-bit widths, `bigint` + `BigInt.asIntN`/`asUintN` for 64/128-bit; checked runtime helpers return `Result<T, NumError>` ([BigInt](https://tc39.es/ecma262/#sec-bigint.asintn)) | `string` native in `api`; UTF-16 code units; code points via iteration ([String](https://tc39.es/ecma262/#sec-ecmascript-language-types-string-type)) | none; Node-API/WASM embedding ([Node-API](https://nodejs.org/api/n-api.html)) | JS engine + GC | S — shipped emitter | no native ABI; target-native contract is a JS module |
| **Python** | ✗ dataclass instance is a heap object ([dataclasses](https://docs.python.org/3/library/dataclasses.html)) | ✗ heap tuple or list; runtime container, no by-value aggregate ([tuple](https://docs.python.org/3/library/stdtypes.html#tuples)) | ✗ class union, boxed ([typing.Union](https://docs.python.org/3/library/typing.html#typing.Union)) | `int` arbitrary precision; checked runtime helpers range-check and return `Result<T, NumError>` ([numeric](https://docs.python.org/3/library/stdtypes.html#typesnumeric)) | `str` native in `api`; Unicode code points; O(1) index ([str](https://docs.python.org/3/library/stdtypes.html#text-sequence-type-str)) | CPython C API, interpreter required ([C API](https://docs.python.org/3/c-api/)) | CPython + refcount/GC | S — shipped emitter | interpreter-bound objects |
| **Go** | ✓ struct ([struct](https://go.dev/ref/spec#Struct_types)) | ✓ `[N]T` ([array](https://go.dev/ref/spec#Array_types)) | △ no sum syntax; emitted tag + payload struct | `int64`/fixed types; runtime checked helpers return `Result<T, NumError>` ([spec](https://go.dev/ref/spec#Integer_overflow)) | `type Utf8 string`; UTF-8 bytes; code points O(n) ([spec](https://go.dev/ref/spec#String_types)) | `c-shared`/cgo, Go runtime linked ([cgo](https://pkg.go.dev/cmd/cgo), [build modes](https://pkg.go.dev/cmd/go#hdr-Build_modes)) | Go runtime + GC | S — shipped emitter | no native sum; `c-shared` drags runtime |
| **C** | ✓ struct ([N1570 §6.7.2.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)) | ✓ wrapper struct around `T v[N]` ([N1570 §6.2.5](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)) | △ no syntax; tag + union is unboxed ([N1570 §6.7.2.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)) | `int64_t`; signed overflow UB, checked helpers return `Result<T, NumError>` ([N1570 §6.5](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)) | `lt_utf8 {ptr,len}` length-prefixed UTF-8; code points O(n); NUL-preserving ([N1570 §7.1.1](https://www.open-std.org/jtc1/sc22/wg14/www/docs/n1570.pdf)) | native (C is the ABI) | none for contract; runtime helpers + arena for containers | S — shipped emitter | manual lifetime/arena for runtime containers |
| **Rust** | ✓ struct ([structs](https://doc.rust-lang.org/reference/items/structs.html)) | ✓ `[T; N]` ([array](https://doc.rust-lang.org/reference/types/array.html)) | ✓ `enum` tag + payload, unboxed ([enums](https://doc.rust-lang.org/reference/items/enumerations.html)) | `i64`; `checked_*` helpers return `Result<T, NumError>` ([overflow](https://doc.rust-lang.org/reference/expressions/operator-expr.html#overflow)) | `Utf8` newtype over UTF-8; code-point ops O(n) ([str](https://doc.rust-lang.org/std/primitive.str.html)) | `#[repr(C)]` + `extern "C"`; no GC ([layout](https://doc.rust-lang.org/reference/type-layout.html#reprc)) | none (no GC) ([runtime](https://doc.rust-lang.org/reference/runtime.html)) | M — repr(C) + thin runtime | `Utf8` ownership across FFI; runtime-free profile needs explicit adapter |
| **Java** | ✗ record instance is an object ([JLS 8.10](https://docs.oracle.com/javase/specs/jls/se21/html/jls-8.html#jls-8.10)); value objects preview only ([JEP 401](https://openjdk.org/jeps/401)) | ✗ array is an object ([JLS 4.3.1](https://docs.oracle.com/javase/specs/jls/se21/html/jls-4.html#jls-4.3.1)) | ✗ sealed interface + records, boxed ([JEP 409](https://openjdk.org/jeps/409)) | `long`; host wraps, checked helpers return `Result<T, NumError>` ([JLS 4.2.2](https://docs.oracle.com/javase/specs/jls/se21/html/jls-4.html#jls-4.2.2), [15.18.2](https://docs.oracle.com/javase/specs/jls/se21/html/jls-15.html#jls-15.18.2)) | `String` UTF-16; `codePointAt` ([String](https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/lang/String.html)) | JNI or Panama, JVM required ([JNI](https://docs.oracle.com/javase/21/docs/specs/jni/index.html), [JEP 454](https://openjdk.org/jeps/454)) | JVM + GC | L — JVM objects + JNI | no value types in GA: every contract aggregate is an object |
| **Kotlin** | △ full value classes in 2.5 (experimental); data class is an object ([2.5](https://kotlinlang.org/docs/whatsnew25.html)) | ✗ `IntArray` is a JVM array object ([arrays](https://kotlinlang.org/docs/arrays.html)) | ✗ sealed class hierarchy, boxed ([sealed](https://kotlinlang.org/docs/sealed-classes.html)) | `Long`; JVM wrap, checked helpers return `Result<T, NumError>` ([numbers](https://kotlinlang.org/docs/numbers.html)) | JVM `String`, UTF-16 ([strings](https://kotlinlang.org/docs/strings.html)) | JNI on JVM; Kotlin/Native cinterop ([JNI](https://kotlinlang.org/docs/java-interop.html), [cinterop](https://kotlinlang.org/docs/native-c-interop.html)) | JVM/ART + GC | L — JVM objects + JNI | JVM arrays/sums boxed; full value classes experimental |
| **C#** | ✓ struct is a value type ([struct](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/builtin-types/struct)) | ✓ `[InlineArray(N)]` struct ([struct](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/builtin-types/struct)) | △ C# 15 `union` is boxed; emitted tag+payload struct is unboxed ([unions](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/proposals/csharp-15.0/unions)) | `long`; unchecked wrap by default, checked helpers return `Result<T, NumError>` ([integral](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/builtin-types/integral-numeric-types), [checked](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/statements/checked-and-unchecked)) | UTF-16 code units; `Rune` for code points ([String](https://learn.microsoft.com/en-us/dotnet/api/system.string)) | NativeAOT + `UnmanagedCallersOnly` ([AOT](https://learn.microsoft.com/en-us/dotnet/core/deploying/native-aot/), [UCO](https://learn.microsoft.com/en-us/dotnet/api/system.runtime.interopservices.unmanagedcallersonlyattribute)) | CoreCLR/NativeAOT + GC | L — NativeAOT + text marshalling | managed `string`; native union boxes |
| **Swift** | ✓ struct is a value type ([structures](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/classesandstructures/)) | △ `InlineArray` only since Swift 6.2; else tuple ([SE-0453](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0453-vector.md)) | ✓ `enum` with associated values ([enums](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/enumerations/)) | 64-bit `Int`; traps by default, `&+` wraps; checked helpers return `Result<T, NumError>` ([operators](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/advancedoperators/)) | `String` grapheme cluster; `unicodeScalars`/UTF-8 buffer ([strings](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/stringsandcharacters/)) | partial: `@_cdecl` export, Swift runtime linked `[unverified]` | Swift runtime + ARC | M — value types; `Utf8` buffer | C export is underscored/not formal; `String` grapheme model |
| **Dart** | ✗ record is an immutable object ([records](https://dart.dev/language/records)) | ✗ `List`/typed-data heap object ([lists](https://dart.dev/language/collections#lists)) | ✗ sealed class hierarchy, boxed ([class modifiers](https://dart.dev/language/class-modifiers)) | native 64-bit signed wraps; web 53-bit; checked helpers return `Result<T, NumError>` ([numbers](https://dart.dev/guides/language/numbers)) | UTF-16 code units; `runes` O(n) ([types](https://dart.dev/language/built-in-types#strings)) | `dart:ffi` + `NativeCallable`, VM required ([C interop](https://dart.dev/interop/c-interop)) | Dart VM/AOT + GC | L — no value types; FFI copies | no value records/arrays; FFI copies |
| **Scala** | ✗ case class is an object ([case classes](https://docs.scala-lang.org/tour/case-classes.html)) | ✗ JVM `Array` object ([arrays](https://docs.scala-lang.org/overviews/collections/arrays.html)) | ✗ sealed trait/case class, boxed ([case classes](https://docs.scala-lang.org/tour/case-classes.html)) | `Long` 64-bit; JVM wrap, checked helpers return `Result<T, NumError>` ([Long](https://www.scala-lang.org/api/3.x/scala/Long.html)) | JVM `String`, UTF-16 ([String](https://docs.oracle.com/en/java/javase/21/docs/api/java.base/java/lang/String.html)) | JNI or Panama, JVM required ([JNI](https://docs.oracle.com/en/java/javase/21/docs/specs/jni/index.html)) | JVM + GC | L — JVM objects + JNI | JVM object model; value classes single-field ([value classes](https://docs.scala-lang.org/overviews/core/value-classes.html)) |
| **Haskell** | ✗ `data` record is a heap closure ([report §4.2.1](https://www.haskell.org/onlinereport/haskell2010/haskellch4.html#x10-620004.2.1)) | ✗ no fixed array type; `UArray` is heap ([array](https://hackage.haskell.org/package/array/docs/Data-Array.html)) | △ native ADT, boxed; `UnboxedSums` opt-in ([primitives](https://downloads.haskell.org/ghc/latest/docs/users_guide/exts/primitives.html)) | `Int` is machine word, only ≥30 bits guaranteed; fixed-width/checked helpers needed ([Data.Int](https://hackage.haskell.org/package/base/docs/Data-Int.html)) | `String = [Char]` linked list; O(n), Text is UTF-16 ([Prelude](https://hackage.haskell.org/package/base/docs/Prelude.html#t:String)) | FFI + GHC RTS; boxed values need marshalling ([FFI](https://www.haskell.org/onlinereport/haskell2010/haskellch8.html)) | GHC RTS + GC ([RTS](https://downloads.haskell.org/ghc/latest/docs/users_guide/runtime_control.html)) | L — boxed values; FFI marshalling | lazy boxed values; no plain record ABI |
| **OCaml** | ✗ record is a heap block (single-field `[@@unboxed]` only) ([C interface §2](https://ocaml.org/manual/5.3/intfc.html)) | ✗ `'a array` is a heap block ([Array](https://ocaml.org/manual/5.3/api/Array.html)) | △ native variant; payload lives in a heap block ([values §2.5](https://ocaml.org/manual/5.3/values.html)) | `int` is 63-bit signed on 64-bit (31 on 32-bit); fixed `Int64` is boxed; checked helpers needed ([values §2.1](https://ocaml.org/manual/5.3/values.html)) | byte string, no built-in Unicode ([String](https://ocaml.org/manual/5.3/api/String.html)) | C interface with runtime lock and GC roots ([intfc](https://ocaml.org/manual/5.3/intfc.html)) | OCaml runtime + GC ([runtime](https://ocaml.org/manual/5.3/runtime.html)) | L — 63-bit int; boxed blocks | 63-bit `int`; boxed records |
| **F#** | △ `[<Struct>]` record is by-value; default is a reference type ([records](https://learn.microsoft.com/en-us/dotnet/fsharp/language-reference/records)) | ✗ .NET array is a reference object ([arrays](https://learn.microsoft.com/en-us/dotnet/fsharp/language-reference/arrays)) | △ native DU; `[<Struct>]` gives a value DU ([DUs](https://learn.microsoft.com/en-us/dotnet/fsharp/language-reference/discriminated-unions)) | `int64`; unchecked by default, checked helpers return `Result<T, NumError>` ([operators](https://learn.microsoft.com/en-us/dotnet/fsharp/language-reference/symbol-and-operator-reference/arithmetic-operators)) | .NET `String`, UTF-16 ([String](https://learn.microsoft.com/en-us/dotnet/api/system.string)) | .NET NativeAOT + `UnmanagedCallersOnly` ([AOT](https://learn.microsoft.com/en-us/dotnet/core/deploying/native-aot/)) | .NET + GC | L — .NET objects; no inline array | managed `Utf8`; no inline fixed array |
| **Elixir** | ✗ struct/map is a heap term ([structs](https://hexdocs.pm/elixir/structs.html)) | ✗ tuple is a heap term ([Tuple](https://hexdocs.pm/elixir/Tuple.html)) | ✗ tagged tuple convention, heap ([Tuple](https://hexdocs.pm/elixir/Tuple.html)) | arbitrary precision `[unverified]`; checked helpers constrain range and return `Result<T, NumError>` ([Integer](https://hexdocs.pm/elixir/Integer.html)) | UTF-8 binary; `String.codepoints` O(n) ([String](https://hexdocs.pm/elixir/String.html)) | NIF shared library loaded by BEAM ([NIF](https://www.erlang.org/doc/system/nif.html)) | BEAM + per-process GC ([memory](https://www.erlang.org/doc/system/memory.html)) | L — BEAM terms + NIF | heap terms and bignum; NIF is a bridge |
| **Erlang** | ✗ record is a tuple, heap ([data types](https://www.erlang.org/doc/system/data_types.html)) | ✗ tuple, heap ([data types](https://www.erlang.org/doc/system/data_types.html)) | ✗ tagged tuple, heap ([data types](https://www.erlang.org/doc/system/data_types.html)) | arbitrary precision `[unverified]`; checked helpers constrain range and return `Result<T, NumError>` ([data types](https://www.erlang.org/doc/system/data_types.html)) | list of code points or byte binary ([data types](https://www.erlang.org/doc/system/data_types.html)) | NIF shared library loaded by BEAM ([NIF](https://www.erlang.org/doc/system/nif.html)) | BEAM + per-process GC ([memory](https://www.erlang.org/doc/system/memory.html)) | L — BEAM terms + NIF | heap terms and bignum; NIF is a bridge |
| **Ruby** | ✗ everything is an object ([Object](https://docs.ruby-lang.org/en/master/Object.html)) | ✗ `Array` is a heap object ([Array](https://docs.ruby-lang.org/en/master/Array.html)) | ✗ no sum type; case/class convention | arbitrary precision `[unverified]`; checked helpers constrain range and return `Result<T, NumError>` ([Integer](https://docs.ruby-lang.org/en/master/Integer.html)) | encoding-tagged bytes; `length` counts characters ([String](https://docs.ruby-lang.org/en/master/String.html)) | C extension linked into MRI ([extensions](https://docs.ruby-lang.org/en/master/extension_rdoc.html)) | MRI + GC ([GC](https://docs.ruby-lang.org/en/master/GC.html)) | L — dynamic objects + C ext | dynamic objects; no static contract |
| **PHP** | ✗ array/object only ([array](https://www.php.net/manual/en/language.types.array.php)) | ✗ array is a hash table ([array](https://www.php.net/manual/en/language.types.array.php)) | ✗ enums are singleton objects, no payload ([enums](https://www.php.net/manual/en/language.enumerations.overview.php)) | 64-bit `int`; overflow becomes `float`, runtime must check and return `Result<T, NumError>` ([integer](https://www.php.net/manual/en/language.types.integer.php)) | byte string; `mbstring` for Unicode ([string](https://www.php.net/manual/en/language.types.string.php)) | Zend extension or FFI extension, PHP required ([FFI](https://www.php.net/manual/en/book.ffi.php)) | Zend VM + GC | L — dynamic arrays + Zend/FFI | dynamic arrays; `int` overflow changes type |
| **Lua** | ✗ table only ([manual §2.1](https://www.lua.org/manual/5.4/manual.html#2.1)) | ✗ table only ([manual §2.1](https://www.lua.org/manual/5.4/manual.html#2.1)) | ✗ no sum type; table convention | 64-bit integer wraps; checked helpers return `Result<T, NumError>` ([manual §2.1](https://www.lua.org/manual/5.4/manual.html#2.1)) | byte string; length is bytes ([manual §2.1](https://www.lua.org/manual/5.4/manual.html#2.1)) | C API requires `lua_State` ([manual §4](https://www.lua.org/manual/5.4/manual.html#4)) | Lua VM + incremental GC ([manual §2.5](https://www.lua.org/manual/5.4/manual.html#2.5)) | L — tables + C API state | tables only; byte strings |
| **Julia** | ✓ immutable `isbits` struct (boxed otherwise) ([types](https://docs.julialang.org/en/v1/manual/types/)) | △ `NTuple{N,T}` is a value tuple, not an array type ([types](https://docs.julialang.org/en/v1/manual/types/)) | ✗ no sum type; abstract types + heap subtypes ([types](https://docs.julialang.org/en/v1/manual/types/)) | `Int64` on 64-bit wraps; checked helpers return `Result<T, NumError>` ([integers](https://docs.julialang.org/en/v1/manual/integers-and-floating-point-numbers/)) | UTF-8; byte index, code points O(n) ([strings](https://docs.julialang.org/en/v1/manual/strings/)) | `@ccall` / `@ccallable`, Julia runtime init required ([C](https://docs.julialang.org/en/v1/manual/calling-c-and-fortran-code/)) | Julia runtime + GC ([GC](https://docs.julialang.org/en/v1/devdocs/gc/)) | L — no sum; JIT/runtime | no sum type; JIT/runtime in the loop |

## Function pointers in a value struct

A narrower probe than the matrix above: a struct field of type `R (*)(A, B)`
(thin pointer, no captured environment), the struct passed and returned by
value across the C ABI, and the pointer called or produced without a runtime
trampoline. Current v6 `api` position `(A, B) -> R` is a thin `FnPtr`; C and Rust
target-native output uses thin C function pointers, while TypeScript, Python,
and Go use the host function value. The opt-in C ABI profile uses the thin
pointer representation.

| Verdict | Languages | Evidence |
|---|---|---|
| ✓ **Full** | **C**, **Rust**, **C#** | C: `R (*)(A, B)` is an ordinary struct member. Rust: `extern "C" fn` in `#[repr(C)]`, produced by `#[no_mangle] extern "C"`. C#: `delegate* unmanaged[Cdecl]<...>` in an unmanaged struct, produced by `[UnmanagedCallersOnly]` (.NET 5+, `unsafe`). |
| △ **Conditional** | **Swift**, **Kotlin/Native**, **Dart**, **Julia**, **LuaJIT** | Swift `@convention(c)` is thin, but a Swift-declared struct with such a field is not guaranteed C layout `[unverified]`; import the struct from a C header. Kotlin/Native has `CPointer<CFunction<...>>` and `CValue<T>`; the JVM does not. Dart stores `Pointer<NativeFunction<...>>` in a `Struct`, but producing a callback needs `NativeCallable`. Julia uses an `isbits` struct with `Ptr{Cvoid}`; `@cfunction` dispatches into the runtime. LuaJIT's `ffi.cdef` supports it; standard Lua does not. |
| ✗ **No** | TypeScript, Python, Go, Java, Kotlin/JVM, Scala, F#, Haskell, OCaml, Elixir, Erlang, Ruby, PHP, Lua | Closures are heap/2-word values (TS, Python, Go, JVM, F#, BEAM, Ruby, PHP, Lua); Go maps a C pointer to `uintptr` and needs a C gateway to call it; Scala Native has `CFuncPtr` but does not pass structs by value; F#/OCaml have no thin function-pointer type (delegates/libffi only); Haskell has `FunPtr` but structs go through `Storable`/`Ptr`, not by value. |

For the five shipped targets the runtime-free C-ABI answer is **C and Rust
only**. Go's `func` is a two-word closure and cgo cannot call an arbitrary
function pointer; TypeScript and Python are engine-bound. Their default `api`
emission therefore uses the host function value and is managed-tier parity, not
a C ABI promise; `api abi` is the opt-in C ABI v1 refinement, with C owning the
C ABI artifacts.

## Per-language notes

Cells marked ✓ for **Record** assume primitive-only fields. A record containing
`Utf8` is not blittable in C#, Swift, Julia (non-`isbits`), or Go's `c-shared`
bridge. C and Rust can lay a `Utf8` out as a plain `{ptr, len}` aggregate; Go's
struct value is native inside Go, but crossing `c-shared` marshals it.

- **TypeScript / Python.** Shipped target-native profiles: records, arrays, and
  sums are heap objects with runtime metadata. Correctness comes from the
  emitter, including checked arithmetic helpers and `Utf8` validation; no C ABI
  exists without an engine/interpreter.
- **Go.** Structs and `[N]T` are genuine value aggregates, but there is no sum
  syntax: the backend emits a tag plus payload struct. `c-shared` is a real C
  ABI but links the Go runtime and GC.
- **C.** The reference runtime-free profile: structs, array wrapper structs, and
  tag+union enums are plain aggregates. Current v6 emits length-prefixed text
  structs (`lt_utf8 {ptr,len}`, etc.), checked arithmetic helpers returning
  `Result<T, NumError>`, a runtime arena for dynamic values, and explicit text
  boundary helpers; signed overflow UB is never exposed to LT semantics.
- **Rust.** The closest fit of any target for the runtime-free profile:
  `#[repr(C)]` structs, `[T; N]`, inline `enum`s, no GC, and `extern "C"`. The
  default Rust target is already shipped with target-native `api`; a future FFI
  profile still needs `Utf8` ownership across the boundary and explicit C ABI
  artifacts. Checked arithmetic already uses `checked_*` helpers, not debug-mode
  panics.
- **Java / Kotlin / Scala.** The JVM has no general value types in Java GA:
  records, data classes, case classes, and arrays are objects. Value objects
  are preview in JDK 28 ([JEP 401](https://openjdk.org/jeps/401)), not a
  shipping target yet. Kotlin 2.5 adds experimental multi-field value classes
  ([2.5](https://kotlinlang.org/docs/whatsnew25.html)); Scala value classes
  still hold one property. JNI or Panama is required, and the JVM/GC is always
  present.
- **C#.** `struct` + `[InlineArray]` cover record and fixed array; NativeAOT and
  `UnmanagedCallersOnly` provide the export. C# 15 added `union`, but union
  declarations store one reference field and box value cases
  ([unions](https://learn.microsoft.com/en-us/dotnet/csharp/language-reference/proposals/csharp-15.0/unions));
  emit a tag+payload struct for the unboxed profile, as C does. The managed
  `string` and GC remain.
- **F#.** `[<Struct>]` records and DUs are value types, but they are opt-in and
  have no inline fixed array; arrays are .NET reference objects. Same .NET
  string/AOT constraints as C#.
- **Swift.** Structs and enums with associated values are value types with
  inline payloads; `InlineArray` (Swift 6.2) closes the array gap. `String` is a
  grapheme-cluster collection, so code-point work is O(n), and the C export
  story (`@_cdecl`) is underscored and `[unverified]`.
- **Dart.** Records, lists, and sealed classes are heap objects; there is no
  value-record or fixed-array type. `dart:ffi` can call C, but values must be
  allocated/marshalled in native memory. Native ints are 64-bit; web ints are
  53-bit.
- **Haskell.** Native ADTs are the right shape but boxed by default; unboxed
  sums are a GHC extension. `Int` is only guaranteed to be at least 30 bits
  (64 on GHC/x86-64), records are closures, and FFI values need `Storable`
  marshalling. Fixed-width checked arithmetic needs explicit helpers.
- **OCaml.** `int` is 63-bit on a 64-bit host (31-bit on 32-bit), a hard
  mismatch with fixed-width `I64`/`U64`; the `Int64` module offers boxed
  64-bit values. Records, arrays, and payload variants are heap blocks; only
  single-field records can be `[@@unboxed]`. The C interface requires the
  runtime lock and GC roots.
- **Elixir / Erlang.** Terms live on per-process BEAM heaps; tuples and maps are
  the only aggregates, and tagged tuples are the sum idiom. Integers are
  arbitrary precision `[unverified]`. A NIF is a C library loaded *into* the VM,
  not an exported ABI.
- **Ruby / PHP / Lua.** Dynamic object/table models with no static contract
  types. Ruby's integers are arbitrary precision `[unverified]`; PHP's integer
  overflow silently becomes a float, so the emitter must validate and return
  `Result<T, NumError>`; Lua's only aggregate is the table and its strings are
  bytes. Each requires its VM and a C-extension/FFI bridge.
- **Julia.** Immutable `isbits` structs and `NTuple` are value aggregates, but
  there is no native sum type (abstract types dispatch through heap objects),
  and `String` is indexed by UTF-8 byte. `@ccall`/`@ccallable` require an
  initialized Julia runtime and GC.

## Recommendation

**Target expansion is not planned or selected.** The 2026-12-31 feature-freeze
lift removed the policy block, but no target is chosen or scheduled; see
[engineering/target-readiness.md](../../engineering/target-readiness.md) for
entry prerequisites and the definition of done. This ranking is analysis input
once target work is authorized.

**Existing baseline (S):** TypeScript, Python, Go, C, and Rust are the shipped
five targets. Do not re-port; keep them as the conformance baseline and the
reference for current v6 semantics (checked arithmetic, text types,
`Decimal<S, W>`, `JsonNumber`, handles, thin `FnPtr`, explicit std imports).

**Best future candidates (deferred; no selection made):**

1. **C# — L.** Struct + `InlineArray` satisfy record and fixed array; NativeAOT
   + `UnmanagedCallersOnly` provide the C entry points. C# 15's `union` syntax
   exists but boxes, so the emitter still needs a tag+payload struct, as C
   already does. Cost is in NativeAOT packaging and the managed `string`
   boundary, not in the data model.
2. **Swift — M.** Structs and enums are native value types with inline
   payloads; `InlineArray` closes the fixed-array gap. The risk is concentrated
   in the C export (`@_cdecl`) and `Utf8` → UTF-8 buffer ownership, both
   prototype-sized.

**Later (managed-tier parity only, L):** Java, Kotlin, Dart, F#, Scala, Julia.
All can reach semantic parity the way TS/Python did — heap records, heap
arrays, boxed sums — but none can promise the runtime-free shape: Java/Kotlin/
Scala lack shipping general value types (JDK 28 / Kotlin 2.5 previews aside),
Dart has no value records, F# lacks inline fixed arrays, and Julia has no
tagged-union type (and JITs). They are worth doing only for ecosystem reach,
with the managed profile documented.

**Not yet (structural mismatch):** Haskell, OCaml, Elixir, Erlang, Ruby, PHP,
Lua. Haskell is lazy and boxed with no guaranteed 64-bit fixed integer; OCaml's
`int` is 63-bit and its records are blocks; the BEAM languages have bignums and
heap-only terms with NIF as the only bridge; Ruby/PHP/Lua have no static
contract type at all and PHP's integer overflow changes type to float. These are
not emitter-sized ports; they would require a different contract.

## What must be prototyped first (max 5)

Deferred with target expansion; none of these is scheduled.

1. **Opt-in FFI profile for remaining targets (Rust and future candidates).**
   C ABI v1 (`api abi`) is shipped for C; proving the same runtime-free profile
   on Rust and future targets (`Utf8` ownership/layout, fixed arrays/enums, and a
   plain C caller) remains deferred with target expansion.
2. **Checked arithmetic and v5 type normalization.** A shared conformance case
   for fixed-width checked operations returning `Result<T, NumError>`,
   `Decimal<S, W>`, `JsonNumber`, and `Utf8`/`Ascii`/`Utf16`/`Utf32`/`Bytes` on
   Rust, Swift, C#, and C, with no reliance on host wrap or trap defaults.
3. **C# NativeAOT ABI spike.** One `api`-marked `struct` with an `InlineArray`, one
   manual tag+payload sum, a `Handle`, a thin `FnPtr`, and one `Utf8` as
   `{byte*, len}`; export via `UnmanagedCallersOnly` and call it from C.
   Confirms blittability and the text ownership rule.
4. **Swift C export spike.** Check `@_cdecl` availability/stability, deploy
   `InlineArray` on the minimum toolchain, and convert `String` to a
   caller-owned UTF-8 buffer. Decide whether the Swift runtime may be linked.
5. **By-value ABI probe.** For each candidate, pass/return a record containing
   `T[4]`, an enum, and a thin function pointer from C and verify layout,
   alignment, and large-aggregate return (`sret`) against the generated header.
   This catches the ABI classification differences that a source-level test does
   not.

## Source policy

Every non-obvious claim above links to the language's official reference, spec,
or first-party FFI documentation. Secondary blogs were not used. Cells marked
`[unverified]`: Swift `@_cdecl` stability and arbitrary-precision integers in
Elixir, Erlang, and Ruby (the official pages document the integer type but do
not state the precision/overflow rule explicitly).
