# LT import v3 — Ledger Keputusan

> **Status: berlaku** (0.7.0, unreleased). Desain ini sudah diimplementasikan.
> Dokumen ini adalah sumber kebenaran untuk desain import. Amandemen terkait sudah
> masuk ke [`spec.md`](./spec.md) (§1, §6.1, §13, §15, §16) dan
> [`grammar.ebnf`](./grammar.ebnf). [`package-manager.md`](./package-manager.md)
> adalah ringkasan operasional. Implementasi fase 0–5 sudah mendarat; lihat
> [`CHANGELOG.md`](../CHANGELOG.md).

Yang berubah dalam satu kalimat: **identitas package pindah dari nama global ke
`(dependency, path)`, dependency eksternal pindah ke manifest, dan lock menjadi
read-only saat build.**

---

## 1. Masalah yang diselesaikan

Desain v2 sehat untuk satu proyek kecil, tetapi punya plafon:

- Nama package unik **per build**, sehingga dua dependency yang sama-sama punya
  `package user` tidak bisa hidup bersama. Alias tidak menolong karena loader
  menolak sebelum alias dibaca.
- Path file adalah API publik. Memindahkan file memecah semua import.
- Tidak ada manifest. Versi = URL mentah di baris import; tidak ada graf
  dependency, update per-dependency, atau mode frozen untuk CI.
- `lt build` dan `lt check` menulis `lt.lock` secara diam-diam.
- File multi-package berbagi satu daftar import, dan meng-import satu package
  tetap memuat serta meng-emit semua package di file itu.
- Import yang tidak dipakai tidak pernah dilaporkan.

Yang **tidak** diubah karena sudah benar: qualifier wajib, `export`
per-deklarasi, penolakan dot/blank import, penolakan import cycle, dan pemetaan
satu package ke satu modul host.

---

## 2. Keputusan

| # | Keputusan | Alasan |
|---|---|---|
| 2.1 | Identitas package = `(dependency root, path file)`. Nama package unik **per dependency**, bukan per build. | Menghapus dinding scaling; dua library boleh punya nama package yang sama. |
| 2.2 | Dua dependency boleh sama-sama mendeklarasikan `package user`. Jika keduanya di-import ke file yang sama, keduanya wajib di-alias berbeda; error hanya saat binding bentrok. | Alias baru berguna setelah keunikan global dilepas. Model ini sama dengan Go. |
| 2.3 | Satu file berisi **tepat satu** `package`. Multi-package per file dihapus. | Import menjadi package-scoped, loader hanya memuat yang dirujuk, dan package = file = modul output. |
| 2.4 | Nama file bebas; nama package ditulis di import dan diverifikasi terhadap file target. Nama modul output = direktori + nama package. | Playground dan conformance memakai path case yang berbeda dari nama package; memaksa stem = nama akan memecah konvensi itu tanpa manfaat semantik. |
| 2.5 | Specifier **tanpa ekstensi**. Lokal: `./wallet/money`. Eksternal: `acme/wallet/money`, segmen pertama = kunci manifest. | Unit import adalah package, bukan file. Resolusi tunggal: `<path>.lt`. |
| 2.6 | Dependency eksternal hanya dideklarasikan di `lt.toml`. Import lokal tetap relatif dan tidak butuh manifest. | Tempat tunggal untuk versi, source, dan edge dependency. |
| 2.7 | Manifest v1 hanya berisi `[dependencies]`. `[package]`, workspace, dan metadata publishing ditunda. | Metadata yang belum dipakai siapa pun lebih baik tidak dikarang. |
| 2.8 | Source v1: **git** (`https`/`ssh`) dan **path** lokal. Tidak ada registry. | Menutup kebutuhan ekosistem awal tanpa membangun server, auth, dan publishing. |
| 2.9 | Versi ditulis sebagai range semver, tag eksak, atau commit 40-hex. Branch ditolak. Lock selalu mengunci commit. | Reproducibility tanpa memaksa setiap konsumen menaikkan versi manual saat diamond dependency. |
| 2.10 | Resolusi **transitif**, **satu versi per source** per build: versi tertinggi yang memenuhi semua range. Range yang tidak bisa didamaikan = error. | Model yang bisa dijelaskan; multi-version membelah identitas tipe dan ukuran output. |
| 2.11 | `lt build` dan `lt check` **tidak pernah menulis lock**. Dependency yang belum terkunci = error yang menyuruh `lt update`. | Lock hanya bermakna jika build tidak bisa mengubahnya diam-diam. |
| 2.12 | `lt.lock` adalah graf resolusi berversi format: source kanonik, commit, root, sha256 per file, dan edge requirement. Identitas entri = `(source, commit)`, bukan isi. | Cukup untuk update per-dependency, penjelasan konflik, dan integritas transport. |
| 2.13 | Path dependency tidak dipin commit — selalu live — tetapi dependency transitifnya tetap masuk lock. | Source lokal adalah bagian dari proyek, bukan artefak yang diunduh. |
| 2.14 | Import yang tidak dipakai = **compile error**, dengan autofix. Definisi: minimal satu binding dari entri import itu dirujuk. | Import mati adalah dependency yang tidak seharusnya ikut di-resolve. |
| 2.15 | Re-export eksplisit per nama: `export import money { Price as P } "./wallet/money"`. Wajib daftar item; wildcard dan bentuk tanpa daftar ditolak. Qualifier tetap terikat lokal, tetapi tidak di-re-export. | Façade yang stabil tanpa menghidupkan namespace bertingkat atau `from`. |
| 2.16 | Re-export adalah **alias nama, bukan tipe baru**. `facade.P` dan `money.Price` adalah tipe nominal yang sama. | Dua tipe identik yang tidak saling assign adalah bug desain, bukan fitur. |
| 2.17 | Output dependency memakai prefix `_deps`: `src/_deps/<key>/<path>.ts`, `gen/_deps/<key>/<path>/<package>.go`. `_deps` dicadangkan di root source. | Namespace stabil, tanpa tabrakan dengan package lokal. |
| 2.18 | Transport: git `https`/`ssh`, file mentah `https`, `http://` hanya `localhost`. Auth lewat git credential / `GITHUB_TOKEN`. Tanpa signature kustom di v1. | Konsisten dengan klaim reproducible; signature adalah proyek tersendiri. |
| 2.19 | `vendor/` opsional dan boleh di-commit. Urutan sumber: vendor → cache → fetch commit terkunci. `--offline` melarang jaringan. Path dependency tidak divendor. | Offline-first tanpa menambah cara baru untuk mengubah versi. |
| 2.20 | Perintah v1: `lt add`, `lt remove`, `lt update <key>`/`--all`, `lt vendor`, `lt migrate`. Tidak ada `lt install`. | Satu tempat eksplisit untuk menulis lock. |
| 2.21 | `lt build` tetap entry-based; package lokal yang tidak terjangkau tidak di-emit. | Determinisme dan output minimal. |
| 2.22 | `lt migrate` menangani perubahan mekanis dan menolak kasus ambigu. Dry-run default; `--write` menerapkan. | Perubahan file harus dilihat manusia sebelum ditulis. |
| 2.23 | Batasan Go tetap keras: satu package per direktori output, tanpa import cycle, nama package valid di Go. | Go adalah target kelas satu; graf import yang tidak bisa di-emit ke Go tidak boleh lolos. |
| 2.24 | Yang ditunda: registry, publishing, multi-version per source, workspace, signature. | Menjaga v1 bisa dikirim dan diuji. |

---

## 3. Sintaks

```lt
// src/app.lt
package app

// lokal, tanpa ekstensi
import money { Price, format } "./wallet/money"
import money as cash { Price as P } "../shared/money"

// eksternal: segmen pertama adalah kunci di lt.toml
import post "acme/blog/post"

// grup tetap boleh; satu entri per baris, tanpa koma
import (
  money { Price } "./wallet/money"
  post  "acme/blog/post"
)

// façade: hanya item di dalam { … } yang masuk API package ini
export import money { Price as P } "./wallet/money"
```

Aturan sintaks:

- `import` selalu di awal file, sebelum blok `package`.
- `export import` hanya sah sebagai entri tunggal, bukan di dalam grup.
- `export import` wajib memiliki daftar item yang tidak kosong.
- Qualifier (`money`) tetap terikat setelah destructuring maupun `export import`,
  tetapi qualifier tidak ikut di-re-export.
- Dot import, blank import, dan `from` tetap ditolak dengan pesan khusus.
- Daftar item kosong `{}` dan grup import kosong `()` tetap error.

---

## 4. Semantik

### 4.1 Root proyek dan resolusi

1. Root proyek = ancestor terdekat dari entry yang memiliki `lt.toml`. Tanpa
   `lt.toml`, proyek hanya boleh memakai import lokal.
2. Specifier yang dimulai `./` atau `../` diselesaikan relatif ke file yang
   meng-import: `<specifier>.lt`. Tidak ada directory import dan tidak ada file
   index.
3. Specifier lain diperlakukan sebagai `<key>/<path>`: `key` harus ada di
   `[dependencies]`. File target = `<checkout>/<root>/<path>.lt`.
4. Setiap file yang dimuat harus mendeklarasikan tepat satu package. Nama file
   bebas; nama package yang menentukan identitas dan nama modul output.
5. Nama package harus unik di dalam satu dependency. Dua dependency berbeda
   boleh memakai nama yang sama.
6. Import cycle dideteksi pada graf file/package, dengan pesan yang menampilkan
   rantai siklus.

### 4.2 Import dan alias

- `import money "./wallet/money"` mengikat qualifier `money`.
- `import money { Price, format } "./wallet/money"` mengikat qualifier `money`
  **dan** nama `Price`/`format` tanpa qualifier.
- `import money as cash { Price as P } "./wallet/money"` mengikat `cash` dan `P`.
- Nama import tidak boleh menimpa deklarasi lokal atau nama import lain.
- Jika dua package bernama sama dari dua dependency di-import ke file yang sama,
  keduanya wajib memakai alias yang berbeda. Error hanya muncul saat binding
  bentrok, bukan saat deklarasi package dibaca.
- Memakai tipe/fungsi dari package yang tidak di-import tetap compile error;
  tidak ada resolusi implisit.

### 4.3 Unused import

- Sebuah entri import dianggap dipakai bila minimal satu binding-nya dirujuk,
  termasuk di posisi tipe, di dalam string template, dan di `export import`.
- `export import` selalu dianggap dipakai karena merupakan bagian dari API.
- Entri yang tidak dipakai = compile error. Autofix menghapus entri itu; jika
  entri tersebut satu-satunya isi grup, grup ikut dihapus.
- v1 tidak memeriksa item destructuring yang tidak dipakai selama entri
  import-nya dipakai.

### 4.4 Re-export

- `export import money { Price as P } "./wallet/money"` menambahkan `P` ke tabel
  export package ini. Konsumen dapat menulis
  `import facade { P } "./facade"` atau `import facade "./facade"` lalu
  `facade.P`.
- Nama yang di-re-export harus bagian dari API package asal: deklarasi ber-`export` atau
  hasil re-export eksplisit dari package itu. Nama privat = error.
- Re-export boleh di-alias; konflik dengan deklarasi lokal atau hasil re-export
  lain = error.
- Re-export tidak membuat tipe baru. Identitas nominal tetap package asal, dan
  emitter merujuk modul asal, bukan package façade.
- Re-export tidak menular secara implisit: package A hanya mengekspos nama yang
  secara eksplisit ia re-export.
- Karena import cycle dilarang, graf re-export tidak bisa melingkar.

### 4.5 Versi dan konflik

- Manifest menulis range semver, tag eksak, atau commit 40-hex. Tag `v1.2.0`
  dinormalisasi menjadi `1.2.0`; tag non-semver hanya sah sebagai versi eksak.
- Operator range v1: `^`, `~`, `=`/eksak, dan `*`. Operator perbandingan lain
  belum didukung dan ditolak sebagai versi/tag eksak yang tidak ditemukan.
- Resolver membaca manifest setiap dependency, mengumpulkan semua requirement,
  lalu memilih versi tertinggi yang memenuhi semuanya.
- Jika tidak ada versi yang memenuhi semua range, build gagal dan menampilkan
  setiap parent beserta range-nya.
- Satu source hanya punya satu versi per build. Tidak ada pemilihan versi
  berdampingan di v1.
- Lock menyimpan commit hasil pilihan; build tidak pernah memilih ulang versi.

### 4.6 Lock read-only

- `lt build`/`lt check` memverifikasi bahwa lock memenuhi manifest saat ini.
  Lock yang hilang, tidak lengkap, atau tidak memenuhi range = error dengan
  perintah perbaikan (`lt update <key>` atau `lt update --all`).
- `lt update <key>` me-resolve ulang key itu dan closure-nya. Jika perubahan
  menyentuh dependency bersama, entri lain ikut diperbarui dan dilaporkan.
- `lt update --all` me-resolve ulang seluruh graf.
- `lt add` menulis manifest dan lock; `lt remove` menghapus manifest lalu
  memangkas lock yang tidak lagi terjangkau.

---

## 5. Manifest

```toml
# lt.toml
[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2", root = "." }
utils = { path = "../utils" }
```

- Key dependency mengikuti `[a-z][a-z0-9_]*` dan menjadi segmen pertama
  specifier eksternal.
- `git` + `version` (wajib) atau `path` (wajib); keduanya tidak boleh muncul
  bersamaan.
- `root` opsional, default `"."`: subdirektori di dalam checkout yang menjadi
  package root dependency. Direktori itu harus memuat `lt.toml` dependency.
- Tidak ada `[package]`, workspace, atau field publishing di v1.
- Manifest ditulis tangan atau lewat `lt add`; `lt fmt` tidak menyentuhnya di
  v1.

---

## 6. Lock

Sketsa format (bukan kontrak byte-final; yang dikunci adalah isinya):

```toml
version = 1

[[root]]
key = "acme"
source = "git+https://github.com/acme/lt-lib"

[[package]]
source = "git+https://github.com/acme/lt-lib"
commit = "0123456789abcdef0123456789abcdef01234567"
root = "."

[[package.files]]
path = "wallet/money.lt"
sha256 = "…"

[[package.dependencies]]
key = "utils"
source = "git+https://github.com/acme/lt-utils"
commit = "89abcdef0123456789abcdef0123456789abcdef"
requirement = "^2.0"
```

- `source` adalah URL kanonik yang sudah dinormalisasi (host, path, tanpa
  `.git`, tanpa trailing slash). Bentuk `ssh` dan `https` dari repo yang sama
  dinormalisasi ke identitas yang sama.
- `commit` selalu 40-hex untuk git. Path dependency tetap punya entri (tanpa
  `commit`, source `path+…` relatif ke root proyek) agar edge dan prunes tetap
  bisa dilacak; isinya selalu live dan tidak diverifikasi dari lock.
- `files` mencatat setiap file yang benar-benar dimuat, beserta sha256 isinya.
- `dependencies` mencatat edge requirement, sehingga konflik bisa dijelaskan
  dan update per-key tahu apa yang berubah.
- `version` adalah versi format lock. Lock lama tanpa `version` = error yang
  menyuruh `lt update --all`.

---

## 7. Output

| Asal | TypeScript | Python | Go |
|---|---|---|---|
| Lokal | `src/<dir>/<package>.ts` | `gen/<dir>/<package>.py` | `gen/<dir>/<package>/<package>.go` |
| Dependency | `src/_deps/<key>/<dir>/<package>.ts` | `gen/_deps/<key>/<dir>/<package>.py` | `gen/_deps/<key>/<dir>/<package>/<package>.go` |

Path di atas relatif terhadap direktori output target (`out/ts`, `out/py`,
`out/go`), mengikuti konvensi emitter yang ada.

- `_deps` dicadangkan di root source; proyek tidak boleh memiliki direktori
  bernama `_deps` yang berisi source lokal.
- Test dan usage hanya di-emit untuk package milik proyek root, bukan untuk
  package dependency.
- Runtime tetap satu file per paket output; modul dependency meng-import runtime
  dengan path relatif yang dihitung emitter.
- Identitas tipe tetap nominal per module; path output tidak mengubah identitas.
- Nama file sumber bebas; modul output memakai direktori file + nama package.

---

## 8. Perintah

```sh
lt add acme --git https://github.com/acme/lt-lib --version "^1.2"
lt add utils --path ../utils
lt remove acme
lt update acme
lt update --all
lt vendor
lt build -t ts src/app.lt
lt check src/
lt migrate [--write]
```

- `build`/`check`/`test`/`vendor` menerima `--offline`; `build`/`check` read-only terhadap lock dan manifest.
- `vendor` menyalin pohon source terkunci dari cache (atau fetch commit
  terkunci) ke `vendor/`; `--offline` melarang jaringan.
- `migrate` dry-run default; `--write` menerapkan.

---

## 9. Migrasi

`lt migrate` menangani:

1. Menghapus `.lt` dari setiap specifier lokal.
2. Memindahkan import URL menjadi entri `[dependencies]`. Key diturunkan dari
   nama repo; path di dalam repo menjadi bagian specifier.
3. Memecah file multi-package menjadi satu file per package, menyalin hanya
   import yang benar-benar dipakai tiap package.
4. Tidak mengganti nama file: nama file bebas dan nama package tetap dipertahankan.

Ia **menolak** dan berhenti dengan pesan jelas bila:

- Ada dua URL/ref berbeda dari source yang sama (melanggar satu versi per
  source).
- Key dependency yang sudah dipakai source lain = error; pilih key lain secara manual.
- Nama file hasil pemecahan sudah dipakai package lain.
- Sebuah import tidak bisa dipetakan ke path di dalam repo (mis. URL non-git).

Dry-run mencetak rencana per file; `--write` baru menulis. Setelah migrasi,
pengguna menjalankan `lt update --all` untuk menulis lock baru.

Repo ini sendiri memiliki ~8 situs import dan nol file multi-package, sehingga
migrasinya kecil. Nama file tidak perlu diubah karena nama file tidak harus sama
dengan nama package.

---

## 10. Rencana implementasi

| Fase | Isi | Crate |
|---|---|---|
| 0 | Dokumen ini, amandemen spec/grammar, catatan rilis breaking | `docs/` |
| 1 | Satu package per file, specifier tanpa ekstensi, `export import`, unused import, keunikan per dependency | `lt-syntax`, `lt-hir`, `lt-lsp` |
| 2 | `lt.toml`, resolver git/path + semver + transitive, lock graph, build/check read-only | `lt-pkg`, `lt-hir`, `lt-cli` |
| 3 | Output `_deps`, filter test/usage, path runtime | `lt-ir`, `lt-emit-*` |
| 4 | `lt add/remove/update/vendor/migrate`, pesan error, LSP manifest-aware | `lt-cli`, `lt-lsp` |
| 5 | Conformance baru, contoh, docs, CI | `tests/`, `examples/`, `docs/` |

Fase 1 sengaja tidak bergantung pada resolver: perubahan bahasa bisa mendarat
dan diuji dengan import lokal saja sebelum `lt-pkg` dibongkar.

---

## 11. Non-goals v1

Registry dan publishing, multi-version per source, workspace, multi-package per
file, signature kustom, dan `[package]` di manifest. Konsekuensi yang diterima:
package besar harus dipecah menjadi beberapa package atau memakai façade
re-export, dan resolver bergantung pada binary `git` (bukan library Git).

---

## 12. Catatan implementasi

- Resolver git memakai CLI `git` di v1 (`ls-remote`, fetch, checkout); semver
  memakai crate `semver`. Keduanya bisa diganti tanpa mengubah manifest/lock.
- Tipe `ModuleId` tetap per package; yang berubah adalah kunci loader dan
  validasi keunikan.
- Checker harus memperluas tabel export dengan hasil re-export sebelum
  memvalidasi import item, tetapi `TypeName.module` tetap menunjuk package asal.
- Emitter menghitung path relatif dari nama output; prefix `_deps` cukup
  ditambahkan di satu tempat (perhitungan nama modul), bukan di setiap emitter.
- `lt check` dengan beberapa entry hanya sah bila semuanya berada di bawah root
  proyek yang sama.
