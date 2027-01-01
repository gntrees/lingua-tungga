# Summary

[Introduction](index.md)

# Getting started

- [Install](install.md)
- [Your first project](getting-started.md)
- [Tutorial: from zero to a host library](tutorial.md)

# Language

- [Guide](guide/README.md)
  - [Packages and files](guide/packages.md)
  - [Project profiles](guide/profiles.md)
  - [Types](guide/types.md)
  - [Declarations](guide/declarations.md)
  - [Expressions and statements](guide/expressions.md)
  - [Errors: Option, Result, and `?`](guide/errors.md)
  - [Tests](guide/tests.md)
- [Specification](spec.md)
- [Grammar](grammar.md)

# Reference

- [Standard library](stdlib.md)
- [Command line](cli.md)
- [Packages and dependencies](package-manager.md)
- [Import v5 (historical syntax; explicit `std` packages)](import-v5.md)
- [Import v4 (historical syntax; identity and addressing)](import-v4.md)
- [Import v3 (historical dependency design)](import-v3.md)
- [Backends](backends/index.md)
  - [TypeScript](backends/typescript.md)
  - [Python](backends/python.md)
  - [Go](backends/go.md)
  - [C](backends/c.md)
  - [Rust](backends/rust.md)

# Tools

- [Playground](/playground)
- [Editor support](editors.md)
- [Benchmark](bench.md)

# Project

- [Design notes](design/struct-subtyping.md)
  - [Dependency management v2](design/dependency-v2.md)
  - [Project profiles](design/project-profiles.md)
  - [Pure-LT config overlays](design/pure-lt-config.md)
  - [API surface](design/api-surface.md)
  - [C ABI](design/c-abi.md)
  - [Native types and namespaces](design/native-types.md)
  - [Native packages and compiler plugins](design/native-packages.md)
  - [Importable stdlib packages and import v5 (historical syntax)](design/stdlib-packages.md)
  - [Portability matrix](design/portability-matrix.md)
  - [Low-level types](design/low-level-types.md)
  - [Rust ABI spike (historical)](design/rust-abi-spike.md)
- [Changelog](changelog.md)
