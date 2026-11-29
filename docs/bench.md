# Benchmark

`scripts/bench.sh` mengemit `bench/bench.lt` untuk ketiga target dan mengukur
program pemakaiannya (best of 3). Beban kerja: bangun `Map` 1.000 entri lewat
`map.from`, 2.000 lookup, 1.000 insert `Dict`, sortir 500 `Int`, dan satu
putaran `json.stringify`/`parse`.

Contoh hasil pada mesin pengembangan (bukan angka rujukan):

```
ts    891 ms
py    184 ms
go     41 ms
```

**Baca dengan hati-hati**: angka TypeScript didominasi waktu start `vite-node`,
bukan beban kerjanya. Untuk perbandingan yang adil, naikkan ukuran di
`bench/bench.lt` atau kurangi biaya start (kompilasi lebih dulu). Go diukur dari
binary hasil `go build`, jadi paling mendekati waktu kerja murni.
