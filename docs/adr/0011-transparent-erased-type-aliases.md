# Transparent, erased type aliases

A **Type alias** is a package-level declaration that names another type as a
transparent synonym, optionally parameterized by generic type arguments. It
creates no nominal type and carries no runtime representation: alias expansion
is resolved during checking, manifests and emitted targets see the underlying
type, and only source-level tooling must preserve the alias name for hover,
navigation, and rename. Aliases cannot carry an `api` contract modifier, are
non-recursive, and use the normal **Exposure**/**Re-exposure** rules.

_Considered options_: nominal aliases/newtypes (rejected because they change
identity, equality, ordering, and ABI layout); emitting target-language type
aliases (rejected because generic aliases and per-target alias forms do not map
uniformly across the five **Target**s and would leak an alias into the **Api**
manifest); allowing `api` on aliases (rejected because transparent aliases have
no stable ABI identity of their own).

_Consequences_: source readers and LSP users see the alias name, while **Api**
manifests, **Conformance** output, and generated code expand it to the
underlying type. Removing or changing an alias's underlying type later is still
a source-compatible change for non-`api` aliases, but any `api` declaration
written with the alias expands at publication time.
