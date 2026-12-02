# Skill agent

Skill agent yang dipakai saat mengerjakan repo ini. Skill tinggal di
`~/.agents/skills/` (level pengguna), **bukan** di repo: tidak ikut di-build,
tidak memengaruhi compiler, dan tidak dibutuhkan untuk memakai Lingua Tungga.

Dicatat di sini supaya orang berikutnya (atau sesi berikutnya) tahu apa yang
tersedia, model apa yang dipakai, dan apa yang sengaja tidak dipasang.

## Yang dipasang

| Skill | Pemicu | Isi |
|---|---|---|
| `sol-loop` | "sol loop" | Review **perubahan** dalam loop terbatas (3 ronde, maksimal 5) oleh satu reviewer murah, dengan ledger temuan `blocker`/`should`/`nit`. |
| `code-audit` | "audit kode" | Audit **kode yang sudah ada** (tanpa diff), satu unit per sesi, reviewer murah yang sama dengan `sol-loop`. Hasilnya ditulis ke `docs/audit/<YYYY-MM>.md`. |
| `file-pr` | "file a PR" | Membuka PR yang ringkas: masalah lebih dulu, bukan inventaris perubahan. |
| `babysit-pr` | "babysit" | Menunggu CI dan review sebuah PR, lalu memperbaiki temuan yang nyata. |
| `leaving-pr-comments` | otomatis | Memformat komentar yang ditinggalkan agent atas nama Anda. |
| `takeover` | "takeover …" | Mengambil alih PR, branch, atau thread agent lain tanpa menghapus kredit penulis aslinya. |
| `modernize` | "modernize" | Membawa PR/branch lama tetap relevan: rebase, cek apakah idenya masih dibutuhkan, lalu `MODERNIZE` / `REWORK` / `CLOSE`. |
| `research` | permintaan riset | Meneliti satu topik ke sumber primer dan menyimpan hasilnya sebagai Markdown di repo. |
| `grilling`, `grill-me` | "grill me" | Wawancara berulang untuk menguji rencana atau keputusan sebelum dikerjakan. |
| `karpathy-guidelines` | menulis/mereview kode | Aturan perilaku agar perubahan kecil, asumsi terbuka, dan kriteria sukses jelas. |
| `ponytail` | "ponytail", "be lazy" | Mode senior-dev malas: perubahan terkecil yang menyelesaikan tugas. |
| `agent-browser` | otomasi web | Menjalankan browser untuk menguji aplikasi web, mengambil tangkapan layar, atau memeriksa halaman. |

## Kebijakan model

Pekerjaan reviewer — `sol-loop` dan `code-audit` — memakai langganan
**`opencode-go`** dengan model murah: bukan model gratis, bukan model unggulan.

| Urutan | Model | USD per 1 juta token (in/out) |
|---|---|---|
| Utama | `opencode-go/deepseek-v4.1-flash` | 0.15 / 0.60 |
| Fallback 1 | `opencode-go/mimo-v2.6-flash` | 0.14 / 0.28 |
| Fallback 2 | `opencode-go/qwen3.8-flash` | 0.15 / 0.47 |

Aturannya:

- Reviewer dijalankan sebagai subagent **read-only**; ia tidak boleh mengedit,
  commit, push, atau memulai subagent lain.
- Jangan memakai model `-free`, varian contributor/alpha, atau model unggulan
  (Kimi K3, Grok, Gemini Argon, Claude Opus). Kalau ketiga model di atas tidak
  bisa jalan, laporkan blokirnya — jangan naik ke model mahal tanpa izin.
- Skill tidak pernah mengubah model sesi utama.
- Model-model ini murah tapi **tidak gratis**, jadi batas ronde (3, maksimal 5)
  membatasi biaya sekaligus waktu dan noise.

## Alur kerja: semua perubahan lewat PR

`main` menerima perubahan hanya lewat pull request.

| Langkah | Aturan |
|---|---|
| Branch | `feat/…`, `fix/…`, `docs/…`, `chore/…` — pendek, satu tujuan. |
| Judul PR | Gaya commit: `area: kalimat`, mis. `hir: reject embed widening where the lowerer cannot project`. Judul menjadi pesan commit saat squash. |
| Gate lokal | `./scripts/check.sh` untuk perubahan kode. Perubahan `*.md` saja boleh melewatinya, dan sebutkan itu di deskripsi PR. |
| Merge | Squash merge, branch dihapus otomatis. `main` tetap linier. |
| Check wajib | `build lt`, `rust (ubuntu)`, `actionlint`. Conformance dan job macOS/Windows tetap berjalan tetapi **tidak** memblokir merge. |
| Rilis | Dua fase, lihat `docs/release.md`: `release.sh vX.Y.Z` membuka PR bump, `release.sh vX.Y.Z --finish` membuat tag dan mengunggah artefak setelah PR itu merge. |

Karena semua PR menjalankan minimal satu job, `ci.yml` sengaja tidak memakai
`paths-ignore`: PR dokumentasi yang tidak memicu job apa pun akan menggantung di
status "Expected" selamanya.

## Pemakaian yang disarankan

- **Sebelum merge**: `sol loop` pada diff PR, terutama untuk perubahan
  compiler/emitter/LSP.
- **Saat tidak ada diff tapi ingin yakin**: `audit kode` pada satu unit dari
  `docs/audit/README.md`; urutannya sudah disusun menurut risiko.
- **Saat ada kerja paralel**: `takeover` ketika thread lain sudah memulai sesuatu
  yang harus diselesaikan di sini.
- **Saat branch/PR tertinggal**: `modernize` sebelum mengerjakan ulang apa pun.

## Yang sengaja tidak dipasang

| Skill | Alasan |
|---|---|
| `council` | Butuh tiga provider berbeda (Claude, GPT, Gemini); bertentangan dengan keputusan "satu langganan `opencode-go` saja". |
| `full-send`, `full-stop` | Memberi agent izin merge otonom dan menjalankan test yang biasanya butuh persetujuan. Repo ini belum punya review wajib yang bisa menahan kesalahan. |

## Thread paralel

Repo ini pernah dikerjakan beberapa sesi/thread sekaligus. Aturannya:

- Sebelum commit, jalankan `git status --short` dan `git log --oneline -5`.
  Commit hanya berkas yang **Anda** buat atau ubah di sesi ini.
- Perubahan di working tree yang bukan milik Anda: jangan di-commit, jangan
  di-stash, jangan di-discard. Laporkan dan biarkan pemiliknya menangani.
- Jangan `push --force` ke `main`. Rebase hanya di branch sendiri, dengan
  `--force-with-lease` terhadap head yang Anda amati.
- Satu PR per perubahan. Jangan menumpuk beberapa tujuan di satu branch.
- Kalau muncul tag atau rilis yang tidak Anda buat, periksa
  `git ls-remote --tags origin` dan `gh release view <tag>` sebelum
  mempublikasikan apa pun — tag lokal belum tentu sudah di-push.

## Perawatan

- Sumber asli: <https://github.com/t3dotgg/tstack/tree/main/skills>
- Berkasnya di `~/.agents/skills/<nama>/SKILL.md`. Sesi baru memuatnya otomatis;
  tidak perlu restart apa pun selain memulai sesi.
- Adaptasi yang dilakukan saat memasang: `sol-loop` dan `code-audit` memakai tiga
  model murah `opencode-go` di atas (bukan GPT Sol); `code-audit` tidak ada di
  tstack dan ditulis untuk repo ini; `file-pr`/`babysit-pr` disesuaikan dengan
  check wajib dan alur squash di sini.
- Tanggal pemasangan: 2026-12-02. `file-pr`, `babysit-pr`,
  `leaving-pr-comments`, dan `code-audit` ditambahkan saat repo beralih ke alur
  PR pada tanggal yang sama.
