# Install

## Release binary

The installer downloads the release for your platform, verifies its SHA-256 checksum, and places `lt` in `$HOME/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/gntrees/lingua-tungga/main/scripts/install.sh | bash
```

Published release targets:

| OS | Architecture | Target | Archive |
|---|---|---|---|
| Linux | x86_64 | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| Linux | arm64 | `aarch64-unknown-linux-gnu` | `.tar.gz` |
| macOS | x86_64 | `x86_64-apple-darwin` | `.tar.gz` |
| macOS | arm64 | `aarch64-apple-darwin` | `.tar.gz` |
| Windows | x86_64 | `x86_64-pc-windows-msvc` | `.zip` |

The installer handles Linux (x86_64 and arm64) and macOS. On Windows, download
`lt-x86_64-pc-windows-msvc.zip` from the release page manually. Every archive
contains `lt` (`lt.exe` on Windows), `README.md`, and `LICENSE`, and every
release asset has a matching `.sha256` file.

CI builds these targets when a `v*` tag is pushed. See
[engineering/release.md](../engineering/release.md) for the target matrix and
the local fallback.

Pin a version with `LT_VERSION`:

```sh
LT_VERSION=v0.17.0 \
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

`lt build` writes source files plus the target's project metadata and per-domain runtime modules: `package.json`, `tsconfig.json`, and `_lingua_rt/` for TypeScript; `pyproject.toml` and `lt_runtime/` for Python; `go.mod` and `lt/` for Go; C sources with `lt_api.h`, the `lt_*.h` runtime headers, and a `Makefile`; and a Rust `Cargo.toml` plus `src/lib.rs` with the inline `lt::*` runtime modules. It does not need the target toolchain.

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
