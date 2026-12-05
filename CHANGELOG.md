# Changelog

## 0.7.2 — 2026-12-05

### Added

- **`lt init`**: membuat project LT baru di direktori saat ini atau direktori bernama —
  `lt.toml`, `src/<package>.lt`, dan `.gitignore`. Nama package diturunkan dari nama direktori
  dan dinormalisasi ke `lowercase_snake_case`; `--name` menimpanya, `--force` menimpa file
  yang sudah ada.

### Fixed

- **Capture lambda di guard tidak bocor ke arm berikutnya**: guard dilower sebelum body arm
  dan snapshot capture-nya diangkat ke depan `match`. Sebelumnya guard memakai nama yang baru
  dideklarasikan di arm berikutnya, sehingga TypeScript melempar `ReferenceError`.

## 0.7.1 — 2026-12-04

### Fixed

- **Checkout dependency byte-exact di semua platform**: commit pinned di-checkout dengan
  `core.autocrlf=false` dan `core.eol=lf`. Sebelumnya Git di Windows menulis CRLF, sehingga
  sha256 per berkas di `lt.lock` tidak cocok dengan lock yang dibuat di platform lain.

## 0.7.0 — 2026-12-04

### Changed

- **Import v3 — package-first dengan manifest.** Specifier import tidak lagi
  memuat ekstensi (`import money { Price } "./wallet/money"`); dependency
  eksternal pindah ke `lt.toml` dan di-import sebagai `<key>/<path>`; nama
  package unik per dependency, bukan per build; satu file berisi tepat satu
  package; `export import` menambahkan re-export eksplisit; import yang tidak
  dipakai menjadi compile error.
- **Lock menjadi read-only saat build.** `lt build`/`lt check` tidak pernah
  menulis `lt.lock`; hanya `lt add` dan `lt update <key>|--all` yang
  me-resolve ulang. Lock kini berupa graf dengan commit, sha256 per file, dan
  edge requirement; source v1 adalah git dan path dependency.
- **Perintah dependency baru:** `lt add`, `lt remove`, `lt migrate`. `lt update`
  dan `lt vendor` tidak lagi menerima entry file.

### Fixed

- **Larangan fungsi di koleksi/`Option` juga berlaku pada hasil inferensi**: `Some(fn(x: Int) => x + 1)`
  dan `[fn(x: Int) => x + 1]` sekarang ditolak, sama seperti anotasi `Option<fn(Int) -> Int>`.
  Sebelumnya hanya `resolve_type` yang memeriksanya, jadi tipe hasil inferensi lolos.
- **Pesan error `for` menyebut `Set`**: `for` memang menerima `List`, `Set`, `Map`, dan `Dict`;
  pesan error sekarang mencantumkan `Set` juga, bukan hanya `List`, `Map`, dan `Dict`.
- **Nama lokal dicek `snake_case`**: `let Bad_Name = 2` tidak lagi lolos. Variabel `for`, parameter
  lambda, binding `match`, dan hasil destructuring kini memakai aturan yang sama dengan fungsi,
  binding package, field, dan parameter biasa.
- **LSP references dari deklarasi lokal**: deklarasi lokal kini dicatat sebagai referensi ke dirinya
  sendiri, jadi `let total` yang tidak pernah dibaca tetap dikenali dan `textDocument/references`
  tidak salah menunjuk binding top-level bernama sama.
- **Pola struct harus menyebut struct yang dicocokkan**: `match p { Other { x } => … }` pada
  `p: Point` sekarang ditolak, bukan diam-diam membaca field `Point`. Path `package.Struct`
  dibandingkan dengan tipe scrutinee, bukan hanya nama field-nya.
- **LSP memilih package yang benar dalam satu berkas**: hover, definition, highlight, completion, dan
  rename sekarang memakai blok `package` yang memuat kursor, bukan modul pertama dengan path yang
  sama. Package kedua dan seterusnya di satu berkas tidak lagi kehilangan fitur posisi.
- **JSX `children` harus `List` bahkan saat kosong**: `<Label />` dengan `children: Str` tidak lagi
  lolos lalu menghasilkan `NewLabel("hello", lt.NewList([]any{}))` ke field string. Tipe field
  `children` sekarang diperiksa terlepas dari ada atau tidaknya child.
- **Binding fungsi yang diekspor bisa dipanggil lewat kualifikasi package**: `lib.bump(1)` tidak
  lagi ditolak dengan ``package `lib` has no `bump` ``; checker dan lowerer sekarang mengenali
  binding bertipe `fn(…)` sebagai anggota package yang bisa dipanggil, sama seperti binding lokal.
- **Tipe lokal menang atas prelude**: `enum Value` atau `struct Pair` di package sendiri sekarang
  dipakai untuk konstruksi dan pola, bukan tertutup oleh tipe bawaan bernama sama. Resolusi
  mengikuti urutan yang sama dengan anotasi tipe: lokal, import destructuring, lalu prelude.
- **Enum lokal bernama `Ordering` memakai variannya sendiri**: `match` atas enum lokal tidak lagi
  diberi varian `Less`/`Equal`/`Greater` hanya karena namanya `Ordering`. `ord.cmp` tetap
  mengembalikan `Ordering` prelude, dan checker serta lowerer kini mencocokkan varian dari tipe
  yang sebenarnya, bukan dari namanya saja.
- **Blok yang berakhir dengan `return` tidak lagi bertipe `Unit`**: `fn f(x: Int) -> Int { return x }`
  serta cabang `if`/`match` yang semuanya `return` sekarang lolos, sementara fungsi yang masih
  bisa jatuh ke akhir blok tetap ditolak.
- **Fungsi bernama sebagai nilai memakai namanya sendiri**: `apply(inc, 1)` tidak lagi menghasilkan
  `Apply(inc, …)` di Go, dan di Python/TypeScript referensi lintas package tidak lagi kehilangan
  prefiks modul maupun prefiks `_` untuk fungsi non-ekspor. Reference fungsi kini punya node IR
  sendiri sehingga setiap target memakai aturan penamaan yang sama dengan pemanggilan biasa.
- **Pola `match` yang diemisi ke Python dan Go**: arm catch-all bernama tidak lagi menghasilkan
  indentasi Python yang salah, dan pola struct di dalam payload enum tidak lagi membaca field langsung
  dari `any` di Go.
- **Binding boleh dipakai sebelum dideklarasikan**: binding diperiksa menurut urutan dependensi, jadi
  `export fn read() -> Int { total }` dengan `let total = base + 1` di bawahnya diketik dengan benar,
  bukan `Error` yang menyatu dengan tipe apa pun. Siklus inisialisasi kini dilaporkan sebagai error.
- **Generik `Dict` dan `fn` kini diinstansiasi**: `struct Box<T> { items: Dict<T> }` dan parameter
  `fn(T) -> T` memakai tipe konkret, sehingga `apply(fn(v: Int) => v + 1, 1)` lolos dan emitter Go
  tidak lagi mencetak `func(v T) T` di fungsi non-generik.
- **Lambda di method bawaan punya tipe hasil sendiri**: `?` di dalam `xs.map(fn(x) => …)` tidak lagi
  diperiksa terhadap tipe hasil fungsi yang membungkusnya, sehingga program yang dulu lolos lalu
  menghasilkan Go tidak valid kini ditolak di checker.
- **Fungsi ber-receiver hanya cocok bila tipe receiver-nya cocok**: `Box<Str>.show()` tidak lagi
  memanggil `fn show(b: Box<Int>)`, dan generik receiver diikat lewat unifikasi parameter pertama
  (`fn swap<X, Y>(p: Couple<Y, X>)`), bukan zip posisional.
- **`match` dengan payload wildcard tidak lagi dianggap eksklusif**: `match o { Some(_) => 1 }`
  atas `Option<Int>` sekarang ditolak dengan `missing None`, bukan diterima lalu panic saat
  runtime. Arm catch-all bernama (`other => …`) juga tidak lagi menghasilkan type assertion Go
  pada nilai non-interface.

## 0.6.1 — 2026-12-02

### Added

- **LSP: rename field, varian enum, dan alias import**: tabel referensi checker kini mencatat
  akses field (`p.x`) serta pemakaian varian di nilai dan pola `match`, sehingga `rename` ikut
  memperbarui deklarasi dan semua pemakaiannya — termasuk nama field yang sama di struct lain
  yang tidak boleh tersentuh. Alias import (`import lib as l`) diganti secara lokal di berkas itu
  beserta semua kualifier `l.`.
- **LSP: `textDocument/documentLink`** membuat import `https://` bisa diklik di editor yang
  mendukungnya.
- **`scripts/release.sh` mengurus versi**: menaikkan `Cargo.toml`, memindahkan `## Unreleased`
  menjadi `## X.Y.Z — tanggal`, memperbarui contoh perintah di `README.md` dan
  `docs/release.md`, menjalankan gate, lalu commit dan membuat tag annotated. `--dry-run`
  mencetak rencana tanpa menyentuh berkas; `--publish` sekarang juga push `main` dan tag.

### Fixed

- **Neovim tidak pernah memuat LSP-nya**: berkas ftplugin bernama `lingua_tungga.lua`, sedangkan
  filetype-nya `lingua-tungga`, jadi Neovim tidak menemukannya dan `lt lsp` tidak pernah start.
  Nama berkas disesuaikan dan diverifikasi headless dengan Neovim 0.12.7 (filetype terdeteksi,
  klien terpasang, `prepareRename` menjawab).

## 0.6.0 — 2026-12-02

### Added

- **`embed` field dan widening satu langkah**: struct dengan field `embed name: Base`
  (paling banyak satu, tipenya harus struct) dapat dipakai di posisi yang mengharapkan `Base`.
  Widening tidak transitif, tidak kovarian, dan tidak menambah field promotion: `users.name`
  tetap field milik `users`, sedangkan metadata tetap di `users.table_info`. Di IR coercion
  diturunkan menjadi akses field biasa (`users.tableInfo` / `users.table_info` / `users.TableInfo`)
  sehingga TypeScript, Python, dan Go tetap statis, tanpa interface atau dispatch dinamis.
  Konstruksi tetap named-arg dan `Eq`/`Ord`/`Display` mengikuti daftar field biasa.
  Widening hanya berlaku di posisi yang lowering-nya memproyeksikan field: argumen fungsi,
  binding beranotasi, `return`, nilai field struct, dan elemen list/dict. Di posisi lain
  (cabang `if`/`match`, kunci index, `ord.cmp`, nilai tagged template, hasil `fold`, dan tipe
  error pada `?`) tetap
  compile error, karena di sana proyeksi tidak bisa disisipkan dan kode host akan salah tipe.
  Desain: [`docs/design/struct-subtyping.md`](docs/design/struct-subtyping.md).

## 0.5.5 — 2026-12-02

### Added

- **LSP: rename dan quick fix import**: `textDocument/rename` (plus `prepareRename`) mengganti
  nama deklarasi di seluruh berkas yang memakainya lewat tabel referensi checker — lintas file,
  aman terhadap shadowing, dan menolak kata kunci serta nama yang melanggar aturan
  `PascalCase`/`snake_case` dengan pesan galat. `textDocument/codeAction` menawarkan
  **"Import `X` from `pkg`"** untuk diagnostik `unknown type`, `unknown function`, dan
  `unknown variable` yang namanya di-`export` modul lain di graf; bila berkas sudah mengimpor
  modul itu, nama ditambahkan ke daftar di dalam kurung alih-alih menulis baris import kedua
  (yang akan jadi compile error).

## 0.5.4 — 2026-12-02

### Added

- **LSP: completion, signature help, references, workspace symbol**: completion v1
  (keyword, parameter/lokal, fungsi/struct/enum/binding modul, varian setelah `Enum.`),
  signature help dari deklarasi yang di-resolve `Refs`, `textDocument/references` lintas file,
  dan `workspace/symbol`. Diukur: `lt check` pada file 1.500 baris ≈ 220 ms (termasuk start
  proses).
- **LSP: diagnostik tidak lagi memblokir ketikan**: `didChange` menyerahkan pemeriksaan ke satu
  worker thread dan langsung balik; worker menunggu 150 ms, menggabungkan semua job yang datang
  (teks terakhir per path menang), lalu memeriksa dan memublikasikan. Frame diserialisasi mutex
  supaya header `Content-Length` dan body tidak pernah berselang-seling, dan hasil hanya
  dipakai bila generasi dokumennya cocok. `shutdown`/`exit` mengirim sinyal berhenti dan join.
  `didOpen` tetap sinkron supaya hover benar sejak file dibuka.
- **LSP: workspace & editor features**: import di resolve lewat loader overlay (buffer terbuka
  menang atas disk), `textDocument/formatting` memakai formatter in-process,
  `textDocument/documentSymbol`, `textDocument/documentHighlight`, dan definisi/highlight
  berbasis tabel referensi checker (bukan pencocokan nama), sehingga lintas file dan shadowing
  benar. Harness integrasi `crates/lt-cli/tests/lsp.rs` menjalankan sesi JSON-RPC nyata di CI.

- **LSP lebih lengkap**: hover kini mengenali parameter, variabel `for`, binding `match`,
  parameter lambda, dan hasil destructuring (bukan hanya ekspresi); diagnostik memakai rentang
  `span` asli sehingga garis bawah tepat pada token, dan dipublikasikan per file.
- **Highlighting**: query tree-sitter menangkap nama method, field, dan pemanggilan fungsi;
  grammar TextMate VS Code mewarnai identifier biasa dan akses field (sebelumnya putih).

- **Dukungan editor** di `editors/`: grammar tree-sitter
  (`editors/tree-sitter-lingua-tungga`) dengan query highlight/locals/injections/brackets,
  paket VS Code (TextMate + LSP client + `lt fmt` + snippet), Zed, Neovim, Helix, dan Emacs
  (tree-sitter + Eglot). Semua memakai `lt lsp`/`lt fmt` yang sudah ada.
- **`scripts/grammar-drift.sh`** mem-parse seluruh `*.lt` di repo dengan grammar dan gagal
  bila ada node `ERROR`, supaya grammar tidak tertinggal dari sintaks compiler.

### Note

- **Status paket editor: belum terverifikasi penuh.** Yang terbukti hanya grammar tree-sitter
  (generate + drift check + query ter-compile), ekstensi VS Code (ter-compile, ter-package,
  aktif pada `.lt`, menjalankan `lt lsp`), dan pemuatan grammar di Zed 1.30. Lib Rust Zed belum
  dimuat lewat UI, dan Neovim/Helix/Emacs belum pernah dijalankan. Rilis ini **tidak** mengklaim
  dukungan resmi untuk editor tersebut; verifikasi dilacak sebagai issue.
- Grammar diuji di mesin pengembangan: `tree-sitter generate` berhasil,
  `scripts/grammar-drift.sh` mem-parse 114 file (1 pengecualian terdokumentasi di
  `known-failures.txt`), semua query ter-compile, dan grammar TextMate VS Code diuji lewat
  vscode-textmate. Extension VS Code ter-compile, ter-package, aktif pada file `.lt`, dan
  menjalankan `lt lsp --stdio`. Zed 1.30 memuat bahasa dan grammar-nya (tanpa error query);
  server LSP di Zed belum bisa karena butuh extension Rust. Neovim/Helix/Emacs belum
  dijalankan; langkah verifikasinya ada di `editors/README.md`.
- **`scripts/grammar-wasm.sh`** membangun grammar ke wasm untuk Zed/Helix, memakai wasi-sdk
  yang diunduh tree-sitter (workaround `tree-sitter build --wasm` yang gagal di CLI 0.27).
- **Extension Rust untuk Zed** (`editors/zed/src/lib.rs`): menjawab
  `language_server_command` dengan `lt lsp`. `scripts/zed-dev-extension.sh` membangun wasm,
  membuat repo grammar lokal, dan menyiapkan `out/zed-extension` untuk dipasang lewat
  `zed: install dev extension`. Crate-nya ter-compile; pemuatan lib lewat UI Zed belum
  diverifikasi (lihat `editors/README.md`).

## 0.5.3 — 2026-11-29

### Added

- **Pola struct di `match`**: `Point { x, y }` termasuk bersarang
  (`Tagged { point: Point { x, y } }`); `match` menerima scrutinee struct dan mewajibkan satu
  arm irrefutable. Conformance `struct_patterns.lt`.
- **Contoh nyata** `examples/words.lt`: laporan frekuensi kata dengan `Dict`, fungsi kelas
  satu, `sort_by`, `Value`, dan `json`; salinan conformance `words_case.lt`.
- **Benchmark** `bench/bench.lt` + `scripts/bench.sh`: beban `Map`/`Dict`/sortir/json diukur
  di tiga target (best of 3).

## 0.5.2 — 2026-11-29

### Added

- **Snapshot capture**: lambda boleh menangkap `let mut`; nilainya disalin saat lambda
  dibuat, sehingga mutasi sesudahnya tidak terlihat di dalam lambda.
- **`lt lsp`**: server LSP minimal di atas stdio — diagnostik (`didOpen`/`didChange` →
  `publishDiagnostics`), hover tipe, dan goto definisi deklarasi top-level. Import belum
  di-resolve (satu dokumen diperiksa pada satu waktu).

## 0.5.1 — 2026-11-29

### Added

- **`Pair` + koleksi**: `Pair<A, B>`, serta `List.enumerate()`, `List.zip()`,
  `Map.entries()`, `Dict.entries()` yang mengembalikan `Pair`/`Entry`.
- **Destructuring `let`**: `let Point { x, y as vertical } = p`.


## 0.5.0 — 2026-11-29

### Added

- **Indexing**: `xs[i]`, `m[k]`, dan `d["k"]` sebagai lookup parsial yang mengembalikan
  `Option<T>`; index di luar batas atau key hilang menjadi `None`, dan `Set` tidak bisa
  di-index. `[` hanya menempel pada ekspresi di baris yang sama.
- **`pkg.Enum.Variant`** di ekspresi dan pattern, serta **`<pkg.Component />`** di JSX. Prefiks
  pada pattern kini diverifikasi terhadap enum yang dicocokkan, bukan diabaikan.
- **`Value` + `json`**: enum prelude `Value` (`Null`, `Bool`, `Int`, `Float`, `Str`,
  `Array(List<Value>)`, `Object(Dict<Value>)`) yang terlihat tanpa import, plus
  `json.parse(Str) -> Result<Value, Str>` dan `json.stringify(Value) -> Str`. Bilangan integral
  tetap `Int`, objek memakai `Dict` sehingga urutan key bertahan, dan float integral dicetak
  dengan `.0` agar `Int`/`Float` tidak hilang.
- Statement kini wajib mulai di baris baru; `xs[0]` tidak lagi diam-diam diparse sebagai dua
  statement.
- Kasus playground `collections/index`, `types/json`, `modules/qualified` dan conformance
  `indexing.lt`, `qualified.lt`, `json.lt`.

### Added

- **Nested patterns**: `Ok(Value.Int(n))`, `Some(Some(x))`, dan pola bertingkat lain kini
  diterima sampai kedalaman bebas. Exhaustiveness hanya diperiksa di level varian teratas; arm
  yang tidak cocok jatuh ke arm berikutnya, dan bila tidak ada yang cocok runtime melaporkan
  `unreachable`.
- **`break` / `continue`** sebagai statement, hanya sah di dalam loop terdekat.
- **`for` atas `Map`/`Dict`** mengiterasi key (`for k in m`), bukan hanya `List`.
- **`map.from(List<Entry<K, V>>)`** membangun map dalam satu kali sortir; `Entry<K, V>` berasal
  dari prelude dan terlihat tanpa import.
- Prelude `value` hanya di-emit bila ada modul yang benar-benar menyebut `Value`/`Entry`
  (`json.*`/`map.from`), sehingga build yang tidak menyentuhnya tidak berubah.
- Kasus playground `control/loops` dan `types/nested_match`, conformance
  `control_flow.lt`, `map_from.lt`, `nested_patterns.lt`.

### Added

- **Benchmark** `bench/bench.lt` + `scripts/bench.sh`: beban `Map`/`Dict`/sortir/json
  diukur di tiga target (best of 3), dengan catatan bahwa angka TS didominasi start
  `vite-node`.
- **Contoh nyata** `examples/words.lt`: laporan frekuensi kata memakai `Dict`, fungsi kelas
  satu, `sort_by`, `Value`, dan `json`. Salinan conformance-nya (`words_case`) ikut dijalankan
  di tiga target.
- **Pola struct di `match`**: `Point { x, y }`, termasuk bersarang
  (`Tagged { point: Point { x, y } }`); `match` menerima scrutinee struct dan mewajibkan satu
  arm irrefutable. Conformance `struct_patterns.lt`.
- **`lt lsp`** — server LSP minimal di atas stdio: diagnostik (`didOpen`/`didChange` →
  `publishDiagnostics`), hover tipe, dan goto definisi untuk deklarasi. Import belum di-resolve
  (satu dokumen diperiksa pada satu waktu).
- **Snapshot capture**: lambda kini boleh menangkap `let mut`; nilainya disalin saat lambda
  dibuat, jadi mutasi sesudahnya tidak terlihat di dalam lambda. Sebelumnya kasus ini ditolak.
- Conformance `closures.lt`.
- **Destructuring `let`**: `let Point { x, y as py } = p` mengikat field struct; nilainya
  dievaluasi sekali. Pola struct di `match` belum didukung.
- **`Pair<A, B>`** di prelude, plus `list.enumerate()`, `list.zip(ys)`, `map.entries()`, dan
  `dict.entries()`. Runtime menerima konstruktor `Pair` dari modul prelude, jadi tidak ada
  tipe tuple yang perlu ditambahkan.
- Conformance `pairs.lt`.
- **`list.sort_by(fn(x) => key)`** mengurutkan berdasarkan kunci bebas (kunci tidak boleh fungsi).
- **`ord.cmp(a, b) -> Ordering`** membuka enum `Ordering` (`Less`, `Equal`, `Greater`) dari prelude
  untuk dipakai di `match`.
- Conformance `sort_by.lt`.
- **Fungsi kelas satu**: tipe `fn(A, B) -> R`, lambda sebagai nilai (`let f = fn(x: Int) => …`),
  pemanggilan nilai fungsi `f(x)`, parameter lambda boleh dianotasi atau diinferensi dari
  konteks, dan `?` di dalam lambda kembali dari lambda. Fungsi dilarang di field struct, payload
  enum, dan di dalam koleksi/Option/Result supaya `Eq`/`Ord` tetap total; fungsi tidak bisa
  dibandingkan; lambda tidak boleh menangkap `let mut`; fungsi generik tidak bisa jadi nilai.
- Kasus playground `functions/first_class`, diagnostik `function_in_struct`, dan conformance
  `functions.lt`.
- **`Str` indexing**: `s[i]` mengembalikan `Option<Str>` berisi satu code point (O(n)).
- **`for` atas `Set`** mengiterasi elemen dalam urutan `Ord`.
- **Or-pattern** (`E.A(n) | E.B(n) => …`) dan **guard** (`Some(n) if n > 0 => …`). Setiap
  alternatif harus mengikat nama dan tipe yang sama; arm berguard tidak dihitung sebagai
  penutup exhaustiveness.
- **`json.pretty(Value, Int)`** mencetak JSON berindentasi (`0` = kompak).
- Kasus conformance `guards.lt`, `str_and_set.lt`, dan `json_pretty.lt`.

## 0.4.0 — 2026-11-28

### Added

- **`Dict<V>`**: map ber-key `Str` dengan literal `["a": 1, "b": 2]` (kosong `[:]`), urutan
  insertion, duplikat key terakhir-menang tanpa menggeser posisi, dan tujuh method yang
  bentuknya sama dengan `Map` (`len`, `get`, `insert`, `remove`, `keys`, `values`,
  `contains_key`). `Eq`-nya tidak peduli urutan sementara `Display` mengikuti urutan penulisan;
  `cmp`-nya kanonik sehingga `Dict` tetap bisa jadi key `Map`/`Set`.
- Kasus playground `collections/dict` dan conformance `tests/conformance/dicts.lt`.

### Fixed

- Dokumen historis (`PLAN.md`, `docs/v2-decisions.md`) diberi penunjuk bahwa sintaks di
  dalamnya bukan spesifikasi terbaru, dan contoh di spec memakai `map.empty()` (bukan
  `Map.empty()`).

### Changed

- `List`/`Set`/`Map`/`Dict` kini punya perbandingan leksikografis, menggantikan fallback
  perbandingan string display yang membuat `[10]` terurut sebelum `[2]`.
- Tipe hasil inferensi kini diselesaikan setelah body selesai dicek, jadi
  `map.empty().insert(k, v)` mengemit `LMap<K, V>` yang konkret, bukan `unknown`. Bila
  inferensi benar-benar kehabisan petunjuk (`let m = map.empty()`), compiler memberi error
  "cannot infer this type; annotate the binding" alih-alih membiarkan target compiler host
  yang gagal.
- `import ()` kosong sekarang error ("an empty import group does nothing; remove it").
- `Map` lebih cepat: dedup O(n²) menjadi satu lintasan O(n) (sortir adaptif pada array yang
  hampir terurut membuat `insert`/`remove` praktis linear di TypeScript dan Python), dan
  `get`/`contains_key` memakai binary search O(log n).

## 0.3.1 — 2026-11-28

### Added

- Kata kunci kini **soft** di posisi yang sudah pasti nama: setelah `.` semua
  kata kunci boleh (`b.from`, `b.match`), begitu juga nama field, label,
  parameter, dan atribut JSX; nama fungsi/`let`/binding/package serta item import
  menerima `from`, `as`, dan `in`. Jadi `fn from(r: Range)` + `r.from()` sah,
  `from` juga boleh jadi nama package. Kata kunci lain tetap ditolak dengan
  pesan yang menyarankan akhiran `_` (mis. `match_`).

## 0.3.0 — 2026-11-28 (breaking: import syntax, enum output)

### Added

- Playground menampilkan **program pemakaian** di bawah output tiap bahasa: untuk
  setiap target, halaman memuat program yang mengimpor modul hasil emit dan
  memanggil API-nya, plus stdout nyata dari eksekusi program itu. Program
  diturunkan dari IR (test di-replay dengan `expect.*` diganti `print`), jadi
  tidak bisa basi terhadap perubahan API.
- `lt test --usage` mengemit program pemakaian bersama paket + test.
- Kasus playground baru bertema fungsi & variabel: `functions/export_fn`,
  `functions/receiver`, `functions/lambda`, `functions/mutual`,
  `functions/generic`, `bindings/export_let`, `bindings/local_let`.
- Gate baru: kasus executable wajib punya minimal satu deklarasi `export` dan
  minimal satu blok `test`; `scripts/playground.sh` menjalankan setiap program
  pemakaian di ketiga target dan menulis `playground/usage.json`.

### Changed

- Sintaks `import` dipangkas mengikuti Go: `from` dihapus dan path pindah ke
  belakang (`import money { Price, format } "./wallet/money.lt"`), plus blok
  `import ( … )` dengan satu entri per baris dan tanpa koma. Nama package tetap
  ditulis eksplisit dan tetap diverifikasi; destructuring, alias, dan qualifier
  tidak berubah. `lt fmt` kini mengurutkan import berdasarkan path per blok dan
  mempertahankan baris kosong sebagai pemisah sub-blok.
- `import . "path"` (dot import) dan `import _ "path"` (blank import) ditolak
  dengan pesan khusus; `{}` kosong pada import juga error. Kata kunci `from`
  tetap dicadangkan walau tidak lagi dipakai.
- Klarifikasi spec §13: destructuring **tidak** mematikan qualifier — perilaku
  loader selama ini memang begitu, dokumennya yang salah.
- Aturan spec §13 yang sebelumnya hanya tertulis di dokumen kini ditegakkan:
  nama import (qualifier maupun hasil destructuring) yang bentrok dengan
  deklarasi package itu, atau yang diimpor dua kali, menjadi compile error.
- Korpus playground (50 kasus) dan seluruh metadata sidecar kini berbahasa Inggris.
- 24 kasus yang sebelumnya hanya berisi `test` sekarang mengekspor fungsi yang
  dipanggil oleh test-nya, sehingga panel output tidak lagi kosong.
- Output `enum` di ketiga backend kini **satu nama per enum**: varian dipanggil
  sebagai `Shape.Circle(...)` (`Shape.Point` untuk varian tanpa payload), bukan
  lagi simbol terpisah `Shape_Circle`/`shape_circle`/`ShapeCircle`. Fungsi display
  per enum dihapus; display dan urutan varian menjadi metadata yang dipakai
  bersama semua nilai, jadi nilai enum hanya membawa payload.
  - TypeScript: `export type Shape` + `export const Shape` (dua ruang nama, satu
    identifier), `lt.VariantMeta` per varian, 3 properti per nilai.
  - Python: konstruktor menjadi `@staticmethod`/`ClassVar` di dalam kelas enum,
    `_shape_display` dihapus. Varian tanpa payload tetap berupa nilai (`Shape.Point`).
  - Go: `lt.Variant` kehilangan field `Display` dan mendapat `Type`; `LtDisplay`
    merender `Type.Tag(payload)` secara struktural, sehingga `ShapeDisplay` hilang.
    Konstruktor tetap fungsi package-level karena Go tidak mengizinkan nilai
    fungsi generik.

## 0.2.1 — 2026-11-27 (breaking: v2)

Ledger keputusan & alasan: [`docs/v2-decisions.md`](docs/v2-decisions.md). Spesifikasi baru:
[`docs/spec.md`](docs/spec.md).

### Removed

- `class` dihapus. Wadah tunggal sekarang `package`. `class`, `pub`, `static`, dan `self`
  tetap dicadangkan sebagai kata kunci; memakainya menghasilkan error yang menyebut
  penggantinya.
- `test class` dan `test fn` dihapus, diganti `test "judul" { … }` di dalam package.
- `Expect` sebagai class dihapus, diganti pseudo-package `expect`.
- Aturan "tidak ada fungsi bebas" dicabut; fungsi package-level kini satu-satunya bentuk kode.

### Added

- `package nama { … }` sebagai unit nominal dan unit import. Satu file boleh berisi lebih dari
  satu package; satu package = satu modul host = satu direktori package Go.
- `struct` sebagai tipe data; metode menjadi fungsi ber-receiver eksplisit
  (`fn len(p: Point)`, dipanggil `p.len()`).
- `export` sebagai pengganti `pub`, berlaku untuk `struct`, `enum`, fungsi, dan binding.
- Binding level-package (immutable, eager) yang bisa diakses lewat path (`money.default_currency`).
- Path berkualifikasi maksimum 3 segmen: `package.Type`, `package.Type.Variant`, `package.fn`.
- Import package-first dengan destructuring dan alias:
  `import money { Price as P } from "./money.lt"`.

### Changed (breaking)

- Nama package wajib unik per build; dua file dengan nama package sama = compile error.
- Nama dalam satu package wajib unik tanpa memandang huruf besar/kecil.
- Aturan penamaan kini benar-benar ditegakkan compiler (sebelumnya hanya didokumentasikan).
- Shadowing nama import oleh deklarasi lokal = compile error (sebelumnya lokal menang).
- Nama pseudo-class stdlib menjadi pseudo-package huruf kecil: `math`, `map`, `set`, `json`,
  `expect`, `str`, `list`, `option`, `result`.
- `Eq` dan `Ord` tidak bisa ditimpa; hanya `Display` (lewat fungsi ber-receiver `to_string`).
- Interpolasi `${…}` kini menghormati `to_string` milik user. Sebelumnya override hanya berlaku
  untuk pemanggilan `.to_string()` eksplisit, berbeda dari yang dijanjikan `docs/spec.md`.
- JSX: nama tag adalah nama `struct`; tag huruf kecil = compile error.
- Prefix path pada pola `match` tidak lagi diabaikan diam-diam.
- Output ditentukan nama package, bukan nama file `.lt`.

### Not changed (dan alasannya)

- `mut`, assignment, `while`, `for`, `break`, `continue` **dipertahankan**. Menghapusnya menuntut
  perubahan di lima lapisan, guard kedalaman rekursi di setiap fungsi yang diemit, hilangnya
  pola early-exit, dan memperlambat output Python — tanpa melayani tujuan menghapus `class`.
- Nominal typing, tanpa `null`, `Int` = i64 wrapping, `Str` per code point, `Map`/`Set` terurut:
  semua dipertahankan karena inilah yang membuat paritas tiga target bisa dijamin.

### Tagged template & enum (sebelumnya di `Unreleased`)

#### Changed (breaking)

- Tagged template sekarang meneruskan `values` dengan tipe statis, bukan hasil
  `Display`-nya. Signature tag menjadi `(List<Str>, List<T>) -> R`, dan setiap
  `${expr}` harus persis bertipe `T`. Tidak ada lagi konversi implisit
  `Display` → `Str` untuk tagged template.
- Nilai bertipe campuran dinyatakan lewat enum milik user, misalnya
  `enum SqlArg { I(Int), S(Str) }`, lalu tag memakai `List<SqlArg>`.
- `${expr}` pada plain template kini benar-benar di-typecheck, dan `Unit`
  ditolak di posisi interpolasi.
- `to_string() -> Str` tersedia untuk semua nilai bertipe `Display`. Gunakan
  ini (atau enum payung) sebagai jalur migrasi tag lama bertipe `List<Str>`.
  Method `to_string` milik user menang atas versi bawaan.

#### Fixed

- Interpolasi `${expr}` pada tagged template sebelumnya tidak pernah
  di-typecheck; variabel tak dikenal atau tipe salah bisa lolos `lt check`.
- Enum generik menghasilkan Go yang tidak valid ketika payload memakai type
  parameter. Konstruktor sekarang generik dan call site mengirim type argument
  eksplisit.
- Varian nullary pada enum generik menghasilkan `const X<T>` yang ilegal di
  TypeScript; type parameter dihapus dan nilainya diberi tipe `any`.
