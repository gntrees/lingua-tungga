# Releasing `lt`

Releases are built **locally**, not in CI. The reasons:

- Building a release `lt` on your own machine finishes in seconds to about 1.5
  minutes (first full build), with no runner queue.
- It uses no Actions minutes and does not depend on runner quota.
- The uploaded artifact is exactly what you tested on that machine.

## Commands

```sh
./scripts/release.sh v0.13.3              # bump on a branch, open a PR
./scripts/release.sh v0.13.3 --dry-run    # print the plan, touch nothing
./scripts/release.sh v0.13.3 --finish     # after the PR merges: tag, build, upload
./scripts/release.sh v0.13.3 --finish --no-bump   # rebuild artifacts for a tag
./scripts/release.sh v0.13.3 --quick      # phase one, gate without --full
LT_TARGET=x86_64-pc-windows-msvc ./scripts/release.sh v0.13.3 --finish
```

## Two phases

`main` only accepts changes through PRs, so a version bump cannot be a direct push.
A release is split in two:

1. **Phase one** (no flag) — runs on a clean `main` identical to
   `origin/main`. The script moves `## Unreleased` in `CHANGELOG.md` to
   `## X.Y.Z — date`, bumps the version in `Cargo.toml`, updates the command examples
   in `README.md` and `engineering/release.md`, runs the local gate,
   commits on the `chore/release-vX.Y.Z` branch, then opens a PR.
2. **Phase two** (`--finish`) — runs on `main` after that PR merges. The script
   verifies `Cargo.toml` is already `X.Y.Z`, creates an annotated tag at the merge
   commit, builds the artifacts, pushes the tag, then creates or updates the GitHub release.

`--no-bump` only applies to phase two: it skips the version check and rebuilds
artifacts for an existing tag. `--skip-checks` is also only for rebuilds; phase one
always runs the gate unless `--dry-run`.
`--publish` is still accepted as the old alias for `--finish`.

The output in `dist/`:

```
lt-<target>.tar.gz          (Windows: lt-<target>.zip)
lt-<target>.tar.gz.sha256
```

The target name follows the Rust triple, e.g. `x86_64-unknown-linux-gnu`. The
`scripts/install.sh` script looks for the same name, so there is no extra step.

`install.sh` also accepts `LT_BASE_URL` for a mirror or local server, so the
download + checksum + install path can be tested without publishing anything:

```sh
cd dist && python3 -m http.server 8765 &
LT_BASE_URL=http://127.0.0.1:8765 LT_PREFIX=/tmp/lt-prefix \
  ./scripts/install.sh
```

## Cross-compile limits

| Target | Can be built on | Notes |
|---|---|---|
| `x86_64-unknown-linux-gnu` | Any Linux | default on the developer machine |
| `aarch64-unknown-linux-gnu` | Linux + cross linker | needs `gcc-aarch64-linux-gnu`; not yet proven in CI |
| `x86_64-pc-windows-msvc` | Windows, or Linux with `cargo-xwin`/mingw | not tried automatically |
| `aarch64-apple-darwin`, `x86_64-apple-darwin` | macOS | the Apple SDK may not be redistributed, so a Mac is required |

So "moving fully to local" means **Linux is released from your machine, macOS
must come from a Mac**. If there is no Mac, `.github/workflows/release.yml` can be
run manually (`workflow_dispatch`) for the Apple targets; that workflow no longer
runs automatically on tags.

## If you need aarch64 Linux

It needs a deterministic cross toolchain. Two common options:

- `cargo-zigbuild` + `zig` (`pip install ziglang`), then
  `cargo zigbuild --target aarch64-unknown-linux-gnu`, or
- `cross` (needs Docker).

Until that is installed, aarch64 Linux releases are deliberately skipped and
`scripts/install.sh` gives a clear message on that architecture.
