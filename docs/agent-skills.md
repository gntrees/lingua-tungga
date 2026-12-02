# Skill agent

Skill agent yang dipakai saat mengerjakan repo ini. Skill tinggal di
`~/.agents/skills/` (level pengguna), **bukan** di repo: tidak ikut di-build,
tidak memengaruhi compiler, dan tidak dibutuhkan untuk memakai Lingua Tungga.

Dicatat di sini supaya orang berikutnya (atau sesi berikutnya) tahu apa yang
tersedia, model apa yang dipakai, dan apa yang sengaja tidak dipasang.

## Yang dipasang

| Skill | Pemicu | Isi |
|---|---|---|
| `sol-loop` | "sol loop" | Review perubahan dalam loop terbatas (3 ronde, maksimal 5) oleh satu reviewer murah, dengan ledger temuan `blocker`/`should`/`nit` dan aturan berhenti yang jelas. |
| `takeover` | "takeover …" | Mengambil alih PR, branch, atau thread agent lain: membaca temuan review, memverifikasi ulang klaim, mempertahankan kredit penulis asli, lalu menyelesaikan tujuan aslinya. |
| `modernize` | "modernize" | Membawa PR/branch lama tetap relevan: rebase, cek apakah idenya masih dibutuhkan, dan memilih `MODERNIZE` / `REWORK` / `CLOSE` sebelum menyentuh branch. |

## Kebijakan model

Semua pekerjaan reviewer memakai langganan **`opencode-go`** dengan model murah —
bukan model gratis, bukan model unggulan:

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

## Pemakaian yang disarankan

- **Sebelum rilis**: `sol loop` pada diff yang akan dipotong, terutama untuk
  perubahan compiler/emitter/LSP.
- **Saat ada kerja paralel**: `takeover` ketika thread lain sudah memulai sesuatu
  yang harus diselesaikan di sini — misalnya port `.lt` di `sql-builder`.
- **Saat branch/PR tertinggal**: `modernize` sebelum mengerjakan ulang apa pun,
  supaya tidak me-rebase branch yang sebenarnya sudah tidak dibutuhkan.

## Yang sengaja tidak dipasang

| Skill | Alasan |
|---|---|
| `council` | Butuh tiga provider berbeda (Claude, GPT, Gemini); bertentangan dengan keputusan "satu langganan `opencode-go` saja". |
| `full-send`, `full-stop` | Memberi agent izin merge otonom dan menjalankan test yang biasanya butuh persetujuan. Repo ini belum punya branch protection yang bisa menahan kesalahan. |
| `file-pr`, `babysit-pr`, `leaving-pr-comments` | Alur kerja repo ini masih push langsung ke `main` tanpa PR. `takeover` menyebut penggantinya sampai alur PR dipakai. |

Kalau nanti repo beralih ke PR, tiga yang terakhir itu layak ditinjau ulang.

## Thread paralel

Repo ini pernah dikerjakan beberapa sesi/thread sekaligus. Aturannya:

- Sebelum commit, jalankan `git status --short` dan `git log --oneline -5`.
  Commit hanya berkas yang **Anda** buat atau ubah di sesi ini.
- Perubahan di working tree yang bukan milik Anda: jangan di-commit, jangan
  di-stash, jangan di-discard. Laporkan dan biarkan pemiliknya menangani.
- Jangan `push --force` ke `main`. Rebase hanya di branch sendiri, dengan
  `--force-with-lease` terhadap head yang Anda amati.
- Kalau muncul tag atau rilis yang tidak Anda buat, periksa
  `git ls-remote --tags origin` dan `gh release view <tag>` sebelum
  mempublikasikan apa pun — tag lokal belum tentu sudah di-push.

## Perawatan

- Sumber asli: <https://github.com/t3dotgg/tstack/tree/main/skills>
- Berkasnya di `~/.agents/skills/<nama>/SKILL.md`. Sesi baru memuatnya otomatis;
  tidak perlu restart apa pun selain memulai sesi.
- Adaptasi yang dilakukan saat memasang: `sol-loop` memakai tiga model murah
  `opencode-go` di atas (bukan GPT Sol), dan `takeover`/`modernize` tidak lagi
  merujuk ke `file-pr`/`babysit-pr`/`leaving-pr-comments` yang tidak dipasang.
- Tanggal pemasangan: 2026-12-02.
