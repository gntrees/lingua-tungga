# Rilis `lt`

Rilis dibangun **lokal**, bukan di CI. Alasannya:

- Build release `lt` di mesin sendiri selesai dalam hitungan detik sampai ~1,5
  menit (build penuh pertama), tanpa antrean runner.
- Tidak memakai menit Actions dan tidak bergantung pada kuota runner.
- Artefak yang diunggah persis yang kamu uji di mesin itu.

## Perintah

```sh
./scripts/release.sh v0.6.1              # bump, gate, commit, tag, build
./scripts/release.sh v0.6.1 --dry-run    # cetak rencana, tidak menyentuh apa pun
./scripts/release.sh v0.6.1 --publish    # + push main/tag dan unggah lewat gh
./scripts/release.sh v0.6.1 --quick      # gate tanpa --full (lebih cepat)
LT_TARGET=x86_64-pc-windows-msvc ./scripts/release.sh v0.6.1
```

Rilis butuh section `## Unreleased` di `CHANGELOG.md`; skrip yang memindahkannya menjadi
`## X.Y.Z — tanggal`, menaikkan versi di `Cargo.toml`, memperbarui contoh perintah di
`README.md` dan `docs/release.md`, menjalankan gate lokal, lalu commit dan membuat tag
annotated. `--no-bump` membangun pohon apa adanya, dan `--skip-checks` hanya untuk build
ulang artefak yang sudah lolos gate.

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
