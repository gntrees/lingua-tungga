# Benchmark

`scripts/bench.sh` emits `bench/bench.lt` for all five targets and measures its
usage program (best of 3). The usage program replays the test body, so the sizes
in `benchmark_checksum` are the benchmark sizes: build a `Map` of 1,000 entries
via `map.from` (with a `List.push` loop for the entries), 2,000 lookups, 1,000
`Dict` inserts, sort 500 `I64`s with one `json.stringify`/`parse` round trip,
and explicit `list_push_loop` and `map_insert_loop` workloads at 1,000 and
2,000 iterations.

Baseline on the development machine before the collection runtime work (not
reference numbers):

```
ts    3084 ms
py     741 ms
go    1020 ms
rs      71 ms
c       33 ms
```

**Read with care**: the TypeScript number includes `vite-node` startup time, not
just the workload. Increase the sizes in `bench/bench.lt` for a fairer signal.
Rust and C are compiled ahead of time (`cargo build --release`, `cc -O2`), so
they are closest to pure work time.
