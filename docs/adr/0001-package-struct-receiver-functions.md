# Package, struct, and receiver functions instead of classes

Lingua Tungga has no `class`. A file contains one or more `name :: package { ... }` namespaces, data is declared with nominal `struct` and `enum` types, and behaviour is package-level procedures with receiver sugar when the first parameter is a struct or enum. Methods inside types, inheritance, and implicit `self` are rejected, keeping every construct mappable to all five targets and simple enough for readable host output.

_Considered options_: a class-based OOP model (removed in v2 because it complicated cross-target lowering and encouraged inheritance); typeclasses/HKT (rejected because they need dictionary passing or witnesses the target subset does not share).
