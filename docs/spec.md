# Lingua Tungga — Spesifikasi Bahasa v2.1

Status: **v2.1 berlaku**. Amandemen import v3 di §1, §6.1, §13, §15, dan §16
sudah diimplementasikan (0.7.0, unreleased). Sumber kebenaran desain import ada
di [`import-v3.md`](./import-v3.md). Alasan perubahan v2 ada di
[`v2-decisions.md`](./v2-decisions.md). Grammar formal:
[`grammar.ebnf`](./grammar.ebnf). Rencana proyek: [`../PLAN.md`](../PLAN.md).

Perubahan terbesar dari v0.1: **`class` dihapus**. Wadah tunggal adalah `package`; isi package
adalah `struct`, `enum`, fungsi, dan binding immutable. Metode menjadi fungsi ber-receiver
eksplisit.

Perubahan terbesar dari v2.0: **import menjadi package-first dengan manifest**.
Satu file berisi tepat satu package; dependency eksternal dideklarasikan di
`lt.toml`; lock tidak lagi ditulis oleh build.

---

## 1. Ruang Lingkup

Lingua Tungga adalah bahasa logika murni yang dikompilasi menjadi library TypeScript, Python,
dan Go.

**Yang ada di v2**

- `package` (namespace nominal; tepat satu package per file)
- `struct` (record nominal) dan `enum` (sum type)
- Fungsi package-level, termasuk fungsi ber-receiver (pengganti metode)
- Tipe primitif `Int`, `Float`, `Bool`, `Str`; koleksi `List`, `Map`, `Set`; `Option`, `Result`
- Generik pada `struct`, `enum`, dan fungsi
- Binding level-package (immutable)
- Template literal, tagged template, JSX (literal struct)
- Import package: specifier lokal tanpa ekstensi, dependency eksternal lewat
  `lt.toml`, dengan destructuring, alias, dan re-export eksplisit
- Deklarasi `test` di dalam package

**Yang tidak ada dan tidak akan pernah ada**

`null` bebas, exception sebagai alur normal, inheritance, interface/trait user-defined,
typeclass, higher-kinded types, shared mutable state, tipe `Dynamic`/`any`, pointer, IO, async,
concurrency, makro, kode kondisional per-target.

**Yang ditunda**

Codegen skema eksternal, executable/`main`, LSP, target ke-4.

---

## 2. Model Eksekusi

| Aspek | Aturan |
|---|---|
| Evaluasi | Eager, call-by-value. |
| Mutabilitas nilai | Semua nilai **immutable**. `mut` hanya boleh pada variabel lokal (`let mut`), tidak pada field, parameter, elemen koleksi, atau binding package. |
| Mutabilitas lokal | Variabel lokal `let mut` boleh di-assign ulang. Ini satu-satunya bentuk mutasi di bahasa. |
| Siklus referensi | Mustahil. Nilai tidak bisa merujuk dirinya sendiri; rekursi hanya lewat struktur terbatas (`Option`, `List`). |
| Global state | Tidak ada global mutable. Binding level-package immutable, dievaluasi eager saat load, dan tidak boleh membentuk siklus inisialisasi. |
| Urutan evaluasi | Argumen dievaluasi kiri ke kanan. |
| Short-circuit | `&&` dan `\|\|` short-circuit. |

Konsekuensi: pemetaan ke Rust/Zig nanti tidak membutuhkan GC, dan `Option`/`List` boleh rekursif
tanpa takut siklus.

---

## 3. Leksikal

- Encoding: UTF-8. BOM ditolak.
- Komentar: `//` sampai akhir baris, `/* ... */` tidak bersarang.
- Statement dipisah **newline**; titik koma `;` **ditolak**. Ekspresi boleh melanjut ke baris
  berikutnya hanya jika berada di dalam `(`, `[`, `<`, `{`, atau setelah operator biner.
- Literal angka: desimal, boleh `_` sebagai pemisah (`1_000_000`). Float wajib punya titik
  (`1.0`). Tidak ada hex/octal/biner.
- Boolean: `true`, `false`.
- `None` adalah kata kunci literal, bukan identifier.
- Escape string: `\n`, `\t`, `\r`, `\\`, `\"`, `` \` ``, `\$`, `\u{...}`. Escape lain =
  compile error.
- Indentasi tidak bermakna sintaksis.
- Statement dipisahkan baris baru: dua statement pada baris yang sama adalah compile error.

**Kata kunci v2:** `package`, `export`, `struct`, `enum`, `fn`, `test`, `let`, `mut`,
`return`, `if`, `else`, `for`, `in`, `while`, `match`, `import`, `from`, `as`, `true`,
`false`, `None`, `_`.

**Kata kunci v1 yang dihapus tetap dicadangkan:** `class`, `pub`, `static`, `self`. Memakainya
menghasilkan error yang menyebut penggantinya (`class` → `package` + `struct`, `pub` → `export`,
`self` → parameter receiver eksplisit).

**Soft keyword.** Sebuah kata kunci boleh menjadi *nama* bila posisinya sudah pasti nama:

- Setelah `.`, **semua** kata kunci boleh: `b.from`, `b.match`, `b.class`.
- Nama field, label named argument, parameter, dan atribut JSX boleh **semua** kata kunci, karena
  posisinya selalu diikuti `:` (atau `=`): `struct Range { from: Int }`, `Range(from: 1)`.
- Nama fungsi, `let`, binding pola, variabel `for`, assignment target, nama package, serta item
  dan alias import hanya boleh memakai `from`, `as`, dan `in` — satu-satunya kata kunci yang
  tidak bisa memulai statement, ekspresi, tipe, atau item. Jadi `fn from(r: Range)` dan
  `r.from()` sah, sedangkan `fn match(...)` tidak.
- Nama tipe/struct/enum/varian tidak berubah: wajib `PascalCase`, dan satu-satunya kata kunci
  kapital adalah `None`.

Memakai kata kunci terlarang di posisi nama menghasilkan error yang menyarankan akhiran `_`
(mis. `` `match` is a keyword; rename it to `match_` ``). Emitter host meng-angle nama itu bila
bahasa target membutuhkannya: field `from` menjadi `from` di TypeScript, `from_` di Python, dan
`From` di Go.

---

## 4. Penamaan & Formatting

Compiler **menolak** pelanggaran penamaan (bukan warning). Aturan ini ditegakkan, bukan sekadar
didokumentasikan.

| Entitas | Gaya |
|---|---|
| `struct`, `enum`, varian enum | `PascalCase` |
| fungsi, field, parameter, variabel lokal, binding package | `snake_case` |
| nama package | `lowercase_snake_case` (`[a-z][a-z0-9_]*`) |
| nama file | `snake_case.lt` |
| judul test | string literal bebas; tidak ada aturan gaya |

**Keunikan case-insensitive:** dalam satu package, dua nama tidak boleh sama tanpa memandang
huruf besar/kecil (`Format` dan `format` tidak boleh hidup berdampingan). Alasannya pemetaan ke
Go: fungsi `format` menjadi `Format`, yang akan bertabrakan dengan `struct Format`.

Formatter (`lt fmt`) menghasilkan bentuk kanonik:

- Indentasi 2 spasi, tanpa tab.
- Lebar maksimum 100 kolom; container yang melebihi batas dipecah satu item per baris.
- Trailing comma pada argumen/list yang multiline.
- Satu baris kosong antar item package; varian enum ditulis rapat.
- Import diurutkan berdasarkan path. Beberapa entri `import` yang berdampingan
  membentuk satu blok yang diurutkan; baris kosong memisahkan sub-blok dan
  masing-masing diurutkan sendiri. Entri di dalam `import ( … )` tetap berada di
  bloknya, satu per baris.
- Beberapa blok `package` dalam satu file dipisah **satu baris kosong**, dan urutannya
  dipertahankan seperti di sumber (formatter tidak mengurutkan ulang package).
- Kurung kurawal selalu di baris yang sama dengan header (`fn f() {`).
- Body kosong ditulis `{}`.
- Baris kosong berlebih dikolaps menjadi satu.

`lt fmt` wajib idempoten: `fmt(fmt(x)) == fmt(x)`.

**Komentar:** `lt fmt` mempertahankan komentar dan idempoten dengan komentar.

- Komentar `//` dan `/* ... */` ditempelkan ke konstruk berikutnya di dalam body yang sama
  (file, package, block, atau `match`). Komentar setelah konstruk terakhir dicetak sebelum `}`
  penutup.
- Komentar **inline** (berbagi baris dengan kode, mis. `x: Int // note`) ditolak dengan pesan
  jelas; pindahkan ke baris sendiri.
- `/* ... */` dinormalkan ke bentuk `/*`, ` * ...`, ` */`. `///` dipertahankan.
- Komentar di dalam ekspresi (mis. di antara argumen) ikut menempel ke konstruk berikutnya/akhir
  body; urutannya dipertahankan tetapi posisi horizontal bisa berpindah.

---

## 5. Tipe

### 5.1 Primitif

| Tipe | Semantik |
|---|---|
| `Int` | i64, two's complement, **overflow wrapping**. |
| `Float` | f64 IEEE-754. `NaN` ada; `NaN != NaN`. |
| `Bool` | `true`/`false`. |
| `Str` | Immutable, urutan **Unicode code point** (bukan byte, bukan grapheme cluster). `len()` = jumlah code point. |

Tidak ada konversi implisit `Int` ↔ `Float`. `1 + 1.0` = compile error.

### 5.2 Koleksi

| Tipe | Catatan |
|---|---|
| `List<T>` | Urut, immutable. Operasi mengembalikan list baru. Literal: `[1, 2]`. |
| `Map<K, V>` | Key wajib punya `Eq` + `Ord`. Urutan iterasi = urutan key terurut (`Ord`), **bukan** insertion/hash order — agar output deterministik dan sama di semua target. Tidak punya literal; bangun dari `map.empty()`. Pencarian key memakai binary search dan duplikat dibuang dalam satu lintasan setelah sortir. |
| `Dict<V>` | Key selalu `Str`, urutan iterasi = **urutan insertion** (`Dict` tidak punya `Ord` yang terlihat; `cmp`-nya kanonik agar `Eq ⇔ cmp == 0`). Literal: `["a": 1, "b": 2]`, kosong `[:]`. |
| `Set<T>` | Sama seperti `Map`, elemen terurut. |

Indexing: `xs[i]`, `s[i]`, `m[k]`, dan `d["k"]` adalah lookup parsial dan selalu
mengembalikan `Option<T>`; index di luar batas atau key yang hilang menjadi `None` (bukan
panic). Untuk `Str`, index menghitung code point dan berbiaya O(n). `Set` tidak bisa di-index. `[` hanya menempel pada ekspresi di baris yang sama — `xs` lalu `[0]` di baris
berikutnya adalah dua statement.

`Dict` tidak peduli urutan saat dibandingkan (`["a": 1, "b": 2]` = `["b": 2, "a": 1]`), tetapi
`Display`-nya mengikuti urutan penulisan. `keys()`/`values()` juga mengikuti urutan itu.
Meng-`insert` key yang sudah ada mempertahankan posisinya dan menimpa nilainya.

`map.from(entries)` membangun `Map<K, V>` dalam satu kali sortir dari `List<Entry<K, V>>`;
`Entry<K, V> { key: K, value: V }` berasal dari prelude dan terlihat tanpa import.

### 5.3 Option & Result

```lt
Option<T>    // varian: Some(T) | None
Result<T, E> // varian: Ok(T) | Err(E)
```

Sugar: `T?` = `Option<T>`. `Some`, `None`, `Ok`, `Err` tersedia tanpa import.

### 5.4 Nominal typing

Dua `struct` dengan field identik tetap tipe berbeda. Demikian pula `struct` dan `enum`. Assign
antar keduanya = compile error. Tidak ada structural typing.

Identitas nominal adalah pasangan **(package, nama)**, bukan sekadar nama: `money.Price` dan
`user.Price` adalah dua tipe berbeda.

#### 5.4a Widening lewat `embed`

Satu-satunya pengecualian nominal adalah field yang ditandai `embed`:

```lt
export struct TableInfo {
  name: Str
  columns: List<ColumnInfo>
}

export struct UsersTable {
  embed table_info: TableInfo
  id: IntColumn
  name: StrColumn
}
```

- `UsersTable` dapat dipakai di posisi yang mengharapkan `TableInfo` — sebagai argumen fungsi,
  nilai `return`, binding beranotasi, nilai field struct, atau elemen list/dict — karena field
  `table_info` bertipe tepat `TableInfo`.
- Relasi ini **satu langkah** dan hanya lewat field `embed`: `C` yang meng-embed `D` tidak
  otomatis dapat dipakai sebagai tipe yang di-embed `D`. Tidak ada covariance untuk
  `List`/`Map`/`Dict`/`Option`/`Result`.
- Widening tidak berlaku untuk parameter generik yang masih berupa variabel inferensi; beri
  parameter itu tipe konkret `Base` bila ingin menerima derived.
- Field `embed` tetap field biasa: wajib diisi named-arg saat konstruksi, ikut serta dalam
  `Eq`/`Ord`/`Display`, dan dibaca sebagai `users.table_info` — **bukan** field yang dipromosikan.
  Jadi `users.name` selalu field milik `UsersTable`, bukan `TableInfo.name`.
- Paling banyak satu field `embed` per struct, dan tipenya harus struct (bukan enum, primitif,
  koleksi, atau parameter tipe). Siklus embed = compile error.
- Nama field `embed` dipilih penulis seperti field biasa dan harus unik di struct itu. Karena
  marker `embed` (bukan namanya) yang membawa relasi widening, generator dapat memilih nama
  bebas yang tidak bertabrakan dengan kolom apa pun; kolom bernama `embed` tetap sah ditulis
  `embed: Str`.



### 5.4b Fungsi sebagai nilai

Tipe fungsi ditulis `fn(A, B) -> R`. Lambda `fn(x: Int) => x + 1` (atau `fn(x) => …` bila tipenya
dapat diinferensi dari konteks) menghasilkan nilai bertipe fungsi, dan nilai itu bisa disimpan di
`let`, parameter, hasil fungsi, atau binding package serta dipanggil seperti `f(x)`.

Batasan yang menjaga `Eq`/`Ord` tetap total:

- Fungsi **tidak boleh** disimpan di field struct, payload enum, atau di dalam
  `List`/`Set`/`Map`/`Dict`/`Option`/`Result`.
- Fungsi tidak bisa dibandingkan (`==`, `<`) maupun `to_string`-kan.
- Lambda menangkap **nilai** pada saat lambda dibuat, termasuk `let mut`: perubahan setelahnya
  tidak terlihat di dalam lambda, dan mutasi di dalam lambda tidak bocor keluar.
- Fungsi generik tidak bisa dipakai sebagai nilai; bungkus dalam lambda konkret.
- `?` di dalam lambda mengembalikan dari lambda, dan tipe hasil lambda yang menentukan.

### 5.5 Generik

- Hanya pada `struct`, `enum`, dan fungsi.
- Constraint hanya trait bawaan: `Eq`, `Ord`, `Display`. `Map<K, V>` mensyaratkan
  `K: Eq + Ord`.
- Tanpa higher-kinded types, tanpa associated types, tanpa default type parameter.

---

## 6. Deklarasi

### 6.1 Package

```lt
// src/money.lt
package money

export struct Price {
  amount: Int
  currency: Str
}

export fn format(p: Price) -> Str {
  `${p.amount / 100}.${p.amount % 100} ${p.currency}`
}

fn helper() -> Int { 0 }   // private: tidak bisa di-import package lain
```

Aturan:

- `package` **wajib** membungkus semua deklarasi. Tidak ada deklarasi telanjang di top-level
  file, dan tidak ada `package` bersarang.
- Satu file berisi **tepat satu** blok `package`. Nama file bebas; nama package yang
  diverifikasi di import dan menjadi nama modul output. File tanpa package, atau dengan
  lebih dari satu, adalah compile error.
- Package bersifat **file-scoped**. Nama package harus unik di dalam satu dependency; dua
  dependency berbeda boleh memakai nama yang sama.
- Identitas package adalah `(dependency, path file)`. Identitas tipe tetap nominal per module
  hasil load, tidak ditentukan oleh nama package.
- Isi package: `struct`, `enum`, fungsi, binding `let`, dan `test`. Tidak ada kelas, tidak ada
  method di dalam tipe.
- Visibilitas ditentukan `export` per-deklarasi; default private (hanya terlihat di package itu).
  Aturan ini berlaku untuk **semua** jalan pemanggilan: nama polos, path berkualifikasi, dan sugar
  receiver `p.f()` — fungsi private tidak bisa dipanggil dari package lain lewat jalur mana pun.
- Binding level-package immutable, dievaluasi eager, dan tidak boleh membentuk siklus.

### 6.2 Struct

```lt
export struct User {
  name: Str
  age: Int
  address: Address?
}
```

- Field immutable dan read-only dari luar. Tidak ada field privat: konstruksi named-arg lintas
  package harus bisa mengisi semua field.
- Konstruksi **wajib named args**, semua field wajib diisi, urutan bebas:
  `User(name: "Ana", age: 30, address: None)`.
- Tanpa constructor, tanpa inheritance, tanpa `override`, tanpa `abstract`.
- Satu field boleh ditandai `embed` (lihat §5.4a). Itu bukan inheritance: field itu tetap
  anggota biasa dan widening hanya satu langkah ke tipe field tersebut.
- `struct` kosong sah (`export struct Unit {}`), berguna sebagai penanda.
- Generik menempel di struct: `export struct Box<T> { value: T }`.

### 6.3 Fungsi & receiver

```lt
export fn empty() -> Catalog { Catalog(books: List.empty()) }

export fn add(c: Catalog, b: Book) -> Catalog {
  Catalog(books: c.books.push(b))
}

export fn size(c: Catalog) -> Int { c.books.len() }
```

`c.add(b)` ≡ `add(c, b)`; `c.size()` ≡ `size(c)`.

Aturan:

- Fungsi ber-receiver adalah fungsi biasa yang **parameter pertamanya** bertipe `struct`/`enum`.
  Tidak ada penanda khusus, tidak ada `self`.
- Sugar `nilai.f(args)` hanya berlaku bila fungsi dengan nama `f` ada di package tempat tipe
  nilai itu dideklarasikan. Tidak ada dispatch dinamis; hasilnya selalu `f(nilai, args)`.
- Fungsi ber-receiver **wajib** berada di package yang sama dengan tipe receiver-nya
  (coherence). Ini juga yang membuat pemetaan ke method Go sah.
- Overloading hanya sah bila **tipe receiver** berbeda: `fn len(p: Point)` dan `fn len(s: Shape)`
  boleh berdampingan. Overloading berdasarkan nama atau arity dilarang.
- Parameter hanya boleh bertipe nominal/primitif; tidak ada varargs, tidak ada default value.
- Fungsi tanpa parameter bertipe struct adalah fungsi biasa (`catalog.empty()` hanya jika
  `empty` menerima receiver; kalau tidak, panggil `empty()`).

### 6.4 Enum

```lt
export enum Role {
  Admin
  Member(Int)
  Guest
}
```

- Varian boleh tanpa payload atau dengan payload (satu atau lebih tipe).
- `enum` tanpa payload sama dengan konstanta bertipe.
- Tidak ada field di enum; perilaku ada di fungsi package-level yang menerima enum sebagai
  parameter, dan boleh memakai sugar receiver (`role.label()` ≡ `label(role)`).
- Varian dirujuk sebagai `Role.Member(3)`; dari package lain dengan qualifier
  (`models.Role.Member(3)`) atau lewat destructuring.

### 6.5 Binding level-package

```lt
package money

export let default_currency: Str = "IDR"
let lookup: Map<Str, Int> = map.empty()
```

- Immutable, eager, tanpa parameter.
- Boleh merujuk binding lain di package yang sama selama tidak membentuk siklus.
- Diekspos lewat `export` dan diakses sebagai `money.default_currency` atau lewat destructuring.

### 6.6 Test

```lt
package money

test "formats with currency" {
  let p = Price(amount: 1250, currency: "IDR")
  expect.eq(format(p), "12.50 IDR")
}
```

- `test "judul" { ... }` adalah item package; judul unik per package.
- Tidak diemit ke paket library (`lt build`); hanya `lt test` yang menghasilkan file test.
- Body test adalah blok statement biasa; tidak ada parameter, tidak ada return type.
- Test boleh memakai deklarasi apa pun di package-nya, termasuk yang private.

---

## 7. Statement & Ekspresi

**Statement:** `let`, `let` destructuring (`let Point { x, y as py } = p`), assignment (hanya
untuk `mut`), `return`, `if`, `for`, `while`, `break`, `continue`, ekspresi. Dua statement pada baris yang sama = compile error.

**Ekspresi:** literal, identifier, konstruksi struct, pemanggilan fungsi, pemanggilan receiver,
akses field, path berkualifikasi, `[]` list literal, `[:]`/`["k": v]` dict literal, `match`,
`if` ekspresi, lambda, template,
tagged template, JSX, `?`.

**Blok:** hanya badan `fn`, cabang `if`, dan cabang `match` yang bernilai dari ekspresi
terakhirnya. Blok lepas adalah statement-only; `let x = { … }` ilegal.

**Lambda:** `fn(x) => expr` atau `fn(x) => { ... }`. Lambda tidak boleh `mut` menangkap variabel
luar (tidak ada closure mutable). Lambda tidak boleh mengembalikan `Result` lalu memakai `?` di
dalamnya.

**`match`** wajib exhaustive pada level varian teratas. Pola: `_`, `None`, `Variant`,
`Variant(p, ...)` dengan `p` boleh pola lain — jadi `Ok(Value.Int(n))` dan `Some(Some(x))` sah.
Pola struct juga boleh dipakai saat scrutinee adalah struct: `Point { x, y }` dan
`Tagged { point: Point { x, y } }`; field yang ditulis tanpa `:` mengikat field dengan nama itu.
Karena tidak ada pola literal, pola struct yang semua field-nya binding/wildcard bersifat
irrefutable, dan `match` tetap butuh satu arm irrefutable. Alternatif boleh digabung dengan `|`
(`E.A(n) | E.B(n)`) asalkan semuanya mengikat nama dan tipe yang sama. Guard ditulis `pat if cond => …`, dievaluasi setelah binding, dan arm berguard
**tidak** dihitung sebagai penutup exhaustiveness. Tanpa destructuring struct, tanpa pola
literal. Exhaustiveness pola bertingkat tidak diperiksa; arm yang tidak cocok jatuh ke arm
berikutnya, dan bila tidak ada yang cocok runtime melaporkan `unreachable`.

```lt
match role {
  Role.Admin     => "admin"
  Role.Member(n) => `member-${n}`
  Role.Guest     => "guest"
}
```

**Loop:** `for x in list`, `for x in set`, `for key in map`, dan `for key in dict` — `Map`/`Dict`
diiterasi lewat key-nya (pakai `.values()` untuk nilainya), `Set` lewat elemen terurut. `while
cond`.
`break` dan `continue` hanya sah di dalam loop terdekat. Perubahan state loop hanya lewat
`let mut` lokal.

**Path berkualifikasi:** maksimum 3 segmen.

| Segmen | Bentuk | Contoh |
|---|---|---|
| 2 | `package.{tipe\|fungsi\|binding}` | `money.Price`, `money.format(p)`, `money.default_currency` |
| 3 | `package.Type.Variant` | `models.Role.Admin` |
| 4+ | tidak ada | `money.Price.field` = compile error |

Resolusi segmen pertama: **binding lokal** → **nama hasil destructuring** → **qualifier
package dari `import`**. Bila sebuah nama cocok di lebih dari satu kategori = error, bukan
resolusi diam-diam.

---

## 8. Semantik Operator

| Operator | Aturan |
|---|---|
| `+ - *` (Int) | Wrapping i64. |
| `/` (Int) | Pembagian bulat, **truncate ke arah nol** (`-7 / 2 == -3`). Pembagi 0 = **trap**. |
| `%` (Int) | Sisa, **tanda mengikuti dividend** (`-7 % 2 == -1`). Pembagi 0 = trap. |
| `+ - * /` (Float) | IEEE-754. `/ 0.0` = `±Inf` atau `NaN`, bukan trap. |
| `-` unary (Int) | Wrap: `-Int.min == Int.min`. |
| `== !=` | Nilai. Struct/enum: struktural berdasarkan isi. `Float` mengikuti IEEE (`NaN != NaN`). |
| `< <= > >=` | `Int`, `Float`, `Str` (lexicographic per code point). Butuh `Ord`. |
| `&& \|\|` | `Bool`, short-circuit. |
| `!` | `Bool`. |

Catatan pemetaan: Python membulatkan ke bawah untuk `//` dan `%`-nya mengikuti pembagi — emitter
**wajib** membungkus operasi ini agar hasilnya identik dengan aturan di atas.

---

## 9. `?` — Propagasi

- `expr?` pada `Option<T>` hanya sah di fungsi yang return `Option<U>`.
- `?` tidak boleh dipakai di dalam lambda: `return`-nya akan keluar dari lambda, bukan dari
  fungsi.
- `expr?` pada `Result<T, E>` hanya sah di fungsi yang return `Result<U, E>`.
- Tidak boleh campur `Option` dan `Result` dalam satu fungsi.
- `None`/`Err` langsung di-`return`; selain itu mengekstrak nilai.

---

## 10. Trait Bawaan

Tiga trait yang dikenal compiler. Semuanya **di-derive otomatis** untuk setiap `struct` dan
`enum`:

| Trait | Perilaku default |
|---|---|
| `Display` | Format struktural: `User(name: "Ana", age: 30)`, `Role.Member(3)`. |
| `Eq` | Perbandingan struktural seluruh field/varian. |
| `Ord` | Lexicographic atas field sesuai urutan deklarasi; varian enum diurutkan sesuai urutan deklarasi. |

- **`Eq` dan `Ord` tidak bisa ditimpa.** Keduanya dipakai `sort`, `Map`, dan `Set`, dan ketiga
  target menerapkannya lewat jalur berbeda (`sort.Slice`, `__lt__`, comparator); membiarkannya
  ditimpa akan memecah paritas.
- **`Display` bisa ditimpa** dengan mendeklarasikan fungsi ber-receiver bernama `to_string` di
  package tempat tipe itu dideklarasikan:
  `export fn to_string(p: Price) -> Str { … }`.
- Setiap nilai yang punya `Display` bisa dikonversi lewat `to_string()`. Fungsi `to_string`
  milik user menang atas versi bawaan, **termasuk di dalam interpolasi `${…}`**.
- `Ordering` dipakai secara internal oleh runtime (`sort`, `Map`, `Set`) tetapi **belum tersedia di
  permukaan bahasa**: `Ordering` ditolak sebagai tipe dan `Ordering.Less` bukan nilai. Ini keputusan
  sadar sampai ada kebutuhan nyata dan konstanta di ketiga runtime.

Ord dipakai oleh `sort`, `Map`, dan `Set`:
- struct: lexicographic atas field sesuai urutan deklarasi (dibandingkan rekursif dengan `Ord`).
- enum: sesuai urutan deklarasi varian, lalu payload.
- `Option`/`Result`: urutan internal tetap (`none < some`, `ok < err`) untuk stabilitas, bukan
  bagian dari kontrak publik.

---

## 11. Template & Tagged Template

```lt
let s = `Hi ${user.name}, total ${n}`

enum SqlArg {
  I(Int)
  S(Str)
}

let q = query`SELECT * FROM users WHERE id = ${SqlArg.I(id)}`
```

- Pada **plain template**, `${expr}` wajib bertipe yang punya `Display`, dan hasilnya selalu
  `Str`. `Unit` tidak boleh diinterpolasi. `Display` yang dipakai adalah versi turunan atau
  versi `to_string` milik user bila ada.
- Multiline **verbatim**: newline dan indentasi di dalam backtick dipertahankan apa adanya.
  Tidak ada auto-dedent; gunakan `.trim_indent()` dari stdlib.
- **Tagged template**: tag harus path yang menunjuk **fungsi package-level** (mis. `query`,
  `sql.query`), dengan signature `(List<Str>, List<T>) -> R`. `T` ditulis konkret dan tidak
  boleh memakai type parameter.
- Setiap `${expr}` pada tagged template harus **persis** bertipe `T`; tidak ada konversi
  `Display`, tidak ada pembungkusan `Some` implisit, tidak ada pemilihan varian otomatis. Nilai
  diteruskan apa adanya, sehingga tag dapat memeriksanya lewat `match`.
- Nilai bertipe campuran dinyatakan dengan enum milik user yang dipakai sebagai `T`.
- Invariant tetap `parts.len() == values.len() + 1`. Tidak ada tag bawaan dan tidak ada escaping
  otomatis.
- Untuk mengubah nilai menjadi `Str` di posisi `${…}` yang bertipe `T = Str`, gunakan
  `to_string()`.

---

## 12. JSX

```lt
<Element tag="div" class_name="user">
  <Element tag="span">{user.name}</Element>
</Element>
```

- Nama tag = nama `struct` yang terlihat di scope (lokal, hasil destructuring, atau qualifier
  package). **Tag huruf kecil = compile error**, karena nama tipe wajib `PascalCase` dan Go
  hanya mengekspor identifier berhuruf besar.
- Atribut = named argument. Nilai: string literal atau `{expr}`.
- Atribut boleh bernama kata kunci, karena posisinya selalu diikuti `=` (`<div class="x">`).
  Nama atribut yang bukan field struct tetap compile error seperti named argument biasa.
- Children dikumpulkan menjadi argumen `children` **hanya jika** struct mendeklarasikan field
  `children`. Kalau tidak ada field tersebut tetapi ada children = compile error.
- Teks polos di antara tag = satu child `Str`. Diperbolehkan hanya jika field `children` bertipe
  `List<Str>` (atau `List<T>` dengan `T` = `Str`).
- `<X />` = tanpa children.
- Tag pembuka dan penutup wajib sama persis.
- JSX adalah **konstruksi nilai biasa**: `<Element …>` ≡ `Element(…)`. Tidak ada lifecycle,
  tidak ada render, tidak ada framework.

---

## 13. Import

```lt
// lokal, tanpa ekstensi
import money { Price, format } "./wallet/money"

// qualifier (money.Price, money.format(...))
import money "./wallet/money"

// alias package dan item
import money as cash { Price as P } "./wallet/money"

// eksternal: segmen pertama = kunci di lt.toml
import post "acme/blog/post"

// grup: satu entri per baris, tanpa koma
import (
  money { Price } "./wallet/money"
  post  "acme/blog/post"
)

// re-export: wajib daftar item eksplisit
export import money { Price as P } "./wallet/money"
```

- Yang bisa di-import **hanya package**, bukan file dan bukan simbol lepas. Nama package
  ditulis eksplisit dan diverifikasi benar-benar ada di file target.
- Satu file berisi tepat satu package. Nama file bebas; import menulis nama package
  secara eksplisit dan diverifikasi terhadap file target.
- Specifier **tanpa ekstensi**. Yang dimulai `./` atau `../` adalah import lokal dan
  diselesaikan relatif ke file peng-import sebagai `<specifier>.lt`. Specifier lain adalah
  `<key>/<path>`; `key` harus ada di `[dependencies]` pada `lt.toml`.
- Tidak ada directory import dan tidak ada file index. Specifier wajib; tidak ada resolusi
  implisit.
- **Identitas package** adalah `(dependency, path file)`. Nama package harus unik di dalam
  satu dependency; dua dependency boleh sama-sama mendeklarasikan `package user`. Jika
  keduanya di-import ke file yang sama, keduanya wajib memakai alias berbeda.
- **Destructuring** (`{ … }`) opsional dan hanya bisa menyebut deklarasi ber-`export` atau
  nama yang di-re-export package target. Bila dihilangkan, package diikat sebagai qualifier.
  Destructuring **tidak** mematikan qualifier: `import money { Price }` tetap boleh memakai
  `money.format(...)`. Daftar kosong `{}` = error.
- **Alias** (`as`) diizinkan pada qualifier maupun pada nama hasil destructuring.
- **Grup** `import ( … )` setara dengan menulis entri satu per satu; hanya pengelompokan, tanpa
  arti tambahan di level semantik. `import . "path"` (dot import) dan `import _ "path"` (blank
  import) ditolak: setiap nama selalu dirujuk lewat qualifier.
- Kata kunci `from` sudah tidak dipakai di import; penulisannya menghasilkan error yang
  menyarankan bentuk baru.
- Nama import yang bentrok dengan deklarasi lokal, atau sesama nama import, = compile error
  (tidak ada aturan "lokal menang").
- Memakai tipe/fungsi dari package yang tidak di-import = compile error.
- Import yang tidak dipakai = **compile error**. Sebuah entri dianggap dipakai bila minimal
  satu binding-nya dirujuk; `export import` selalu dianggap dipakai.
- Import cycle = compile error, dengan pesan yang menampilkan siklusnya.

### Re-export

- Bentuknya `export import money { Price as P } "./wallet/money"`. Wajib daftar item yang
  tidak kosong; wildcard dan bentuk tanpa daftar ditolak.
- Nama hasil re-export menjadi bagian API package ini: konsumen bisa menulis
  `import facade { P } "./facade"` atau `facade.P`.
- Re-export tidak membuat tipe baru. `facade.P` dan `money.Price` adalah tipe nominal yang
  sama; emitter tetap merujuk package asal.
- Nama yang di-re-export harus bagian dari API package asal: deklarasi ber-`export` atau
  hasil re-export eksplisit dari package itu. Nama privat = error.
- Konflik nama dengan deklarasi lokal atau hasil re-export lain = compile error.
- Re-export tidak menular secara implisit: package hanya mengekspos nama yang secara eksplisit
  ia re-export. Qualifier package tidak ikut di-re-export.

### Manifest

Dependency eksternal dideklarasikan di `lt.toml` pada root proyek:

```toml
[dependencies]
acme  = { git = "https://github.com/acme/lt-lib", version = "^1.2", root = "." }
utils = { path = "../utils" }
```

- Key dependency mengikuti `[a-z][a-z0-9_]*` dan menjadi segmen pertama specifier eksternal.
- `version` menerima range semver (`^`, `~`, `=`, `*` di v1), tag eksak, atau commit
  40-hex. Branch ditolak.
- `root` opsional (default `"."`): subdirektori di dalam checkout yang menjadi package root
  dependency dan harus memuat `lt.toml` dependency tersebut.
- Manifest v1 hanya berisi `[dependencies]`; `[package]`, workspace, dan metadata publishing
  ditunda.
- Root proyek = ancestor terdekat dari entry yang memiliki `lt.toml`. Tanpa `lt.toml`, hanya
  import lokal yang diizinkan.

### Resolusi dependency

- Resolusi bersifat **transitif**: manifest setiap dependency ikut dibaca.
- Satu versi per source per build: resolver memilih versi tertinggi yang memenuhi semua
  range. Range yang tidak bisa didamaikan = compile error, dengan daftar parent dan range-nya.
- Source v1: git (`https`/`ssh`) dan path lokal. Tidak ada registry.
- Path dependency tidak dipin commit; selalu live. Dependency transitifnya tetap masuk lock.
- Transport: git `https`/`ssh`, file mentah `https`, `http://` hanya `localhost`.
  Autentikasi memakai git credential / `GITHUB_TOKEN`. Tidak ada signature kustom di v1.

### Lockfile

- `lt.lock` adalah graf resolusi berversi format: source kanonik, commit, root, sha256 per
  file, dan edge requirement. Identitas entri adalah `(source, commit)`, bukan isi.
- `lt.lock` wajib di-commit.
- **Build dan check tidak pernah menulis lock.** Lock yang hilang, tidak lengkap, atau tidak
  memenuhi range manifest = error yang menyuruh `lt update <key>` atau `lt update --all`.
- `lt update <key>` me-resolve ulang key itu dan closure-nya; `lt update --all` me-resolve
  ulang seluruh graf. `lt add` menulis manifest dan lock; `lt remove` memangkas lock yang
  tidak lagi terjangkau.
- Urutan sumber saat build: `vendor/` → cache → fetch commit terkunci. `--offline` melarang
  jaringan sepenuhnya. Cache default `$XDG_CACHE_HOME/lt` atau `~/.cache/lt`;
  `LT_CACHE_DIR` menimpanya.
- `lt vendor` menyalin pohon source terkunci ke `vendor/`; path dependency tidak divendor.
- `lt migrate [--write]` memigrasikan specifier lama, URL import, dan file multi-package.
  Dry-run adalah default.

---

## 14. Test

- `lt test -t <target>` meng-generate file test native lalu menjalankannya: `vitest`, `pytest`,
  `go test`. Untuk TypeScript, `lt test -t ts ... --run` menjalankan `vitest`; tanpa `--run`
  hanya meng-emit.
- Deklarasi `test` tidak ikut di-emit ke paket library (`lt build`); hanya `lt test` yang
  menghasilkan file test.
- Judul test unik per package. Emitter memetakan judul ke nama fungsi native dan **wajib**
  mendeteksi tabrakan hasil mangling.
- Assertion hanya lewat pseudo-package `expect`: `expect.eq(a, b)`, `expect.not_equal(a, b)`,
  `expect.true(x)`, `expect.false(x)`.
- Tidak ada mocking, tidak ada setup/teardown, tidak ada test paralel. Semua test wajib
  deterministik dan murni.
- Sebuah target dianggap lulus hanya jika **seluruh** conformance suite lulus di target itu.

---

## 15. Error & Trap

**Compile error** (ditolak compiler): semua pelanggaran di dokumen ini, termasuk penamaan,
nama package ganda di dalam satu dependency, import cycle, import yang tidak dipakai, lock
yang tidak memenuhi manifest, `?` yang salah konteks, `match` tidak exhaustive, tipe
tak dikenal, path lebih dari 3 segmen, tag JSX huruf kecil.

**Trap** (program berhenti saat runtime, tidak bisa ditangkap dari LT):

- Pembagian/sisa `Int` dengan nol
- Indeks koleksi di luar batas (`List.get` mengembalikan `Option`, jadi tidak trap)
- `unwrap()` pada `None`/`Err`
- Rekursi tak terbatas (stack overflow); kedalaman maksimum berbeda per host dan tidak dijamin
  seragam

Trap dipetakan ke mekanisme native target (panic/exception) tetapi **tidak pernah** dipakai
sebagai alur normal.

---

## 16. Output

- **Satu package → satu modul host.** File `wallet/money.lt` dengan `package money`
  menghasilkan `out/ts/src/wallet/money.ts`, `out/py/gen/wallet/money.py`, dan
  `out/go/gen/wallet/money/money.go`.
- Package dependency eksternal di-emit di bawah prefix `_deps`:
  `out/ts/src/_deps/<key>/<dir>/<package>.ts`,
  `out/py/gen/_deps/<key>/<dir>/<package>.py`,
  `out/go/gen/_deps/<key>/<dir>/<package>/<package>.go`. `_deps` dicadangkan di root source.
- Nama modul output = direktori file relatif + nama package. Contoh: `collections/map.lt`
  dengan `package map_case` menghasilkan modul `collections/map_case`.
- Test dan usage hanya di-emit untuk package milik proyek root, bukan untuk package dependency.
- Nama file output tetap `snake_case`. Identitas `struct`/`enum` tetap `PascalCase`. Nama
  fungsi/field diubah sesuai konvensi target oleh emitter (`snake_case` untuk Python/Go,
  `camelCase` untuk TypeScript), dengan `export` dipetakan ke `export` (TS), kapitalisasi (Go),
  dan prefiks `_` untuk yang private (Python).
- Setiap paket output punya satu file runtime inline (`_lingua_rt.ts`, `rt.py`, `rt.go`).
- Tabel pemetaan tipe & konstruksi: lihat [PLAN.md §5](../PLAN.md).
- Kode user wajib lulus `tsc --strict`, `mypy --strict`, serta `go vet` dan `gofmt -l` kosong.
  Formatter kanonik: `lt fmt`.
- Pemetaan konkret per backend: [`backends/typescript.md`](backends/typescript.md),
  [`backends/python.md`](backends/python.md), [`backends/go.md`](backends/go.md).

---

## 17. Stdlib v2

Pseudo-class v1 menjadi **pseudo-package** huruf kecil, konsisten dengan aturan penamaan
package. Semuanya tersedia tanpa `import`.

| Permukaan | Isi |
|---|---|
| Fungsi universal | `to_string() -> Str` untuk setiap nilai ber-`Display`; `to_string` milik user menang, termasuk di interpolasi |
| `str` | `len`, `trim`, `trim_indent`, `lower`, `upper`, `split`, `starts_with`, `ends_with`, `contains`, `replace`, `slice`, `chars`, `parse_int`, `parse_float` |
| `list` | `len`, `get(Int) -> T?`, `push`, `pop`, `map`, `filter`, `fold`, `any`, `all`, `sort`, `sort_by(Kunci)`, `enumerate() -> List<Pair<Int, T>>`, `zip(List<U>) -> List<Pair<T, U>>`, `reverse`, `concat`, `contains`, `index_of`, `join(Str) -> Str` (khusus `List<Str>`) |
| `map` | `empty()`, `from(List<Entry>K, V>>)`, `len`, `get(K) -> V?`, `insert`, `remove`, `keys`, `values`, `entries() -> List<Pair<K, V>>`, `contains_key` |
| `dict` | `len`, `get(Str) -> V?`, `insert(Str, V)`, `remove(Str)`, `keys() -> List<Str>`, `values() -> List<V>`, `entries() -> List<Pair<Str, V>>`, `contains_key(Str)`; dibangun dari literal `["k": v]` |
| `set` | `empty()`, `len`, `insert`, `remove`, `contains`, `union`, `intersect`, `difference` |
| `option` | `is_some`, `is_none`, `unwrap`, `unwrap_or`, `map`, `and_then` |
| `result` | `is_ok`, `is_err`, `unwrap`, `unwrap_or`, `map`, `map_err`, `and_then` |
| `math` | `abs`, `min`, `max`, `floor`, `ceil`, `round`, `sqrt`, `pow`, `pi` — semuanya `Float` |
| `ord` | `cmp(A, A) -> Ordering` |
| `json` | `parse(Str) -> Result<Value, Str>`, `stringify(Value) -> Str`, `pretty(Value, Int) -> Str` |
| `Value` | enum bawaan dari prelude `value`: `Null`, `Bool(Bool)`, `Int(Int)`, `Float(Float)`, `Str(Str)`, `Array(List<Value>)`, `Object(Dict<Value>)` |
| `expect` | `eq`, `not_equal`, `true`, `false` (hanya sah di dalam `test`) |
| Enum bawaan | `Ordering` (`Less`, `Equal`, `Greater`) dan `Value` (lihat tabel di atas) — keduanya dari prelude |

`json.parse` menerima bilangan integral sebagai `Value.Int` dan sisanya `Value.Float`; objek
menjadi `Value.Object(Dict<Value>)` sehingga urutan key dipertahankan; key duplikat terakhir
menang; trailing garbage dan kedalaman lebih dari 128 adalah error. `json.stringify` menulis
JSON kompak tanpa spasi, mengikuti urutan key `Dict`, mencetak float integral dengan `.0` agar
`Int`/`Float` tidak hilang, dan menulis non-ASCII apa adanya. Nama package `value` dicadangkan
untuk prelude.

Cara pakai: fungsi bawaan dipanggil **hanya** lewat sugar receiver (`xs.map(…)`, `s.len()`,
`m.get(k)`, `o.is_some()`). Bentuk fungsi berkualifikasi (`list.map(xs, …)`, `str.len(s)`) **belum
didukung**; yang tersedia sebagai path hanya `map.empty()`, `set.empty()`, `math.*`, dan `expect.*`.
Nama pseudo-package adalah kata kunci tercadang: mendeklarasikan `package str { … }` sendiri =
compile error.

Perubahan stdlib bukan breaking change selama signature lama dipertahankan.
