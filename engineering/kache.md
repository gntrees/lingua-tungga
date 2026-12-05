# Kache (compiler cache)

This project uses [Kache](https://github.com/kunobi-ninja/kache) 2.3.1 as the
Rust compiler cache. All large data lives on the ADATA drive
(`/mnt/A29EE2F79EE2C341`), not on the home partition.

## Locations

| Item | Path |
|---|---|
| Binaries (`kache`, `kache-engine`, …) | `/mnt/A29EE2F79EE2C341/tools/kache/bin` |
| Store (blob cache) | `/mnt/A29EE2F79EE2C341/tools/kache/store` |
| Config | `/mnt/A29EE2F79EE2C341/tools/kache/config.toml` |
| Daemon log & state | `/mnt/A29EE2F79EE2C341/tools/kache/home/cache` |
| Daemon socket/runtime | `/run/user/1000/kache` (tmpfs, ephemeral) |

The config is selected by `KACHE_CONFIG`; `~/.config/kache/config.toml` is a symlink
to the file on ADATA, so manual `kache` commands also find it without the env var.
Other symlinks: `~/.cache/kache` and `~/.kache-ipc` → subfolders on ADATA.

The runtime dir is **not** placed on ADATA: NTFS/FUSE mounts report all directories
as `0777`, and Kache rejects a socket directory writable by other users.
The socket uses `XDG_RUNTIME_DIR`, which is genuinely ephemeral and private.

## How it works

`~/.cargo/config.toml` (the only file in home) contains:

```toml
[build]
rustc-wrapper = "/mnt/A29EE2F79EE2C341/tools/kache/bin/kache"

[env]
KACHE_CONFIG = "/mnt/A29EE2F79EE2C341/tools/kache/config.toml"
KACHE_RUNTIME_DIR = "/run/user/1000/kache"
HOST_CC = "/mnt/A29EE2F79EE2C341/tools/kache/bin/kache cc"
HOST_CXX = "/mnt/A29EE2F79EE2C341/tools/kache/bin/kache c++"
CC_KNOWN_WRAPPER_CUSTOM = "kache"
```

Cargo `[env]` is passed to the wrapper, so an ordinary `cargo build` automatically uses
the store on ADATA without exporting any variables. Shell rc, systemd services, and PATH
shims are **not** touched (the setup ran with `--no-shell --no-service`).

## Commands

The binaries are not on the global `PATH`. To use the Kache CLI:

```sh
export PATH=/mnt/A29EE2F79EE2C341/tools/kache/bin:$PATH
kache stats                 # hit rate, time saved, store size
kache stats --full          # per-crate report
kache explain <crate>       # why a unit missed
kache doctor --probe        # check compile + store + restore
```

`cargo build`, `cargo test`, and `cargo check` need no extra steps.

## Measured results (this project)

| Scenario | Time |
|---|---|
| Initial build without cache (after `cargo clean`) | 8.83 s |
| The same build after `cargo clean`, from cache | 0.99 s |
| Cumulative hit rate | ~61–75% |

This project is small, so the cache only starts to matter as the workspace grows. The numbers
above come from `kache stats`.

## Notes

- `kache doctor` gives one permanent warning: the store is on a FUSE filesystem
  (NTFS), which it considers not "host-local". We mitigate with
  `index_mode = "conservative"` (SQLite `synchronous=NORMAL`) and `local_only`.
  If `index.db` ever gets corrupted, move `cache.local_store` to ext4 and then
  run `kache gc`.
- Reflinks are not supported on NTFS; Kache uses hardlinks (already verified
  working on this mount).
- The cache is only active for Rust compilation (and C/C++ if `HOST_CC` is used
  by build scripts).

## Disabling / rolling back

Temporarily:

```sh
KACHE_DISABLED=1 cargo build
```

Permanently:

```sh
rm ~/.cargo/config.toml            # or restore from ~/.cargo/config.toml.pre-kache
rm ~/.config/kache/config.toml ~/.cache/kache ~/.kache-ipc
rm -rf /mnt/A29EE2F79EE2C341/tools/kache
```
