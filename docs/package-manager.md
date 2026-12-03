# Package manager

Desain dan perilaku lengkap ada di [`import-v3.md`](import-v3.md). Ringkasan:

- Dependency eksternal dideklarasikan di `lt.toml` (`[dependencies]`), bukan di
  baris import. Import memakai `<key>/<path>`.
- Source v1: git (`https`/`ssh`) dan path lokal. Tidak ada registry.
- Versi: range semver, tag eksak, atau commit 40-hex. Resolusi transitif dengan
  satu versi per source.
- `lt.lock` adalah graf resolusi: source, commit, root, sha256 per file, dan edge
  requirement. Build/check read-only; hanya `lt add`/`lt update` menulis lock.
- Cache: `$XDG_CACHE_HOME/lt` atau `~/.cache/lt`; `LT_CACHE_DIR` menimpanya.
  `lt vendor` menyalin source terkunci ke `vendor/` untuk build offline.
- Perintah: `lt add`, `lt remove`, `lt update <key>|--all`, `lt vendor`.
