# Rilis `lt`

Rilis dibangun **lokal**, bukan di CI. Alasannya:

- Build release `lt` di mesin sendiri selesai dalam hitungan detik sampai ~1,5
  menit (build penuh pertama), tanpa antrean runner.
- Tidak memakai menit Actions dan tidak bergantung pada kuota runner.
- Artefak yang diunggah persis yang kamu uji di mesin itu.

## Perintah

```sh
./scripts/release.sh v0.7.1              # bump di branch, buka PR
./scripts/release.sh v0.7.1 --dry-run    # cetak rencana, tidak menyentuh apa pun
./scripts/release.sh v0.7.1 --finish     # setelah PR merge: tag, build, unggah
./scripts/release.sh v0.7.1 --finish --no-bump   # bangun ulang artefak untuk tag
./scripts/release.sh v0.7.1 --quick      # fase satu, gate tanpa --full
LT_TARGET=x86_64-pc-windows-msvc ./scripts/release.sh v0.7.1 --finish
```

## Dua fase

`main` menerima perubahan hanya lewat PR, jadi bump versi tidak bisa jadi push
langsung. Rilis dibagi dua:

1. **Fase satu** (tanpa flag) — dijalankan di `main` yang bersih dan sama dengan
   `origin/main`. Skrip memindahkan `## Unreleased` di `CHANGELOG.md` menjadi
   `## X.Y.Z — tanggal`, menaikkan versi di `Cargo.toml`, memperbarui contoh
   perintah di `README.md` dan `docs/release.md`, menjalankan gate lokal,
   commit di branch `chore/release-vX.Y.Z`, lalu membuka PR.
2. **Fase dua** (`--finish`) — dijalankan di `main` setelah PR itu merge. Skrip
   memastikan `Cargo.toml` sudah `X.Y.Z`, membuat tag annotated di commit merge,
   membangun artefak, push tag, lalu membuat atau memperbarui GitHub release.

`--no-bump` hanya berlaku di fase dua: ia melewati pengecekan versi dan membuat
ulang artefak untuk tag yang sudah ada. `--skip-checks` juga hanya untuk build
ulang; fase satu selalu menjalankan gate kecuali `--dry-run`.
`--publish` masih diterima sebagai alias lama untuk `--finish`.

Hasil di `dist/`:

```
lt-<target>.tar.gz          (Windows: lt-<target>.zip)
lt-<target>.tar.gz.sha256
```

Nama target mengikuti triple Rust, mis. `x86_64-unknown-linux-gnu`. Skrip
`scripts/install.sh` mencari nama yang sama, jadi tidak ada langkah tambahan.

`install.sh` juga menerima `LT_BASE_URL` untuk mirror atau server lokal, jadi
jalur unduh + checksum + pasang bisa diuji tanpa mempublikasikan apa pun:

```sh
cd dist && python3 -m http.server 8765 &
LT_BASE_URL=http://127.0.0.1:8765 LT_PREFIX=/tmp/lt-prefix \
  ./scripts/install.sh
```

## Batas cross-compile

| Target | Bisa dibangun di | Catatan |
|---|---|---|
| `x86_64-unknown-linux-gnu` | Linux mana pun | default di mesin pengembang |
| `aarch64-unknown-linux-gnu` | Linux + cross linker | butuh `gcc-aarch64-linux-gnu`; belum terbukti di CI |
| `x86_64-pc-windows-msvc` | Windows, atau Linux dengan `cargo-xwin`/mingw | tidak dicoba otomatis |
| `aarch64-apple-darwin`, `x86_64-apple-darwin` | macOS | SDK Apple tidak boleh didistribusikan, jadi wajib Mac |

Jadi "pindah sepenuhnya ke lokal" berarti **Linux dirilis dari mesinmu, macOS
harus dari Mac**. Kalau tidak ada Mac, `.github/workflows/release.yml` bisa
dijalankan manual (`workflow_dispatch`) untuk target Apple; workflow itu tidak
lagi berjalan otomatis pada tag.

## Kalau butuh aarch64 Linux

Butuh toolchain lintas yang deterministik. Dua opsi yang sudah umum:

- `cargo-zigbuild` + `zig` (`pip install ziglang`), lalu
  `cargo zigbuild --target aarch64-unknown-linux-gnu`, atau
- `cross` (butuh Docker).

Selama itu belum dipasang, rilis aarch64 Linux sengaja dilewati dan
`scripts/install.sh` memberi pesan jelas di arsitektur tersebut.
