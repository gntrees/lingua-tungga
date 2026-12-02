# Audit kode

`sol-loop` me-review **perubahan**. Dokumen ini mengatur kebalikannya: membaca
kode yang **sudah** ada, tanpa diff, untuk mencari bug laten. Skill `code-audit`
membaca urutan unit di bawah ini dan mengerjakan satu unit per sesi.

Audit **bukan** pengganti `./scripts/check.sh` atau conformance. Ia membaca kode,
bukan menjalankan test. Audit yang bersih bukan bukti bahwa kodenya benar.

## Aturan

- Satu unit per sesi. Jangan gabungkan dua crate dalam satu putaran reviewer.
- Jalankan check unit itu dulu (`cargo test -p <crate>`). Kalau sudah merah,
  laporkan itu — unit merah bukan bahan audit.
- Reviewer read-only, satu model murah `opencode-go`, batas 3 ronde per unit
  (5 hanya untuk keamanan, kehilangan data, atau konkurensi).
- Temuan `blocker` dibuktikan dulu (test kecil atau berkas `.lt`), baru dicatat.
- Perbaikan adalah perubahan biasa: branch sendiri, PR sendiri, dan `sol loop`
  bila diinginkan. Audit tidak memperbaiki kode di dalam sesinya.
- Hasil ditulis ke `docs/audit/<YYYY-MM>.md` lewat PR dokumentasi.

## Urutan unit

Urutannya menurut biaya kesalahan: bug di lapisan atas lolos ke tiga target
sekaligus, sedangkan lapisan bawah punya test paling padat.

| # | Unit | Path | ± LOC | Kenapa berisiko | Check |
|---|---|---|---|---|---|
| 1 | `lt-hir` | `crates/lt-hir/src/{check,loader,program,types}.rs` | 5,4k | HIR memutuskan apa yang boleh dikompilasi: subtyping `embed`, privasi, resolusi package, penamaan. Bug di sini menerima program yang salah atau menolak yang benar, dan tidak ada lapisan di atasnya yang bisa menangkapnya. | `cargo test -p lt-hir` |
| 2 | `lt-ir` | `crates/lt-ir/src/{lower,ir}.rs` | 2,4k | Jembatan HIR → IR: proyeksi field, widening `embed`, propagasi `?`. Kesalahan proyeksi muncul sebagai output yang salah, bukan error. | `cargo test -p lt-ir` |
| 3 | `lt-emit-go` | `crates/lt-emit-go/src/go.rs` | 2,1k | Runtime Go tidak punya nilai null yang sama dengan target lain; kesalahan pemetaan menghasilkan panic atau perbedaan perilaku antar target. | `cargo test -p lt-emit-go` |
| 4 | `lt-emit-py` | `crates/lt-emit-py/src/py.rs` | 1,7k | Emitter terbesar yang menghasilkan kode bertipe; golden test menutup bentuk umum, bukan kasus tepi. | `cargo test -p lt-emit-py` |
| 5 | `lt-emit-ts` | `crates/lt-emit-ts/src/ts.rs` | 1,6k | Target acuan: bug di sini sering dianggap "perilaku yang benar" oleh dua target lain. | `cargo test -p lt-emit-ts` |
| 6 | `lt-cli` | `crates/lt-cli/src/{lsp,main}.rs` | 2,4k | LSP memakai tabel referensi yang sama dengan checker; rename dan goto bisa menunjuk simbol yang salah tanpa error. `main.rs` menentukan nama berkas dan exit code. | `cargo test -p lt-cli` |
| 7 | `lt-syntax` | `crates/lt-syntax/src/{parser,lexer,format,ast}.rs` | 5,7k | Paling banyak test, tapi juga paling banyak kode; formatter harus bolak-balik stabil dan parser tidak boleh menerima program ambigu. | `cargo test -p lt-syntax` |
| 8 | `lt-pkg` | `crates/lt-pkg/src/lib.rs` | 0,4k | Lockfile dan cache: kesalahan di sini berarti build tidak reprodusibel, bukan error kompilasi. | `cargo test -p lt-pkg` |
| 9 | `lt-playground` | `crates/lt-playground/src/{lib,html}.rs` | 1,0k | Menjalankan compiler di WASM untuk halaman publik; batas memori dan escaping HTML adalah permukaan yang jarang diuji dari Rust. | `cargo test -p lt-playground` |

## Severity

| Label | Arti |
|---|---|
| `blocker` | Output salah, panic, atau kehilangan data untuk program `.lt` yang wajar ditulis orang. |
| `should` | Bug nyata yang akan ditemui pengguna di jalur tidak umum. |
| `nit` | Sisanya: gaya, kasus langka, biaya performa kecil, kompatibilitas tambahan. |

## Di luar cakupan

- Fitur yang `PLAN.md` §2 dan §9b sengaja tunda (`Ordering` di permukaan,
  builtin berkualifikasi, `enum Value` + `json`, codegen skema eksternal).
- Gaya penulisan dan penamaan.
- Optimasi performa mikro.
- Ketidakcocokan dokumen yang tidak menyangkut perilaku compiler — itu urusan
  PR dokumentasi biasa.

## Format laporan

Satu berkas per bulan, satu bagian per unit:

```
## lt-hir (2026-12-02, 2 rounds, deepseek-v4.1-flash)

| Id | Severity | Where | Finding | Status |
|---|---|---|---|---|
| S1 | should | `src/check.rs:412` | … | open |
```

Status: `open`, `fixed` (dengan nomor PR), atau `declined` (dengan alasan satu
baris). Jangan menulis ulang bagian unit lain saat menambahkan bagian baru.
