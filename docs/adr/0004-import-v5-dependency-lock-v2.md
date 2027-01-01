# Explicit std imports and dependency lock v2

Imports are source-first and package-addressed (import v5): `std` packages are imported explicitly, file paths and URLs are not import specifiers, and unused imports are compile errors. External dependencies are declared in `lt.toml`, resolved by a deterministic backtracking resolver, and pinned in version-2 `lt.lock` with stable node ids and checksums; builds are lock-verified and offline-first, while only `lt add`/`lt remove`/`lt update` write the lock.

_Consequences_: library types such as `List` and `Map` must be imported from their owning `std` package; registry trust, workspace, and vendor flows follow the same lock discipline.
