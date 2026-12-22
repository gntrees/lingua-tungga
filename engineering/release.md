# Releasing `lt`

A pushed `v*` tag is the normal release path. `.github/workflows/release.yml`
builds every published target, then attaches the archives and their `.sha256`
files to the GitHub Release for the tag, creating the release when it is absent.
CI is the only publisher: `scripts/release.sh --finish` only creates and pushes
the tag. `--local-upload` is the explicit fallback when Actions is unavailable
or when you need to rebuild a single host target.

## Published targets

| Target | Runner | Archive |
|---|---|---|
| `x86_64-unknown-linux-gnu` | `ubuntu-latest` | `lt-<target>.tar.gz` |
| `aarch64-unknown-linux-gnu` | `ubuntu-24.04-arm` (native) | `lt-<target>.tar.gz` |
| `x86_64-pc-windows-msvc` | `windows-latest` | `lt-<target>.zip` |
| `aarch64-apple-darwin` | `macos-14` | `lt-<target>.tar.gz` |
| `x86_64-apple-darwin` | `macos-15-intel` | `lt-<target>.tar.gz` |

Each archive contains the `lt` binary (`lt.exe` on Windows), `README.md`, and
`LICENSE`. The adjacent `.sha256` file holds the digest of the archive. The file
name is `lt-<target>.<ext>`, the same naming `scripts/release.sh` and
`scripts/install.sh` use, so the installer needs no special case.

The arm64 Linux job runs natively on GitHub's arm64 runner. This repository is
public, where that runner is free, so no `cross`, `cargo-zigbuild`, Docker, or
cross linker is involved, and the binary links against the runner's own glibc.
If the repository moves to a plan without arm64 runners, remove that matrix entry
until a reproducible cross toolchain exists. Shipping a Darwin-built or
glibc-mismatched binary is worse than omitting the target.

## Workflow triggers

- **Tag push** (`v*`) — the normal path. Phase two of `scripts/release.sh`
  pushes the tag, which starts this workflow.
- **Manual dispatch** — rebuilds the full matrix for an existing tag, for
  example after a runner outage or a failed upload. The tag must already exist.
  `scripts/release.sh vX.Y.Z --finish --no-bump` dispatches it for you.

The `attach` job downloads all build artifacts and then either uploads them with
`gh release upload --clobber` or creates the release with `gh release create`,
taking notes from the matching `CHANGELOG.md` section. A failed build prevents
the release step, so a partial matrix is not published silently.

## Commands

```sh
./scripts/release.sh v0.17.2              # bump on a branch, open a PR
./scripts/release.sh v0.17.2 --dry-run    # print the plan, touch nothing
./scripts/release.sh v0.17.2 --finish     # after the PR merges: tag and push
./scripts/release.sh v0.17.2 --finish --no-bump   # dispatch CI for an existing tag
./scripts/release.sh v0.17.2 --finish --local-upload   # fallback: build/upload locally
./scripts/release.sh v0.17.2 --quick      # phase one, gate without --full
LT_TARGET=x86_64-pc-windows-msvc ./scripts/release.sh v0.17.2 --finish --local-upload
```

## Two phases

`main` only accepts changes through PRs, so a version bump cannot be a direct
push. A release is split in two:

1. **Phase one** (no flag) — runs on a clean `main` identical to
   `origin/main`. The script moves `## Unreleased` in `CHANGELOG.md` to
   `## X.Y.Z — date`, bumps the version in `Cargo.toml`, updates the command
   examples in `README.md` and `engineering/release.md`, runs the local gate,
   commits on the `chore/release-vX.Y.Z` branch, then opens a PR.
2. **Phase two** (`--finish`) — runs on `main` after that PR merges. The script
   verifies `Cargo.toml` is already `X.Y.Z`, creates an annotated tag at the
   merge commit, pushes the tag, and exits. The tag starts the CI workflow,
   which builds the full matrix, takes the release notes from `CHANGELOG.md`,
   and creates or updates the GitHub release.

`--no-bump` only applies to phase two: it skips the version check and
re-dispatches `release.yml` for an existing tag (`gh workflow run release.yml
-f tag=vX.Y.Z`), or prints the manual dispatch command when `gh` is absent.
`--local-upload` is the explicit fallback: it builds the host target (or
`LT_TARGET`), pushes the tag when it is new, and creates or updates the release
with the same asset names and English note format as CI, limited to the target
it uploads. `--skip-checks` is only for phase one; phase one always runs the
gate unless `--dry-run`. `--publish` is still accepted as the old alias for
`--finish`.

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

## Local cross-compile limits

CI builds every published target natively, so cross-compiling is only relevant
if you are rebuilding by hand with `LT_TARGET`.

| Target | Local `--local-upload` | CI |
|---|---|---|
| `x86_64-unknown-linux-gnu` | Any Linux | `ubuntu-latest` |
| `aarch64-unknown-linux-gnu` | Linux + cross linker (`gcc-aarch64-linux-gnu`) | native `ubuntu-24.04-arm` |
| `x86_64-pc-windows-msvc` | Windows, or Linux with `cargo-xwin`/mingw | native `windows-latest` |
| `aarch64-apple-darwin`, `x86_64-apple-darwin` | macOS only; the Apple SDK may not be redistributed | `macos-14`, `macos-15-intel` |

The local script never cross-compiles on its own. Set `LT_TARGET` only when the
toolchain for that target is installed.
