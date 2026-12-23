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

After removing the TS/Go write-path copies, sorting maps lazily on read, and
adding the IR ownership pass (same machine, same workload):

```
ts     563 ms
py      67 ms
go      14 ms
rs      30 ms
c       22 ms
```

The two loop workloads now grow linearly in the measured targets instead of
quadratically.

Arena use on C (measured with `lt_arena_peak()`, `Dict`/`Map` build loops) also
grows linearly now: 1k/4k/16k entries peak at 1.7 MB/6.9 MB/13.8 MB for the
`Dict` loop (it was ~1.4 GB at 16k before the growth fix). `LT_ARENA_LIMIT_BYTES`
caps the arena and aborts with a diagnostic instead of an out-of-memory kill.

**Read with care**: the TypeScript number includes `vite-node` startup time, not
just the workload. Increase the sizes in `bench/bench.lt` for a fairer signal.
Rust and C are compiled ahead of time (`cargo build --release`, `cc -O2`), so
they are closest to pure work time.
