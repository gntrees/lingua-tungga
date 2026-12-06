# Install

## Release binary

The installer downloads the release for your platform, verifies its SHA-256 checksum, and places `lt` in `$HOME/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/gntrees/lingua-tungga/main/scripts/install.sh | bash
```

Supported release targets:

| OS | Architecture | Target |
|---|---|---|
| Linux | x86_64 | `x86_64-unknown-linux-gnu` |
| macOS | x86_64 | `x86_64-apple-darwin` |
| macOS | arm64 | `aarch64-apple-darwin` |

Linux arm64 is not built yet; other OS and architecture combinations must download a release manually.

Pin a version with `LT_VERSION`:

```sh
LT_VERSION=v0.13.0 \
  curl -fsSL https://raw.githubusercontent.com/gntrees/lingua-tungga/main/scripts/install.sh | bash
```

Use `LT_PREFIX` to install somewhere else, and `LT_BASE_URL` to use a mirror:

```sh
LT_PREFIX="$HOME/.cargo" LT_BASE_URL=https://mirror.example/lt \
  ./scripts/install.sh
```

The binary is named `lt`. Make sure `$HOME/.local/bin` is on `PATH`.

## From source

```sh
cargo install --path crates/lt-cli
```

Or build the workspace binary directly:

```sh
cargo build --release
export PATH="$PWD/target/release:$PATH"
lt --help
```

## Target toolchains

`lt build` writes source files plus the target's project metadata and inline runtime: `package.json` and `tsconfig.json` for TypeScript, `pyproject.toml` for Python, `go.mod` for Go, C sources plus `lt_api.h` and a `Makefile`, and a Rust `Cargo.toml` plus `src/lib.rs`. It does not need the target toolchain.

Running `lt test --run` additionally needs the native test runner:

| Target | Requires |
|---|---|
| TypeScript | Node 20+, `vitest` |
| Python | Python 3.11+, `pytest` |
| Go | Go 1.22+ |
| C | a C11 compiler (`cc`) |
| Rust | `cargo` and `rustc` 1.70+ |

The generated TypeScript `package.json` declares `vitest` and `typescript`; install them with your package manager. The generated Python project does not declare `pytest`; install it in the environment you use. The repository's conformance scripts install `vitest`, `pytest`, and `mypy` for you.

## Verify the install

```sh
lt --help
lt check examples/library/catalog_test.lt
```

If `lt` is not found, the installer prints the directory to add to `PATH`.
