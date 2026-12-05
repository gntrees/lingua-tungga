# Install

## Release binary

The installer downloads the release for your platform, verifies its SHA-256 checksum, and places `lt` in `$HOME/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/gntrees/lingua-tungga/main/scripts/install.sh | bash
```

Pin a version with `LT_VERSION`:

```sh
LT_VERSION=v0.8.0 \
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

`lt build` only writes source files. Running `lt test --run` needs the native toolchain for that target:

| Target | Requires |
|---|---|
| TypeScript | Node 20+ |
| Python | Python 3.11+ |
| Go | Go 1.22+ |

The repository's conformance scripts create the test dependencies (`vitest`, `pytest`, `mypy`) for you. A consumer project only needs the host language itself.

## Verify the install

```sh
lt --help
lt check examples/library/catalog_test.lt
```

If `lt` is not found, the installer prints the directory to add to `PATH`.
