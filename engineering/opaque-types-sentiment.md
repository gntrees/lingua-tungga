# Opaque types / handles — developer sentiment and counterarguments

Research note for the `handle` design question (2026-12). Sources are primary
docs plus Hacker News threads (HN Algolia was used because general search
engines were captcha-blocked from this host). Sentiment is therefore skewed
toward English-speaking systems/library developers on HN.

## Where opaque types / handles are endorsed

- **Zig `opaque {}`** — official language reference: "declares a new type with
  an unknown, but non-zero, size and alignment ... typically used for type
  safety when interacting with C code that does not expose struct details."
  The docs show `*Derp` vs `*Wat` rejected at compile time.
  https://ziglang.org/documentation/master/#opaque
- **Win32 STRICT handles** — Microsoft docs: with `STRICT`, "specific handle
  types are defined to be mutually exclusive; for example, you will not be able
  to pass an HWND where an HDC type argument is required." Without STRICT all
  handles are `HANDLE` (`PVOID`), so the compiler cannot catch mixing.
  https://learn.microsoft.com/en-us/windows/win32/winprog/enabling-strict
  https://learn.microsoft.com/en-us/windows/win32/winprog/windows-data-types
- **Go `cgo.Handle`** — official runtime/cgo API for passing Go values through
  C. It is an integer handle (`type Handle uintptr`) with `NewHandle` /
  `Value` / `Delete`; the zero value is invalid and usable as a C sentinel.
  Shows a mainstream language choosing an integer + registry handle, not a
  raw pointer.
  https://pkg.go.dev/runtime/cgo#Handle
- **C++ pimpl / opaque pointer** — long-standing idiom for ABI stability and
  compile-time isolation; C++26 adds `std::indirect`. HN thread is positive on
  ABI/compile-time wins, critical of boilerplate and indirection.
  https://news.ycombinator.com/item?id=49032095
  https://mariusbancila.ro/blog/2026/07/23/the-pimpl-idiom-and-the-cpp26-stdindirect-type/
- **Flow/TypeScript opaque types** — nominal wrappers for units/argument order;
  article cites the Mars Climate Orbiter as motivation.
  https://codemix.com/opaque-types-in-javascript
  https://news.ycombinator.com/item?id=15931431

## Counterarguments and friction

1. **Abstraction cost / hidden important facts.** HN comment on "Abstraction:
   Not what you think it is": a typedef to an opaque pointer "conceals, when
   you read code using it, that the type is really a pointer"; every abstraction
   has a cost and must "earn its keep."
   https://news.ycombinator.com/item?id=30854629
2. **Performance: no inlining / call indirection.** Comment on "Speed of Rust
   vs C": "there are no inline functions for a truly opaque type; everything
   goes through a function call. Indirect access through functions is the cost,
   which is worse than a mere pointer indirection."
   https://news.ycombinator.com/item?id=26447560
3. **Handle-table overhead is a real tradeoff.** Critical comment on "Handles
   are the better pointers": indirection tax on every lookup, generation-check
   tax, double the types/boilerplate, larger handles, resizing/compaction
   complexity. Works for games/data-oriented systems with simple lifetimes, not
   general OOP.
   https://news.ycombinator.com/item?id=50355177
   https://news.ycombinator.com/item?id=36419739
   Article: https://floooh.github.io/2018/06/17/handles-vs-pointers.html
4. **Language-level opaque FFI types are hard to implement.** Rust RFC 1861
   "extern types" was approved and implemented behind a feature in 2017, but the
   tracking issue is still open; unresolved questions include alignment/size
   assumptions causing compiler ICEs.
   https://github.com/rust-lang/rust/issues/43467
5. **Encapsulation vs "consenting adults" / readability.** Python opaque-types
   thread: some library authors want it to stop downstream mocks/private
   constructor abuse; critics say underscores are enough, "we're all adults
   here", inheritance breaks the pattern, coworkers find it hard to read, and
   tests must import private names. Some suggest Enum/Literal instead.
   https://news.ycombinator.com/item?id=48247416
   https://blog.glyph.im/2026/05/opaque-types-in-python.html
6. **Mental overhead vs payoff in structural type systems.** TypeScript/Flow
   thread: some commenters say the extra branded/opaque layer is not worth the
   mental overhead when an options object avoids the argument-order bug; others
   say it eliminates a real bug class.
   https://news.ycombinator.com/item?id=15931431

## Implications for Lingua Tungga's `handle`

- The concept is well-precedented (Zig `opaque`, Win32 typed handles, Go
  `cgo.Handle`, C++ pimpl, TS brands). Developers generally accept opaque
  boundary types for nominal type safety and ABI stability.
- LT's `handle` is narrower than most "opaque type" designs: LT cannot attach
  methods or inspect fields, only pass/store the handle and hand it to host
  callbacks. The usual "opaque ADT with operations" benefit does not apply
  inside LT.
- The strongest general critiques that apply here are: naming/pointer confusion
  (`handle` is not a pointer in-language), the cost of callbacks vs native
  operations, and keeping the concept justified vs a `U64` id + registry (which
  is what Go's own `cgo.Handle` uses).
