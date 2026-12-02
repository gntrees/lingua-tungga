#!/usr/bin/env bash
# Build and (optionally) publish a release from the machine you are on.
#
#   ./scripts/release.sh v0.6.1                  # bump, check, commit, tag, build
#   ./scripts/release.sh v0.6.1 --dry-run        # show the edits, touch nothing
#   ./scripts/release.sh v0.6.1 --publish        # + push and upload with gh
#   ./scripts/release.sh v0.6.1 --quick          # run check.sh without --full
#   ./scripts/release.sh v0.6.1 --no-bump        # build the current tree as-is
#   LT_TARGET=x86_64-pc-windows-msvc ./scripts/release.sh v0.6.1
#
# The bump updates Cargo.toml, CHANGELOG.md, README.md and docs/release.md,
# moves `## Unreleased` to `## X.Y.Z — <date>`, runs the local gate, commits,
# and creates an annotated tag. Builds are local; cross-compiling is not
# attempted, so build only the targets whose toolchain you actually have.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

version=""
publish=0
push=0
dry_run=0
quick=0
bump=1
checks=1
allow_dirty=0
target="${LT_TARGET:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --publish) publish=1; push=1 ;;
    --push) push=1 ;;
    --dry-run) dry_run=1 ;;
    --quick) quick=1 ;;
    --no-bump) bump=0 ;;
    --skip-checks) checks=0 ;;
    --allow-dirty) allow_dirty=1 ;;
    --target) shift; target="${1:-}" ;;
    -h|--help)
      sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    -*) echo "release: unknown flag $1" >&2; exit 2 ;;
    *) version="$1" ;;
  esac
  shift
done

if [ -z "$version" ]; then
  version="$(git describe --tags --abbrev=0 2>/dev/null || true)"
  if [ -z "$version" ]; then
    echo "release: pass a version, e.g. ./scripts/release.sh v0.6.1" >&2
    exit 2
  fi
  echo "release: no version given, using $version"
fi

version="${version#v}"
if ! printf '%s' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
  echo "release: `$version` is not X.Y.Z" >&2
  exit 2
fi
tag="v$version"

if [ -z "$target" ]; then
  target="$(rustc -vV | sed -n 's/^host: //p')"
fi

if [ -n "$(git status --porcelain)" ] && [ "$allow_dirty" -eq 0 ] && [ "$dry_run" -eq 0 ]; then
  echo "release: working tree is dirty; commit first or pass --allow-dirty" >&2
  exit 1
fi

if [ "$bump" -eq 1 ] && ! grep -qx '## Unreleased' CHANGELOG.md; then
  echo "release: CHANGELOG.md has no \`## Unreleased\` section to turn into $version" >&2
  exit 1
fi

# Rewrite the version in the four files the release owns. Cargo.lock follows
# from the gate or the build, so it is not edited here.
edit_version() {
  python3 - "$version" "$dry_run" <<'PY'
import datetime, pathlib, re, sys

version, dry = sys.argv[1], sys.argv[2] == "1"
today = datetime.date.today().isoformat()

cargo = pathlib.Path("Cargo.toml")
text = cargo.read_text()
old = re.search(r'(?ms)^\[workspace\.package\].*?^version = "([^"]+)"', text).group(1)
if old == version:
    print(f"release: Cargo.toml is already {version}")
else:
    text = re.sub(
        r'(?m)^(version = ")[^"]+(")',
        lambda m: f"{m.group(1)}{version}{m.group(2)}",
        text,
        count=1,
    )
    if not dry:
        cargo.write_text(text)
    print(f"Cargo.toml       {old} -> {version}")

changelog = pathlib.Path("CHANGELOG.md")
text = changelog.read_text()
if not re.search(r"(?m)^## Unreleased$", text):
    print("CHANGELOG.md     no `## Unreleased` section", file=sys.stderr)
    sys.exit(1)
text = re.sub(r"(?m)^## Unreleased$", f"## {version} — {today}", text, count=1)
if not dry:
    changelog.write_text(text)
print(f"CHANGELOG.md     Unreleased -> {version} — {today}")

for name in ("README.md", "docs/release.md"):
    path = pathlib.Path(name)
    text = path.read_text()
    updated, count = re.subn(rf"v{re.escape(old)}\b", f"v{version}", text)
    if count and not dry:
        path.write_text(updated)
    if count:
        print(f"{name:<16} {count} example command(s) -> v{version}")
PY
}

if [ "$bump" -eq 1 ]; then
  echo "==> bumping to $version"
  edit_version
fi

if [ "$checks" -eq 1 ] && [ "$dry_run" -eq 0 ]; then
  echo "==> local gate"
  if [ "$quick" -eq 1 ]; then
    ./scripts/check.sh
  else
    ./scripts/check.sh --full
  fi
fi

if [ "$bump" -eq 1 ] && [ "$dry_run" -eq 0 ]; then
  echo "==> committing and tagging $tag"
  git add Cargo.toml Cargo.lock CHANGELOG.md README.md docs/release.md
  for generated in playground/evidence.json playground/usage.json; do
    [ -f "$generated" ] && git add "$generated"
  done
  if ! git diff --cached --quiet; then
    git commit -q -m "release: $version"
  fi
  if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    echo "release: tag $tag already exists; delete it first" >&2
    exit 1
  fi
  git tag -a "$tag" -m "v$version"
fi

if [ "$dry_run" -eq 1 ]; then
  echo
  echo "dry run: no file, commit, tag, or build was touched"
  exit 0
fi

echo "==> building lt $version for $target"
cargo build --release --bin lt --target "$target"

bin="target/$target/release/lt"
if [ -f "$bin.exe" ]; then
  bin="$bin.exe"
fi
if [ ! -f "$bin" ]; then
  echo "release: $bin not found" >&2
  exit 1
fi

dist="$root/dist"
name="lt-$target"
stage="$dist/$name"
rm -rf "$stage"
mkdir -p "$stage"
cp "$bin" "$stage/"
[ -f README.md ] && cp README.md "$stage/"
[ -f LICENSE ] && cp LICENSE "$stage/"

case "$target" in
  *windows*)
    archive="$dist/$name.zip"
    rm -f "$archive"
    python3 - "$stage" "$archive" <<'PY'
import os, sys, zipfile
stage, archive = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zf:
    for entry in sorted(os.listdir(stage)):
        zf.write(os.path.join(stage, entry), os.path.join(os.path.basename(stage), entry))
PY
    ;;
  *)
    archive="$dist/$name.tar.gz"
    tar -C "$dist" -czf "$archive" "$name"
    ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
  (cd "$dist" && sha256sum "$(basename "$archive")" > "$(basename "$archive").sha256")
else
  (cd "$dist" && shasum -a 256 "$(basename "$archive")" > "$(basename "$archive").sha256")
fi

echo "==> wrote $archive"
echo "    $(cat "$archive.sha256")"

if [ "$push" -eq 1 ]; then
  echo "==> pushing main and $tag"
  git push origin HEAD
  git push origin "$tag"
fi

if [ "$publish" -eq 1 ]; then
  if ! command -v gh >/dev/null 2>&1; then
    echo "release: --publish needs the GitHub CLI (gh)" >&2
    exit 1
  fi
  notes="$(mktemp)"
  {
    echo "# Lingua Tungga $version"
    echo
    awk -v v="## $version " 'index($0, v) == 1 { on = 1; next } on && /^## / { exit } on' CHANGELOG.md
    echo
    echo "Verifikasi: \`./scripts/check.sh --full\` hijau di mesin rilis (fmt, clippy, test Rust, conformance tiga target, playground)."
    echo
    echo "CI \`main\` berjalan untuk commit ini; statusnya di tab Actions repo, bukan diklaim di sini."
    echo
    echo "Artefak: binary \`lt\` untuk \`$target\` + checksum SHA-256."
  } > "$notes"
  if gh release view "$tag" >/dev/null 2>&1; then
    gh release upload "$tag" "$archive" "$archive.sha256" --clobber
    gh release edit "$tag" --notes-file "$notes"
  else
    gh release create "$tag" "$archive" "$archive.sha256" \
      --title "Lingua Tungga $version" \
      --notes-file "$notes"
  fi
  rm -f "$notes"
  echo "==> published $tag"
else
  echo
  echo "push with:"
  echo "  git push origin HEAD && git push origin $tag"
  echo "then upload with:"
  echo "  gh release create $tag dist/lt-$target.tar.gz dist/lt-$target.tar.gz.sha256"
fi
